// spotify audio never passes through mpv, so eq and balance are done here
use std::sync::Mutex;

use librespot_playback::{
    SAMPLE_RATE,
    audio_backend::{Sink, SinkResult},
    convert::Converter,
    decoder::AudioPacket,
};

// same bands as the mpv firequalizer in the app
const BANDS: [f64; 10] = [31.0, 62.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0];

#[derive(Clone, Copy, PartialEq)]
pub struct Settings {
    pub gains: [f64; 10],
    pub balance: f64,
    pub width: f64,
}

pub static SETTINGS: Mutex<Settings> = Mutex::new(Settings { gains: [0.0; 10], balance: 0.0, width: 1.0 });

#[derive(Clone, Copy, Default)]
struct Band {
    on: bool,
    b: [f64; 3],
    a: [f64; 2],
    z: [[f64; 2]; 2],
}

impl Band {
    // rbj cookbook peaking filter, about an octave wide
    fn set(&mut self, f: f64, gain: f64) {
        self.on = gain.abs() >= 0.05;
        if !self.on {
            self.z = [[0.0; 2]; 2];
            return;
        }
        let a = 10f64.powf(gain / 40.0);
        let w = 2.0 * std::f64::consts::PI * f / SAMPLE_RATE as f64;
        let alpha = w.sin() / (2.0 * std::f64::consts::SQRT_2);
        let a0 = 1.0 + alpha / a;
        self.b = [(1.0 + alpha * a) / a0, -2.0 * w.cos() / a0, (1.0 - alpha * a) / a0];
        self.a = [-2.0 * w.cos() / a0, (1.0 - alpha / a) / a0];
    }

    fn run(&mut self, ch: usize, x: f64) -> f64 {
        let z = &mut self.z[ch];
        let y = self.b[0] * x + z[0];
        z[0] = self.b[1] * x - self.a[0] * y + z[1];
        z[1] = self.b[2] * x - self.a[1] * y;
        y
    }
}

pub struct EffectsSink {
    inner: Box<dyn Sink>,
    current: Settings,
    bands: [Band; 10],
}

impl EffectsSink {
    pub fn new(inner: Box<dyn Sink>) -> Self {
        Self { inner, current: Settings { gains: [0.0; 10], balance: 0.0, width: 1.0 }, bands: [Band::default(); 10] }
    }
}

impl Sink for EffectsSink {
    fn start(&mut self) -> SinkResult<()> {
        self.inner.start()
    }

    fn stop(&mut self) -> SinkResult<()> {
        self.inner.stop()
    }

    fn write(&mut self, packet: AudioPacket, converter: &mut Converter) -> SinkResult<()> {
        let s = *SETTINGS.lock().unwrap();
        // only moved bands get new coefficients, resetting the rest clicks
        for i in 0..10 {
            if s.gains[i] != self.current.gains[i] {
                self.bands[i].set(BANDS[i], s.gains[i]);
            }
        }
        self.current = s;
        let AudioPacket::Samples(mut samples) = packet else {
            return self.inner.write(packet, converter);
        };
        if self.bands.iter().any(|b| b.on) || s.balance != 0.0 || s.width != 1.0 {
            for frame in samples.chunks_exact_mut(2) {
                for band in self.bands.iter_mut().filter(|b| b.on) {
                    frame[0] = band.run(0, frame[0]);
                    frame[1] = band.run(1, frame[1]);
                }
                let mid = (frame[0] + frame[1]) / 2.0;
                frame[0] = mid + s.width * (frame[0] - mid);
                frame[1] = mid + s.width * (frame[1] - mid);
                if s.balance > 0.0 {
                    frame[0] *= 1.0 - s.balance;
                } else if s.balance < 0.0 {
                    frame[1] *= 1.0 + s.balance;
                }
            }
        }
        self.inner.write(AudioPacket::Samples(samples), converter)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peaking_gain_at_centre() {
        let mut band = Band::default();
        band.set(1000.0, 12.0);
        let rate = SAMPLE_RATE as f64;
        let (mut peak_in, mut peak_out) = (0f64, 0f64);
        for n in 0..(SAMPLE_RATE as usize) {
            let x = (2.0 * std::f64::consts::PI * 1000.0 * n as f64 / rate).sin();
            let y = band.run(0, x);
            if n > SAMPLE_RATE as usize / 2 {
                peak_in = peak_in.max(x.abs());
                peak_out = peak_out.max(y.abs());
            }
        }
        let db = 20.0 * (peak_out / peak_in).log10();
        assert!((db - 12.0).abs() < 0.2, "{db}");
    }
}
