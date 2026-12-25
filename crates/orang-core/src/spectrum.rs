use std::f64::consts::PI;
use std::sync::LazyLock;

pub const BARS: usize = 64;
pub const RATE: usize = 48000;
pub const WINDOW: usize = 4096;
pub const FLOOR_DB: f32 = -70.0;
pub const CEIL_DB: f32 = -10.0;

pub type Levels = [f32; BARS];

/// radix 2, the length must be a power of 2
pub fn fft(a: &mut [(f64, f64)]) {
    let n = a.len();
    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            a.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let angle = -2.0 * PI / (len as f64);
        let sr = angle.cos();
        let si = angle.sin();
        let half = len / 2;
        for i in (0..n).step_by(len) {
            let mut wr = 1.0;
            let mut wi = 0.0;
            for k in 0..half {
                let (pr, pi) = a[i + k];
                let (qr, qi) = a[i + k + half];
                let vr = qr * wr - qi * wi;
                let vi = qr * wi + qi * wr;
                a[i + k + half] = (pr - vr, pi - vi);
                a[i + k] = (pr + vr, pi + vi);
                let t = wr * sr - wi * si;
                wi = wr * si + wi * sr;
                wr = t;
            }
        }
        len <<= 1;
    }
}

static EDGES: LazyLock<[usize; BARS + 1]> = LazyLock::new(|| {
    let mut e = [0usize; BARS + 1];
    for b in 0..=BARS {
        let bin = (40.0 * (16000.0_f64 / 40.0).powf(b as f64 / BARS as f64) * WINDOW as f64
            / RATE as f64)
            .round() as usize;
        e[b] = if b > 0 { (e[b - 1] + 1).max(bin) } else { bin };
    }
    e
});

static HANN: LazyLock<Vec<f64>> = LazyLock::new(|| {
    (0..WINDOW)
        .map(|i| 0.5 - 0.5 * (2.0 * PI * i as f64 / (WINDOW - 1) as f64).cos())
        .collect()
});

/// divided by the gain so the volume doesnt change the bars
pub fn analyze(samples: &[f32], gain: f64) -> Levels {
    let mut a = vec![(0.0f64, 0.0f64); WINDOW];
    let n = WINDOW.min(samples.len());
    for i in 0..n {
        a[i] = (samples[i] as f64 * HANN[i], 0.0);
    }
    fft(&mut a);
    let g = gain.max(1e-6);
    let norm = (WINDOW as f64) * (WINDOW as f64) * 3.0 / 32.0 * g * g;
    let mut out = [0.0f32; BARS];
    for b in 0..BARS {
        let mut p = 0.0;
        for k in EDGES[b]..EDGES[b + 1] {
            let (re, im) = a[k];
            p += re * re + im * im;
        }
        let db = 10.0 * (p / norm + 1e-12).log10();
        out[b] = ((db as f32 - FLOOR_DB) / (CEIL_DB - FLOOR_DB)).clamp(0.0, 1.0);
    }
    out
}

pub fn buckets(bars: &[f32], n: usize, peak: bool) -> Vec<f32> {
    let size = bars.len();
    let mut out = vec![0.0f32; n];
    if size == 0 || n == 0 {
        return out;
    }
    if n > size {
        // copies of a bar would look like steps
        for (i, v) in out.iter_mut().enumerate() {
            let at = ((i as f32 + 0.5) * size as f32 / n as f32 - 0.5).clamp(0.0, (size - 1) as f32);
            let a = at as usize;
            let b = (a + 1).min(size - 1);
            *v = bars[a] + (bars[b] - bars[a]) * (at - a as f32);
        }
        return out;
    }
    for i in 0..n {
        let s = (i * size / n).min(size - 1);
        let e = (s + 1).max((i + 1) * size / n);
        let mut v = 0.0f64;
        for &bar in &bars[s..e] {
            v = if peak {
                v.max(bar as f64)
            } else {
                v + bar as f64
            };
        }
        out[i] = if peak {
            v as f32
        } else {
            (v / (e - s) as f64) as f32
        };
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(hz: f64, amp: f64) -> Vec<f32> {
        (0..WINDOW)
            .map(|i| (amp * (2.0 * PI * hz * i as f64 / RATE as f64).sin()) as f32)
            .collect()
    }

    #[test]
    fn port_visualizer_test() {
        for v in analyze(&vec![0.0; WINDOW], 1.0) {
            assert_eq!(v, 0.0);
        }

        let ref_bars = analyze(&sine(1000.0, 0.01), 1.0);
        let (peak, _) = ref_bars
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .unwrap();
        assert!(peak > BARS / 3 && peak < BARS * 2 / 3);
        let expected = (-40.0 - FLOOR_DB) / (CEIL_DB - FLOOR_DB);
        assert!((ref_bars[peak] - expected).abs() < 0.03);
        assert_eq!(ref_bars[0], 0.0);
        assert_eq!(ref_bars[BARS - 1], 0.0);

        let gain = 0.3 * 0.3 * 0.3;
        let quiet = sine(1000.0, 0.01 * gain);
        let comp = analyze(&quiet, gain);
        for b in 0..BARS {
            assert!((comp[b] - ref_bars[b]).abs() < 0.01);
        }

        let low = analyze(&sine(60.0, 0.01), 1.0);
        let bright = low.iter().filter(|&&v| v > ref_bars[peak] - 0.1).count();
        assert!(bright <= 2);

        let near = |got: &[f32], want: &[f32]| {
            got.len() == want.len()
                && got
                    .iter()
                    .zip(want)
                    .all(|(x, y)| (*x - *y).abs() < 1e-5)
        };
        let four = [0.2f32, 0.4, 1.0, 0.0];
        assert!(near(&buckets(&four, 2, false), &[0.3, 0.5]));
        assert!(near(&buckets(&four, 2, true), &[0.4, 1.0]));
        assert!(near(&buckets(&[0.5, 1.0], 4, false), &[0.5, 0.625, 0.875, 1.0]));
        assert!(near(&buckets(&[], 3, true), &[0.0, 0.0, 0.0]));
    }
}
