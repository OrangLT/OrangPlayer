use rand::RngExt;
use std::f32::consts::PI;

const GRAVITY: f32 = 2500.0;
const AIR_DRAG: f32 = 0.8;
const PUFF_DRAG: f32 = 3.2;
const EXPOSURE: f32 = 0.018;
const MAX_GRAINS: usize = 3000;
const MAX_PUFFS: usize = 1500;
const SEGMENTS: usize = 10;
const SCOOP: f32 = 6.0;
const WAKE: f32 = 32.0;
const ARROW_X: f32 = 4.0;
const ARROW_Y: f32 = 7.0;
const PACKED: f32 = 0.7;

fn rnd(lo: f32, hi: f32) -> f32 {
    let mut rng = rand::rng();
    lo + rng.random::<f32>() * (hi - lo)
}

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn wind_drift(t: f64) -> f32 {
    (-142.857 * (t * 0.07).cos()
        - 31.579 * (t * 0.19 + 1.7).cos()
        - 6.977 * (t * 0.43 + 4.1).cos()) as f32
}

fn breeze_speed(t: f64) -> f32 {
    (10.0 * (t * 0.07).sin()
        + 6.0 * (t * 0.19 + 1.7).sin()
        + 3.0 * (t * 0.43 + 4.1).sin()) as f32
}

fn hash(mut x: f32, mut y: f32) -> f32 {
    x = x * 123.34 - (x * 123.34).floor();
    y = y * 456.21 - (y * 456.21).floor();
    let d = x * (x + 45.32) + y * (y + 45.32);
    x += d;
    y += d;
    let p = x * y;
    p - p.floor()
}

#[derive(Clone, Copy)]
struct Rgb {
    r: f32,
    g: f32,
    b: f32,
}

fn mix_rgb(a: Rgb, b: Rgb, t: f32) -> Rgb {
    Rgb {
        r: a.r + (b.r - a.r) * t,
        g: a.g + (b.g - a.g) * t,
        b: a.b + (b.b - a.b) * t,
    }
}

/// premultiplied rgba
#[derive(Debug, Clone, Copy)]
pub struct SnowVertex {
    pub x: f32,
    pub y: f32,
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

#[derive(Debug, Default)]
pub struct SnowMesh {
    pub vertices: Vec<SnowVertex>,
    pub indices: Vec<u32>,
}

impl SnowMesh {
    pub fn clear(&mut self) {
        self.vertices.clear();
        self.indices.clear();
    }

    fn put(&mut self, x: f32, y: f32, c: Rgb, a: f32) -> u32 {
        let a = a.clamp(0.0, 1.0);
        let idx = self.vertices.len() as u32;
        self.vertices.push(SnowVertex {
            x,
            y,
            r: (c.r * a * 255.0) as u8,
            g: (c.g * a * 255.0) as u8,
            b: (c.b * a * 255.0) as u8,
            a: (a * 255.0) as u8,
        });
        idx
    }

    fn tri(&mut self, a: u32, b: u32, c: u32) {
        self.indices.extend_from_slice(&[a, b, c]);
    }

    fn quad(&mut self, a: u32, b: u32, c: u32, d: u32) {
        self.tri(a, b, c);
        self.tri(b, d, c);
    }

    fn drift(&mut self, d: &[f32], x0: f32, h: f32) {
        let n = d.len();
        let lit = Rgb {
            r: 0.925,
            g: 0.94,
            b: 0.965,
        };
        let shadow = Rgb {
            r: 0.72,
            g: 0.78,
            b: 0.88,
        };
        let fresh = Rgb {
            r: 0.975,
            g: 0.982,
            b: 0.995,
        };
        let first = self.vertices.len() as u32;
        for i in 0..n {
            let x = x0 + (i as f32 + 0.5) * SnowGround::COLUMN;
            let right = d[(i + 1).min(n - 1)];
            let left = d[i.saturating_sub(1)];
            let slope = (right - left) * 0.25;
            let light = (slope * 0.447 + 0.894) / (slope * slope + 1.0).sqrt();
            let cover = (d[i] * 2.0).min(1.0);
            let depths = [0.0, 0.0, d[i].min(2.0), d[i]];
            for (r, &z) in depths.iter().enumerate() {
                let shade =
                    (1.0 - (-z / 30.0).exp()) * 0.32 + (1.0 - light) * 0.6 * (-z / 5.0).exp();
                let c = mix_rgb(
                    mix_rgb(lit, shadow, shade.clamp(0.0, 1.0)),
                    fresh,
                    (-z * 0.9).exp() * 0.6,
                );
                self.put(
                    x,
                    h - d[i] + z - if r == 0 { 1.0 } else { 0.0 },
                    c,
                    if r == 0 { 0.0 } else { cover },
                );
            }
        }
        for i in 0..n.saturating_sub(1) {
            for row in 0..3u32 {
                let a = first + (i as u32) * 4 + row;
                let b = a + 4;
                self.quad(a, b, a + 1, b + 1);
            }
        }
    }

    fn dot(
        &mut self,
        x: f32,
        y: f32,
        vx: f32,
        vy: f32,
        size: f32,
        mut alpha: f32,
        soft: f32,
        lump: f32,
    ) {
        let tx = vx * EXPOSURE;
        let ty = vy * EXPOSURE;
        let travel = tx.hypot(ty);
        let smear = travel.min(size * if lump > 0.0 { 1.2 } else { 2.2 });
        let streak = smear > 0.25;
        let wx = if streak { tx / travel * smear } else { 0.0 };
        let wy = if streak { ty / travel * smear } else { 0.0 };
        alpha *= (size / 2.0).min(1.0) * size / (size + smear * 0.6).max(0.001);
        if alpha < 0.002 {
            return;
        }
        let cx = x - wx / 2.0;
        let cy = y - wy / 2.0;
        let radius = size / 2.0;
        let core = 0.6 * (1.0 - soft);
        let rings = [core, (core + 1.0) / 2.0, 1.0];
        let white = Rgb {
            r: 0.965,
            g: 0.975,
            b: 0.995,
        };
        let rim = Rgb {
            r: 0.62,
            g: 0.67,
            b: 0.77,
        };
        let centre = self.put(cx, cy, white, alpha * if streak { 0.45 } else { 1.0 });
        for &ring_r in &rings {
            for s in 0..SEGMENTS {
                let ang = s as f32 * 2.0 * PI / SEGMENTS as f32;
                let cs = ang.cos();
                let sn = ang.sin();
                let mut reach = radius * ring_r;
                if lump > 0.0 {
                    reach *= 1.0
                        + 0.14 * (3.0 * ang + lump * 40.0).sin()
                        + 0.08 * (5.0 * ang + lump * 21.0).sin();
                }
                let side = if cs * wx + sn * wy >= 0.0 { 1.0 } else { -1.0 };
                let mut shade = smoothstep(0.35, 1.0, ring_r) * 0.65;
                if lump > 0.0 {
                    shade += ((cs * 0.45 + sn * 0.6) * ring_r).clamp(0.0, 1.0) * 0.4;
                }
                let head = if streak {
                    if side > 0.0 { 1.0 } else { 0.15 }
                } else {
                    1.0
                };
                self.put(
                    cx + cs * reach + side * wx / 2.0,
                    cy + sn * reach + side * wy / 2.0,
                    mix_rgb(white, rim, shade.min(1.0)),
                    alpha * head * (1.0 - smoothstep(core, 1.0, ring_r)),
                );
            }
        }
        let segs = SEGMENTS as u32;
        let ring = centre + 1;
        for s in 0..segs {
            let s1 = (s + 1) % segs;
            self.tri(centre, ring + s, ring + s1);
            for r in 0..2u32 {
                self.quad(
                    ring + r * segs + s,
                    ring + r * segs + s1,
                    ring + (r + 1) * segs + s,
                    ring + (r + 1) * segs + s1,
                );
            }
        }
    }
}

/// heights of 2px columns, counted up from the bottom
#[derive(Debug, Clone)]
pub struct SnowGround {
    pub capacity: f32,
    pub heights: Vec<f32>,
    pub hole_x: f32,
    pub hole_y: f32,
    pub hole_r: f32,
}

impl Default for SnowGround {
    fn default() -> Self {
        Self {
            capacity: 24.0,
            heights: Vec::new(),
            hole_x: 0.0,
            hole_y: 0.0,
            hole_r: 0.0,
        }
    }
}

impl SnowGround {
    pub const COLUMN: f32 = 2.0;
    pub const STEEPEST: f32 = 1.25 * Self::COLUMN;

    pub fn resize(&mut self, width: f32) {
        let count = (width / Self::COLUMN).ceil().max(0.0) as usize;
        self.heights.resize(count, 0.0);
    }

    pub fn index(&self, x: f32) -> usize {
        if self.heights.is_empty() {
            return 0;
        }
        let max_i = self.heights.len() - 1;
        ((x / Self::COLUMN) as isize).clamp(0, max_i as isize) as usize
    }

    pub fn at(&self, x: f32) -> f32 {
        if self.heights.is_empty() {
            0.0
        } else {
            self.heights[self.index(x)]
        }
    }

    pub fn deposit(&mut self, area: f32, x: f32, roll: bool) {
        let n = self.heights.len() as isize;
        if !(area > 0.0) || n == 0 {
            return;
        }
        let mut c = self.index(x) as isize;
        if roll {
            for _ in 0..60 {
                let here = self.heights[c as usize];
                let left = if c > 0 {
                    self.heights[(c - 1) as usize]
                } else {
                    1e9
                };
                let right = if c < n - 1 {
                    self.heights[(c + 1) as usize]
                } else {
                    1e9
                };
                if left < here - 1.0 && left <= right {
                    c -= 1;
                } else if right < here - 1.0 {
                    c += 1;
                } else {
                    break;
                }
            }
        }
        let spread = ((area / 2.0).sqrt() as isize).clamp(2, 24);
        let total = ((spread + 1) * (spread + 1)) as f32;
        for i in -spread..=spread {
            let idx = c + i;
            if idx >= 0 && idx < n {
                self.heights[idx as usize] +=
                    area * (spread + 1 - i.abs()) as f32 / total / Self::COLUMN;
            }
        }
    }

    pub fn room(&self, i: usize) -> f32 {
        if self.hole_r <= 0.0 {
            return 1e9;
        }
        let dx = (i as f32 + 0.5) * Self::COLUMN - self.hole_x;
        if dx.abs() >= self.hole_r {
            return 1e9;
        }
        (self.hole_y - (self.hole_r * self.hole_r - dx * dx).sqrt() - self.heights[i]).max(0.0)
    }

    pub fn relax(&mut self, dt: f32) {
        if self.heights.len() < 4 {
            return;
        }
        let last = self.heights.len() - 1;
        for pass in 0..6 {
            let mut moved = false;
            for k in 0..last {
                let i = if pass % 2 != 0 { last - 1 - k } else { k };
                let d = self.heights[i] - self.heights[i + 1];
                if d > Self::STEEPEST {
                    let m = ((d - Self::STEEPEST) / 2.0)
                        .min(self.heights[i])
                        .min(self.room(i + 1));
                    self.heights[i] -= m;
                    self.heights[i + 1] += m;
                    moved |= m > 0.001;
                } else if d < -Self::STEEPEST {
                    let m = ((-d - Self::STEEPEST) / 2.0)
                        .min(self.heights[i + 1])
                        .min(self.room(i));
                    self.heights[i + 1] -= m;
                    self.heights[i] += m;
                    moved |= m > 0.001;
                }
            }
            if !moved {
                break;
            }
        }
        let creep = (dt * 0.6).min(0.25);
        let round = (dt * 6.0).min(0.3);
        let move_col = |g: &mut SnowGround, k: usize, mut m: f32| {
            m = if m > 0.0 {
                m.min(g.heights[k]).min(g.room(k + 1))
            } else {
                -(-m).min(g.heights[k + 1]).min(g.room(k))
            };
            g.heights[k] -= m;
            g.heights[k + 1] += m;
        };
        for k in 0..last {
            let m = (self.heights[k] - self.heights[k + 1]) * creep;
            move_col(self, k, m);
        }
        for k in 1..last - 1 {
            let bump = self.heights[k]
                - self.heights[k + 1]
                - (self.heights[k - 1] - self.heights[k]
                    + (self.heights[k + 1] - self.heights[k + 2]))
                    / 2.0;
            if bump.abs() > 0.02 {
                move_col(self, k, bump * round);
            }
        }
    }

    pub fn thaw(&mut self, dt: f32) {
        let floor = self.capacity * 0.2;
        for h in &mut self.heights {
            let melt = (0.034 + (*h - floor).max(0.0) / 17.65) * dt;
            *h -= (*h).min(melt);
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Flake {
    born: f64,
    x: f32,
    top: f32,
    fall: f32,
    drift: f32,
    wind_at_birth: f32,
    phase: f32,
    sway_rate: f32,
    sway: f32,
    size: f32,
    alpha: f32,
    soft: f32,
    settles: bool,
}

#[derive(Debug, Clone, Copy)]
struct Grain {
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    area: f32,
    size: f32,
    lump: f32,
}

#[derive(Debug, Clone, Copy)]
struct Puff {
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    size: f32,
    alpha: f32,
    life: f32,
    age: f32,
}

#[derive(Debug, Clone, Copy)]
pub struct LooseFlake {
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
    pub phase: f32,
    pub sway_rate: f32,
    pub sway: f32,
    pub fall: f32,
    pub drift: f32,
    pub size: f32,
    pub alpha: f32,
    pub soft: f32,
}

pub struct SnowSim {
    pub width: f32,
    pub height: f32,
    pub amount: f32,
    pub calm: bool,
    pub spacing: f32,
    pub loose_count: usize,
    pub cursor: (f32, f32),
    last_cursor: (f32, f32),
    pub ground: SnowGround,
    flakes: Vec<Flake>,
    grains: Vec<Grain>,
    puffs: Vec<Puff>,
    pub loose: Vec<LooseFlake>,
    now: f64,
    levels_at: f64,
    wind: f32,
    breeze: f32,
    cursor_vx: f32,
    cursor_vy: f32,
    bar_top: Vec<f32>,
    bar_rise: Vec<f32>,
}

impl Default for SnowSim {
    fn default() -> Self {
        Self {
            width: 0.0,
            height: 0.0,
            amount: 1.0,
            calm: false,
            spacing: 3.0,
            loose_count: 0,
            cursor: (-1e6, -1e6),
            last_cursor: (-1e6, -1e6),
            ground: SnowGround::default(),
            flakes: Vec::new(),
            grains: Vec::new(),
            puffs: Vec::new(),
            loose: Vec::new(),
            now: rnd(0.0, 1000.0) as f64,
            levels_at: 0.0,
            wind: 0.0,
            breeze: 0.0,
            cursor_vx: 0.0,
            cursor_vy: 0.0,
            bar_top: Vec::new(),
            bar_rise: Vec::new(),
        }
    }
}

impl SnowSim {
    pub fn set_size(&mut self, width: f32, height: f32) {
        self.width = width;
        self.height = height;
        self.ground.resize(width);
    }

    pub fn set_depth(&mut self, depth: f32) {
        self.ground.capacity = depth;
        if depth <= 0.0 {
            self.ground.heights.fill(0.0);
        }
    }

    pub fn set_levels(&mut self, levels: &[f32]) {
        let h = self.height;
        let dt = ((self.now - self.levels_at) as f32).clamp(1.0 / 120.0, 1.0 / 30.0);
        let same = levels.len() == self.bar_top.len();
        self.bar_top.resize(levels.len(), 0.0);
        self.bar_rise.clear();
        self.bar_rise.resize(levels.len(), 0.0);
        for (i, &lvl) in levels.iter().enumerate() {
            let top = (lvl * h).max(2.0);
            if same {
                self.bar_rise[i] = (top - self.bar_top[i]) / dt;
            }
            self.bar_top[i] = top;
        }
        self.levels_at = self.now;
    }

    fn make_flake(&self, top: f32) -> Flake {
        let big = rnd(0.0, 1.0) < 0.02;
        let n = if big { 1.0 } else { rnd(0.0, 1.0).powf(1.6) };
        Flake {
            born: self.now,
            x: rnd(-30.0, self.width + 30.0),
            top,
            fall: if big {
                rnd(75.0, 100.0)
            } else {
                16.0 + n * 50.0 + rnd(0.0, 10.0)
            } * if self.calm { 0.6 } else { 1.0 },
            drift: 0.35 + 0.65 * n,
            wind_at_birth: self.wind,
            phase: rnd(0.0, 2.0 * PI),
            sway_rate: rnd(0.5, 1.4),
            sway: if big {
                rnd(10.0, 20.0)
            } else {
                rnd(4.0, 9.0) + n * 10.0
            } * if self.calm { 0.5 } else { 1.0 },
            size: if big {
                rnd(8.0, 13.0)
            } else {
                1.4 + n * 4.4 + rnd(0.0, 1.0)
            },
            alpha: if big { 0.28 } else { 0.4 + n * 0.5 },
            soft: if big { 0.95 } else { 0.75 - n * 0.45 },
            settles: !big,
        }
    }

    fn flake_pos(&self, f: &Flake) -> (f32, f32) {
        let age = (self.now - f.born) as f32;
        let ph = f.phase + f.sway_rate * age;
        let y = f.top
            - f.fall
                * (age + 0.12 / (1.3 * f.sway_rate) * ((1.3 * f.phase).cos() - (1.3 * ph).cos()));
        let swayed = f.sway / f.sway_rate
            * (ph.sin() - f.phase.sin()
                + 0.3 / 2.3 * ((2.3 * ph).sin() - (2.3 * f.phase).sin()));
        let span = self.width + 60.0;
        let mut x = f.x + f.drift * (self.wind - f.wind_at_birth) + swayed;
        if span > 0.0 {
            x -= span * ((x + 30.0) / span).floor();
        }
        (x, y)
    }

    pub fn update_frame(&mut self, dt: f32) {
        let dt = dt.min(0.1);
        let steps = ((dt / 0.017).ceil() as usize).max(1);
        self.sweep(dt);
        for _ in 0..steps {
            self.step(dt / steps as f32);
        }
    }

    pub fn step(&mut self, dt: f32) {
        self.now += dt as f64;
        self.wind = wind_drift(self.now);
        self.breeze = breeze_speed(self.now);
        self.obstruct();
        self.fall();
        self.advance_grains(dt);
        self.advance_puffs(dt);
        self.advance_loose(dt);
        if self.ground.capacity > 0.0 {
            self.ground.thaw(dt);
            self.ground.relax(dt);
        }
    }

    fn fall(&mut self) {
        let w = self.width;
        let h = self.height;
        let want = (475.0 * self.amount * w * h / 1e6) as usize;
        if self.flakes.is_empty() {
            while self.flakes.len() < want {
                self.flakes.push(self.make_flake(h + rnd(0.0, h * 0.8)));
            }
        }
        let has_ground = self.ground.capacity > 0.0;
        let mut i = self.flakes.len();
        while i > 0 {
            i -= 1;
            let f = self.flakes[i];
            let (px, py) = self.flake_pos(&f);
            let landed = has_ground && f.settles && px >= 0.0 && px < w && py <= self.ground.at(px);
            if landed {
                let room = (1.0 - self.ground.at(px) / self.ground.capacity).max(0.0);
                self.ground.deposit(f.size * f.size * 1.1 * room, px, true);
            }
            if !landed && py >= -2.0 * f.size {
                continue;
            }
            if self.flakes.len() > want {
                self.flakes.swap_remove(i);
            } else {
                self.flakes[i] = self.make_flake(h + rnd(0.0, 40.0));
            }
        }
        for _ in 0..20 {
            if self.flakes.len() >= want {
                break;
            }
            self.flakes.push(self.make_flake(h + rnd(0.0, h * 0.3)));
        }
    }

    pub fn sweep(&mut self, dt: f32) {
        let last = self.last_cursor;
        self.last_cursor = self.cursor;
        let w = self.width;
        let h = self.height;
        let inside =
            self.cursor.0 >= 0.0 && self.cursor.0 < w && self.cursor.1 >= 0.0 && self.cursor.1 < h;
        let was = inside && last.0 > -1e5 && dt > 0.0 && self.ground.hole_r > 0.0;
        self.ground.hole_r = 0.0;
        self.cursor_vx = 0.0;
        self.cursor_vy = 0.0;
        if !inside {
            return;
        }
        let cx = self.cursor.0 + ARROW_X;
        let cy = h - self.cursor.1 - ARROW_Y;
        let lx = if was { self.ground.hole_x } else { cx };
        let ly = if was { self.ground.hole_y } else { cy };
        let vx = if was { (cx - lx) / dt } else { 0.0 };
        let vy = if was { (cy - ly) / dt } else { 0.0 };
        let speed = vx.hypot(vy);

        if self.ground.capacity > 0.0 && !self.ground.heights.is_empty() {
            let way: f32 = if speed < 20.0 {
                0.0
            } else if vx.abs() > vy.abs() * 0.5 {
                if vx > 0.0 { 1.0 } else { -1.0 }
            } else {
                0.0
            };
            let throw_share = ((speed - 150.0) / 700.0).clamp(0.0, 0.45);
            let n = (((cx - lx).hypot(cy - ly) / (SCOOP * 0.5)).ceil() as usize).max(1);
            let mut flung = 0.0f32;
            let mut over = 0.0f32;
            for k in 1..=n {
                let px = lx + (cx - lx) * k as f32 / n as f32;
                let py = ly + (cy - ly) * k as f32 / n as f32;
                let taken = self.scoop(px, py);
                if taken <= 0.0 {
                    continue;
                }
                flung += taken * throw_share;
                let rest = taken * (1.0 - throw_share) * PACKED;
                let pack = |ground: &mut SnowGround, area: f32, side: f32| -> f32 {
                    let top = (py + SCOOP * 0.5).max(0.0);
                    let near = px + side * SCOOP;
                    let far = px + side * (SCOOP + 24.0);
                    let a = ground.index(near.min(far));
                    let b = ground.index(near.max(far));
                    let before: Vec<f32> = ground.heights[a..=b].to_vec();
                    ground.deposit(area, px + side * (SCOOP + 3.0), false);
                    let mut spill = 0.0;
                    for i in a..=b {
                        let cap = top.max(before[i - a]);
                        if ground.heights[i] > cap {
                            spill += (ground.heights[i] - cap) * SnowGround::COLUMN;
                            ground.heights[i] = cap;
                        }
                    }
                    spill
                };
                if way == 0.0 {
                    let s1 = pack(&mut self.ground, rest / 2.0, -1.0);
                    self.ground.deposit(s1, px - SCOOP - 14.0, false);
                    let s2 = pack(&mut self.ground, rest / 2.0, 1.0);
                    self.ground.deposit(s2, px + SCOOP + 14.0, false);
                } else {
                    let spill = pack(&mut self.ground, rest * 0.3, way) + rest * 0.7;
                    self.ground
                        .deposit(spill * 0.5, px - way * (SCOOP + 2.0), false);
                    over += spill * 0.5;
                }
            }
            let fast = speed.min(800.0);
            if flung >= 14.0 && fast > 300.0 {
                self.throw_lump(flung, cx, cy + SCOOP * 0.5, vx * 0.35, 60.0 + fast * 0.15);
            } else if flung > 0.0 {
                self.release(
                    flung,
                    cx,
                    cy + SCOOP * 0.5,
                    vx * 0.35,
                    60.0 + fast * 0.15,
                    SCOOP,
                    3.0,
                    0.6,
                );
            }
            if over > 0.0 {
                let way = if vx > 0.0 { 1.0 } else { -1.0 };
                self.release(
                    over,
                    cx + way * SCOOP * 0.4,
                    cy + SCOOP + 2.0,
                    vx * 0.4,
                    30.0 + speed.min(600.0) * 0.08,
                    2.0,
                    1.0,
                    0.4,
                );
            }
        }

        self.ground.hole_x = cx;
        self.ground.hole_y = cy;
        self.ground.hole_r = SCOOP;
        self.cursor_vx = vx;
        self.cursor_vy = vy;

        if speed < 20.0 {
            return;
        }
        for i in 0..self.flakes.len() {
            let (px, py) = self.flake_pos(&self.flakes[i]);
            let d2 = (px - cx) * (px - cx) + (py - cy) * (py - cy);
            if d2 < WAKE * WAKE {
                let push = (1.0 - d2.sqrt() / WAKE) * 0.8 * dt;
                self.flakes[i].x += vx * push;
                self.flakes[i].top += vy * push;
            }
        }
        for f in &mut self.loose {
            let d2 = (f.x - cx) * (f.x - cx) + (f.y - cy) * (f.y - cy);
            if d2 < WAKE * WAKE / 4.0 {
                let push = (1.0 - d2.sqrt() / (WAKE / 2.0)) * 0.5;
                f.vx += vx * push;
                f.vy += vy * push;
            }
        }
    }

    fn scoop(&mut self, cx: f32, cy: f32) -> f32 {
        if self.ground.heights.is_empty() {
            return 0.0;
        }
        let mut taken = 0.0;
        let lo = self.ground.index(cx - SCOOP);
        let hi = self.ground.index(cx + SCOOP);
        for i in lo..=hi {
            let dx = (i as f32 + 0.5) * SnowGround::COLUMN - cx;
            if dx.abs() >= SCOOP {
                continue;
            }
            let keep = (cy - (SCOOP * SCOOP - dx * dx).sqrt()).max(0.0);
            let col = &mut self.ground.heights[i];
            if *col > keep {
                taken += (*col - keep) * SnowGround::COLUMN;
                *col = keep;
            }
        }
        taken
    }

    fn obstruct(&mut self) {
        if self.ground.hole_r <= 0.0 {
            return;
        }
        let cx = self.ground.hole_x;
        let cy = self.ground.hole_y;
        let cvx = self.cursor_vx;
        let cvy = self.cursor_vy;

        for i in 0..self.flakes.len() {
            let (px, py) = self.flake_pos(&self.flakes[i]);
            let r = SCOOP + self.flakes[i].size / 2.0;
            let dx = px - cx;
            let dy = py - cy;
            if dx * dx + dy * dy < r * r {
                self.flakes[i].x +=
                    (if dx < 0.0 { -1.0 } else { 1.0 }) * (r * r - dy * dy).sqrt() - dx;
            }
        }
        let collide = |x: &mut f32, y: &mut f32, vx: &mut f32, vy: &mut f32, size: f32| {
            let r = SCOOP + size / 2.0;
            let dx = *x - cx;
            let dy = *y - cy;
            let d = dx.hypot(dy);
            if d >= r || d < 1e-3 {
                return;
            }
            let nx = dx / d;
            let ny = dy / d;
            let into = (*vx - cvx) * nx + (*vy - cvy) * ny;
            *x = cx + nx * r;
            *y = cy + ny * r;
            if into < 0.0 {
                let k = if dy > 0.0 { 1.0 } else { 1.3 };
                *vx -= k * into * nx;
                *vy -= k * into * ny;
            }
        };
        for g in &mut self.grains {
            collide(&mut g.x, &mut g.y, &mut g.vx, &mut g.vy, g.size);
        }
        for f in &mut self.loose {
            collide(&mut f.x, &mut f.y, &mut f.vx, &mut f.vy, f.size);
        }
    }

    fn advance_grains(&mut self, dt: f32) {
        let drag = (-dt * AIR_DRAG).exp();
        let w = self.width;
        let has_ground = self.ground.capacity > 0.0;
        let mut i = self.grains.len();
        while i > 0 {
            i -= 1;
            let g = &mut self.grains[i];
            g.vy -= GRAVITY * dt;
            g.vx *= drag;
            g.vy *= drag;
            g.x += g.vx * dt;
            g.y += g.vy * dt;
            let g_copy = *g;
            let out = g_copy.x < -30.0 || g_copy.x > w + 30.0 || g_copy.y < -20.0;
            let landed = !out
                && g_copy.vy <= 0.0
                && g_copy.y <= if has_ground { self.ground.at(g_copy.x) } else { 0.0 };
            if landed && has_ground {
                self.land(g_copy);
            }
            if landed || out {
                self.grains.swap_remove(i);
            }
        }
    }

    fn land(&mut self, g: Grain) {
        if g.lump <= 0.0 {
            self.ground.deposit(g.area, g.x, true);
            return;
        }
        let speed = (-g.vy).max(0.0);
        let force = (speed / 900.0).clamp(0.35, 1.3);
        let crumbs = g.area * 0.18;
        for at in [-0.3f32, 0.0, 0.3] {
            self.ground
                .deposit((g.area - crumbs) / 3.0, g.x + at * g.size, true);
        }
        let surface = self.ground.at(g.x);
        self.release(
            crumbs,
            g.x,
            surface + 1.0,
            g.vx * 0.3,
            speed * rnd(0.08, 0.16),
            g.size * 0.4,
            1.0,
            0.6,
        );
        let puffs = (MAX_PUFFS.saturating_sub(self.puffs.len()))
            .min((2.0 + g.size * 0.6 * force) as usize);
        for _ in 0..puffs {
            let a = rnd(0.15, PI - 0.15);
            let s = rnd(25.0, 110.0) * force;
            self.puffs.push(Puff {
                x: g.x + rnd(-0.5, 0.5) * g.size,
                y: surface + rnd(0.0, g.size * 0.4),
                vx: a.cos() * s * 1.4 + g.vx * 0.2,
                vy: a.sin() * s * 0.6,
                size: rnd(0.3, 0.6) * g.size + 1.0,
                alpha: rnd(0.1, 0.22),
                life: rnd(0.45, 0.9),
                age: 0.0,
            });
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn release(
        &mut self,
        area: f32,
        x: f32,
        y: f32,
        vx: f32,
        vy: f32,
        spread_x: f32,
        spread_y: f32,
        scatter: f32,
    ) {
        if !(area > 0.05) {
            return;
        }
        let room = MAX_GRAINS.saturating_sub(self.grains.len());
        if room == 0 {
            self.ground.deposit(area, x, true);
            return;
        }
        let count = room.min(((area / 3.0) as usize).clamp(1, 6));
        let mut weights = [0.0f32; 6];
        let mut total = 0.0f32;
        for w in weights.iter_mut().take(count) {
            *w = rnd(0.2, 1.0);
            total += *w;
        }
        for &w in weights.iter().take(count) {
            let a = area * w / total;
            self.grains.push(Grain {
                x: x + rnd(-1.0, 1.0) * spread_x,
                y: y + rnd(0.0, 1.0) * spread_y,
                vx: vx * (1.0 + rnd(-scatter, scatter)) + rnd(-12.0, 12.0),
                vy: vy * (1.0 + rnd(-scatter, scatter)) + rnd(-10.0, 8.0),
                area: a,
                size: (a.sqrt() * 1.05).clamp(1.1, 5.0),
                lump: 0.0,
            });
        }
    }

    fn throw_lump(&mut self, area: f32, x: f32, y: f32, vx: f32, vy: f32) {
        if area < 6.0 {
            self.release(area, x, y, vx, vy, 2.0, 2.0, 0.25);
            return;
        }
        let n = (area / 90.0) as usize + 1;
        for _ in 0..n {
            let a = area / n as f32;
            if self.grains.len() >= MAX_GRAINS {
                self.ground.deposit(a, x, true);
                continue;
            }
            self.grains.push(Grain {
                x: x + rnd(-2.0, 2.0),
                y: y + rnd(-1.0, 1.0),
                vx: vx * (1.0 + rnd(-0.2, 0.2)) + rnd(-25.0, 25.0),
                vy: vy * (1.0 + rnd(-0.2, 0.2)) + rnd(-80.0, 0.0),
                area: a,
                size: (a.sqrt() * 1.05).min(11.0),
                lump: rnd(0.05, 1.0),
            });
        }
    }

    fn advance_puffs(&mut self, dt: f32) {
        let drag = (-dt * PUFF_DRAG).exp();
        let mut i = self.puffs.len();
        while i > 0 {
            i -= 1;
            let p = &mut self.puffs[i];
            p.vx *= drag;
            p.vy *= drag;
            p.x += (p.vx + self.breeze * 0.4) * dt;
            p.y += p.vy * dt;
            p.age += dt;
            if p.age >= p.life {
                self.puffs.swap_remove(i);
            }
        }
    }

    fn bed_at(&self, x: f32) -> (f32, f32) {
        let n = self.bar_top.len();
        if n == 0 {
            return (2.0, 0.0);
        }
        let sp = self.spacing;
        let bar = (self.width - (n - 1) as f32 * sp) / n as f32;
        let i = ((x / (bar + sp)) as isize).clamp(0, (n - 1) as isize) as usize;
        let rising = if self.now - self.levels_at < 0.06 {
            self.bar_rise[i]
        } else {
            0.0
        };
        (self.bar_top[i], rising)
    }

    fn advance_loose(&mut self, dt: f32) {
        let w = self.width;
        let h = self.height;
        while self.loose.len() < self.loose_count {
            let n = rnd(0.0, 1.0);
            self.loose.push(LooseFlake {
                x: rnd(0.0, w),
                y: rnd(0.0, h),
                vx: 0.0,
                vy: 0.0,
                phase: rnd(0.0, 2.0 * PI),
                sway_rate: rnd(0.5, 1.4),
                sway: (rnd(4.0, 9.0) + n * 6.0) * if self.calm { 0.5 } else { 1.0 },
                fall: (25.0 + n * 30.0) * if self.calm { 0.6 } else { 1.0 },
                drift: 0.35 + 0.65 * n,
                size: 1.6 + n * 2.4,
                alpha: 0.55 + n * 0.4,
                soft: 0.6 - n * 0.3,
            });
        }
        if self.loose.len() > self.loose_count {
            self.loose.truncate(self.loose_count);
        }
        let pull = 1.0 - (-dt * PUFF_DRAG).exp();
        let fastest = PUFF_DRAG * h * 1.2 + 40.0;
        let breeze = self.breeze;
        let mut updates = Vec::with_capacity(self.loose.len());
        for f in &self.loose {
            updates.push(self.bed_at(f.x));
        }
        for (f, (bed_raw, rising)) in self.loose.iter_mut().zip(updates) {
            f.phase += f.sway_rate * dt;
            let tx = breeze * f.drift * 0.3
                + f.sway * (f.phase.cos() + 0.3 * (2.3 * f.phase).cos());
            let ty = -f.fall * (1.0 + 0.12 * (1.3 * f.phase).sin());
            f.vx += (tx - f.vx) * pull;
            f.vy += (ty - f.vy) * pull;
            f.x += f.vx * dt;
            f.y += f.vy * dt;
            let r = f.size / 2.0;
            if f.x < r {
                f.x = r;
                f.vx = f.vx.abs() * 0.4;
            } else if f.x > w - r {
                f.x = w - r;
                f.vx = -f.vx.abs() * 0.4;
            }
            let bed = bed_raw + r;
            if f.y < bed {
                f.y = bed;
                if rising > 30.0 && f.vy < rising {
                    f.vy = (rising * rnd(0.7, 1.3)).min(fastest);
                    f.vx += rnd(-0.4, 0.4) * f.vy;
                } else if f.vy < 0.0 {
                    f.vy = 0.0;
                }
            }
        }
    }

    pub fn build_mesh(&self, mesh: &mut SnowMesh) {
        mesh.clear();
        let h = self.height;
        if self.ground.capacity > 0.0 && self.ground.heights.len() >= 2 {
            mesh.drift(&self.ground.heights, 0.0, h);
            for (i, &col) in self.ground.heights.iter().enumerate() {
                let seed = hash(i as f32, 31.7);
                if seed < 0.985 || col < 2.0 {
                    continue;
                }
                let glint = ((self.now as f32 * (0.6 + seed * 1.8) + seed * 90.0)
                    .sin()
                    .max(0.0))
                .powf(28.0);
                if glint > 0.02 {
                    mesh.dot(
                        (i as f32 + 0.5) * SnowGround::COLUMN,
                        h - col + 1.0 + hash(seed, 7.0) * (col - 1.0).min(4.0),
                        0.0,
                        0.0,
                        2.2,
                        glint,
                        0.2,
                        0.0,
                    );
                }
            }
        }
        for f in &self.flakes {
            let (px, py) = self.flake_pos(f);
            if py > h + f.size * 2.0 {
                continue;
            }
            let age = (self.now - f.born) as f32;
            let ph = f.phase + f.sway_rate * age;
            let vx =
                f.drift * self.breeze + f.sway * (ph.cos() + 0.3 * (2.3 * ph).cos());
            let vy = f.fall * (1.0 + 0.12 * (1.3 * ph).sin());
            mesh.dot(px, h - py, vx, vy, f.size, f.alpha, f.soft, 0.0);
        }
        for f in &self.loose {
            mesh.dot(f.x, h - f.y, f.vx, -f.vy, f.size, f.alpha, f.soft, 0.0);
        }
        for g in &self.grains {
            mesh.dot(
                g.x,
                h - g.y,
                g.vx,
                -g.vy,
                g.size,
                0.95,
                if g.lump > 0.0 { 0.25 } else { 0.5 },
                g.lump,
            );
        }
        for p in &self.puffs {
            mesh.dot(
                p.x,
                h - p.y,
                0.0,
                0.0,
                p.size,
                p.alpha * (1.0 - p.age / p.life),
                1.0,
                0.0,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(g: &SnowGround) -> f32 {
        g.heights.iter().sum::<f32>() * SnowGround::COLUMN
    }

    #[test]
    fn port_snow_test() {
        let mut g = SnowGround::default();
        g.resize(200.0);
        assert_eq!(g.heights.len(), 100);
        g.deposit(50.0, 100.0, true);
        assert!((area(&g) - 50.0).abs() < 0.01);
        assert!(g.at(100.0) > g.at(60.0));

        for _ in 0..200 {
            g.deposit(40.0, 100.0, true);
        }
        let before = area(&g);
        for _ in 0..100 {
            g.relax(0.016);
        }
        assert!((area(&g) - before).abs() < 0.5);
        for i in 0..g.heights.len() - 1 {
            assert!((g.heights[i] - g.heights[i + 1]).abs() < SnowGround::STEEPEST + 0.2);
        }

        let mut held = SnowGround::default();
        held.resize(200.0);
        held.heights.fill(10.0);
        held.hole_x = 100.0;
        held.hole_y = 8.0;
        held.hole_r = 6.0;
        for i in 47..=52 {
            held.heights[i] = 2.0;
        }
        for _ in 0..600 {
            held.relax(0.016);
        }
        for i in 0..100 {
            assert!(held.room(i) >= 0.0);
        }
        assert!(held.heights[50] < 2.5);

        for _ in 0..2000 {
            g.thaw(0.5);
        }
        assert_eq!(area(&g), 0.0);

        let mut snow = SnowSim::default();
        snow.set_size(120.0, 60.0);
        snow.loose_count = 10;
        snow.set_levels(&[0.0, 0.0, 0.0]);
        for _ in 0..400 {
            snow.step(0.016);
        }
        assert_eq!(snow.loose.len(), 10);
        for f in &snow.loose {
            assert!(f.y < 2.0 + f.size);
        }
        snow.set_levels(&[0.5, 0.5, 0.5]);
        snow.step(0.016);
        for f in &snow.loose {
            assert!(f.vy > 100.0);
        }
        let mut highest = 0.0f32;
        for _ in 0..30 {
            snow.step(0.016);
            for f in &snow.loose {
                highest = highest.max(f.y);
            }
        }
        assert!(highest > 45.0);
        for _ in 0..600 {
            snow.step(0.016);
        }
        for f in &snow.loose {
            assert!(f.y >= 30.0 && f.y < 30.0 + f.size && f.vy <= 0.0);
        }

        let mut window = SnowSim::default();
        window.set_size(200.0, 100.0);
        window.amount = 0.0;
        window.ground.heights.fill(10.0);
        let total = area(&window.ground);
        fn run(window: &mut SnowSim, at: (f32, f32)) {
            window.cursor = at;
            for _ in 0..60 {
                window.sweep(0.016);
                window.step(0.016);
            }
        }
        run(&mut window, (100.0, 140.0));
        assert!(window.ground.at(104.0) > 9.0);
        run(&mut window, (100.0, 90.0));
        assert!(window.ground.at(104.0) < 1.0);
        assert!(area(&window.ground) > total * 0.8);
        run(&mut window, (40.0, 90.0));
        window.ground.heights.fill(10.0);
        window.cursor = (50.0, 90.0);
        window.sweep(0.016);
        assert!(window.ground.at(54.0 + 20.0) >= 10.0);
    }
}
