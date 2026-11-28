
use std::f32::consts::TAU;

pub const RATE: u32 = 22_050;
pub const LOOP_SECS: f32 = 8.0;

struct Noise(u32);

impl Noise {
    fn next(&mut self) -> f32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        (x as f32 / u32::MAX as f32) * 2.0 - 1.0
    }
}

fn n_samples(secs: f32) -> usize {
    (secs * RATE as f32) as usize
}

fn sine(freq: f32, t: f32) -> f32 {
    (TAU * freq * t).sin()
}

fn decay(t: f32, t0: f32, tau: f32) -> f32 {
    if t < t0 {
        0.0
    } else {
        (-(t - t0) / tau).exp()
    }
}

struct Band {
    b0: f32,
    a1: f32,
    a2: f32,
    x1: f32,
    x2: f32,
    y1: f32,
    y2: f32,
}

impl Band {
    fn new(freq: f32, q: f32) -> Band {
        let w = TAU * freq / RATE as f32;
        let alpha = w.sin() / (2.0 * q);
        let a0 = 1.0 + alpha;
        Band { b0: alpha / a0, a1: -2.0 * w.cos() / a0, a2: (1.0 - alpha) / a0, x1: 0.0, x2: 0.0, y1: 0.0, y2: 0.0 }
    }
    fn run(&mut self, x: f32) -> f32 {
        let y = self.b0 * (x - self.x2) - self.a1 * self.y1 - self.a2 * self.y2;
        self.x2 = self.x1;
        self.x1 = x;
        self.y2 = self.y1;
        self.y1 = y;
        y
    }
}

struct Low(f32, f32);

impl Low {
    fn new(cutoff: f32) -> Low {
        Low(1.0 - (-TAU * cutoff / RATE as f32).exp(), 0.0)
    }
    fn run(&mut self, x: f32) -> f32 {
        self.1 += self.0 * (x - self.1);
        self.1
    }
}

fn normalise(v: &mut [f32], peak: f32) {
    let m = v.iter().fold(0.0f32, |a, x| a.max(x.abs())).max(1e-6);
    for x in v.iter_mut() {
        *x *= peak / m;
    }
}

fn declick(v: &mut [f32]) {
    let n = (RATE as usize / 400).min(v.len() / 2);
    for i in 0..n {
        let k = i as f32 / n as f32;
        v[i] *= k;
        let last = v.len() - 1 - i;
        v[last] *= k;
    }
}

fn looped(mut render: impl FnMut(f32) -> f32) -> Vec<f32> {
    let n = n_samples(LOOP_SECS);
    let tail = n_samples(0.25);
    let raw: Vec<f32> = (0..n + tail).map(|i| render(i as f32 / RATE as f32)).collect();
    let mut out = raw[..n].to_vec();
    for i in 0..tail {
        let w = i as f32 / tail as f32;
        out[i] = raw[i] * w + raw[n + i] * (1.0 - w);
    }
    out
}


#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layer {
    Night,
    Tension,
    Pulse,
    Chase,
}

pub const LAYERS: [Layer; 4] = [Layer::Night, Layer::Tension, Layer::Pulse, Layer::Chase];

pub fn layer(l: Layer) -> Vec<f32> {
    let mut v = match l {
        Layer::Night => night(),
        Layer::Tension => tension(),
        Layer::Pulse => pulse(),
        Layer::Chase => chase(),
    };
    normalise(&mut v, 0.8);
    v
}

fn night() -> Vec<f32> {
    let mut rng = Noise(0x1234_5678);
    let mut wind = Low::new(380.0);
    let chirps: Vec<f32> = (0..9).map(|i| 0.4 + i as f32 * 0.87).collect();
    looped(move |t| {
        let swell = 0.65 + 0.35 * sine(0.25, t);
        let pad = 0.5 * sine(55.0, t) + 0.35 * sine(82.5, t) + 0.2 * sine(110.0, t + 0.1) + 0.12 * sine(165.0, t);
        let w = wind.run(rng.next()) * 0.9 * (0.5 + 0.5 * sine(0.125, t + 0.3));
        let mut c = 0.0;
        for &c0 in &chirps {
            for k in 0..3 {
                let s = t - (c0 + k as f32 * 0.07);
                if (0.0..0.045).contains(&s) {
                    c += 0.07 * sine(4300.0, s) * (std::f32::consts::PI * s / 0.045).sin();
                }
            }
        }
        pad * 0.55 * swell + w + c
    })
}

fn tension() -> Vec<f32> {
    let mut rng = Noise(0x9e37_79b9);
    let mut hiss = Band::new(2600.0, 2.0);
    looped(move |t| {
        let drone = 0.5 * sine(55.0, t) + 0.5 * sine(58.25, t) + 0.25 * sine(220.0, t) + 0.25 * sine(233.0, t);
        let rise = (t / LOOP_SECS * std::f32::consts::PI).sin().powi(2);
        let h = hiss.run(rng.next()) * 2.0 * rise * 0.5;
        let creak = 0.18 * sine(1760.0 + 40.0 * sine(0.25, t), t) * rise * rise;
        drone * 0.5 + h + creak
    })
}

fn pulse() -> Vec<f32> {
    looped(|t| {
        let beat = (t * 2.0).fract() / 2.0;
        let lub = sine(62.0 - 30.0 * beat.min(0.2), t) * decay(beat, 0.0, 0.07) * 1.0;
        let dub = sine(52.0 - 20.0 * (beat - 0.16).clamp(0.0, 0.2), t) * decay(beat, 0.16, 0.07) * 0.65;
        let off = (t * 2.0 + 0.5).fract() / 2.0;
        let bar = (t / 2.0).floor() as i32 % 4;
        let f = if bar == 2 { 58.25 } else { 55.0 };
        let pluck = (sine(f * 2.0, t) * 0.6 + sine(f * 4.0, t) * 0.25) * decay(off, 0.0, 0.14) * 0.5;
        lub + dub + pluck
    })
}

fn chase() -> Vec<f32> {
    let mut rng = Noise(0xdead_beef);
    let mut hat = Band::new(7200.0, 1.2);
    let mut snare = Band::new(1800.0, 0.8);
    looped(move |t| {
        let sixteenth = (t * 8.0).fract() / 8.0;
        let idx = (t * 8.0).floor() as i32;
        let accent = if idx % 2 == 0 { 0.55 } else { 1.0 };
        let h = hat.run(rng.next()) * decay(sixteenth, 0.0, 0.018) * accent * 2.2;
        let beat = (t * 2.0).fract() / 2.0;
        let is_backbeat = ((t * 2.0).floor() as i32) % 2 == 1;
        let s = if is_backbeat { snare.run(rng.next()) * decay(beat, 0.0, 0.07) * 3.0 } else { 0.0 };
        let st = (t / 2.0).fract() * 2.0;
        let stab = (sine(880.0, t) + 0.8 * sine(932.0, t) + 0.3 * sine(1864.0, t)) * decay(st, 0.0, 0.22) * 0.22;
        h * 0.35 + s * 0.4 + stab
    })
}


#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Sfx {
    BinLid,
    Bark(u8),
    Hiss,
    Sprinkler,
    ScreenDoor,
    PorchClick,
    Shout(u8),
    Stinger(u8),
    Success,
    Caught,
    NearMiss,
    Note,
}

pub const ALL_SFX: [Sfx; 16] = [
    Sfx::BinLid,
    Sfx::Bark(0),
    Sfx::Bark(1),
    Sfx::Bark(2),
    Sfx::Hiss,
    Sfx::Sprinkler,
    Sfx::ScreenDoor,
    Sfx::PorchClick,
    Sfx::Shout(0),
    Sfx::Shout(1),
    Sfx::Shout(2),
    Sfx::Stinger(1),
    Sfx::Stinger(3),
    Sfx::Success,
    Sfx::Caught,
    Sfx::NearMiss,
];

pub fn sfx(s: Sfx) -> Vec<f32> {
    let mut v = match s {
        Sfx::BinLid => bin_lid(),
        Sfx::Bark(voice) => bark(voice),
        Sfx::Hiss => hiss(),
        Sfx::Sprinkler => sprinkler(),
        Sfx::ScreenDoor => screen_door(),
        Sfx::PorchClick => porch_click(),
        Sfx::Shout(voice) => shout(voice),
        Sfx::Stinger(level) => stinger(level),
        Sfx::Success => success(),
        Sfx::Caught => caught(),
        Sfx::NearMiss => near_miss(),
        Sfx::Note => note(),
    };
    normalise(&mut v, 0.85);
    declick(&mut v);
    v
}

fn render(secs: f32, mut f: impl FnMut(f32) -> f32) -> Vec<f32> {
    (0..n_samples(secs)).map(|i| f(i as f32 / RATE as f32)).collect()
}

fn bin_lid() -> Vec<f32> {
    let mut rng = Noise(7);
    let mut ring = Band::new(1400.0, 6.0);
    let hits = [(0.0, 1.0), (0.22, 0.45), (0.36, 0.25), (0.45, 0.12)];
    render(0.9, move |t| {
        let mut out = 0.0;
        for (t0, a) in hits {
            let e = decay(t, t0, 0.09 + a * 0.2);
            let metal = sine(312.0, t) + 0.8 * sine(523.0, t) + 0.6 * sine(787.0, t) + 0.5 * sine(1131.0, t) + 0.3 * sine(1789.0, t);
            out += a * e * metal * 0.3;
            out += a * decay(t, t0, 0.012) * ring.run(rng.next()) * 2.0;
        }
        out
    })
}

fn bark(voice: u8) -> Vec<f32> {
    let pitch = [1.0f32, 0.72, 1.35][voice as usize % 3];
    let mut rng = Noise(11 + voice as u32);
    let mut f1 = Band::new(650.0 * pitch.sqrt(), 4.0);
    let mut f2 = Band::new(1250.0 * pitch.sqrt(), 5.0);
    let mut phase = 0.0f32;
    render(0.75, move |t| {
        let mut out = 0.0;
        for (i, t0) in [0.0f32, 0.3].into_iter().enumerate() {
            let s = t - t0;
            if !(0.0..0.2).contains(&s) {
                continue;
            }
            let f = (310.0 - 130.0 * s / 0.2) * pitch * (1.0 - 0.06 * i as f32);
            phase = (phase + f / RATE as f32).fract();
            let glottal = (1.0 - 2.0 * phase) + 0.25 * rng.next();
            let env = (s / 0.012).min(1.0) * decay(s, 0.0, 0.07);
            out += (f1.run(glottal) + 0.7 * f2.run(glottal)) * env * 3.0;
        }
        out
    })
}

fn hiss() -> Vec<f32> {
    let mut rng = Noise(21);
    let mut band = Band::new(5200.0, 0.7);
    render(0.6, move |t| {
        let env = (t / 0.04).min(1.0) * (1.0 - t / 0.6).max(0.0).powf(1.5);
        band.run(rng.next()) * env * 3.0
    })
}

fn sprinkler() -> Vec<f32> {
    let mut rng = Noise(33);
    let mut spray = Band::new(4200.0, 0.8);
    let mut tick = Band::new(2200.0, 3.0);
    render(2.4, move |t| {
        let n = rng.next();
        let swish = 0.55 + 0.45 * sine(0.9, t);
        let ticks: f32 = (0..9).map(|i| i as f32 * 0.25).map(|t0| decay(t, t0, 0.012) * 1.6).sum();
        let tk = tick.run(n) * ticks;
        spray.run(n) * 1.6 * swish * (t / 0.1).min(1.0) * (1.0 - (t - 2.0).max(0.0) / 0.4).max(0.0) + tk * 0.4
    })
}

fn screen_door() -> Vec<f32> {
    let mut rng = Noise(44);
    let mut slap = Band::new(900.0, 1.5);
    render(0.95, move |t| {
        let squeak = if t < 0.5 {
            let f = 700.0 + 500.0 * (t / 0.5) + 30.0 * sine(22.0, t);
            0.3 * sine(f, t) * (t / 0.03).min(1.0) * (1.0 - t / 0.5)
        } else {
            0.0
        };
        let s = t - 0.62;
        let bang = if s >= 0.0 { (slap.run(rng.next()) * 2.5 + sine(95.0, s) * 1.2) * decay(s, 0.0, 0.05) } else { 0.0 };
        let twang = 0.15 * sine(260.0, t) * decay(t, 0.62, 0.18);
        squeak + bang + twang
    })
}

fn porch_click() -> Vec<f32> {
    let mut rng = Noise(55);
    let mut b = Band::new(3000.0, 2.0);
    render(0.5, move |t| {
        let click = b.run(rng.next()) * (decay(t, 0.0, 0.006) + 0.6 * decay(t, 0.09, 0.008)) * 3.0;
        let hum = 0.12 * sine(120.0, t) * (t / 0.2).min(1.0) * decay(t, 0.12, 0.25);
        click + hum
    })
}

fn shout(voice: u8) -> Vec<f32> {
    let (f0, f1c, f2c) = [(125.0f32, 700.0f32, 1150.0f32), (205.0, 800.0, 1350.0), (155.0, 560.0, 1000.0)][voice as usize % 3];
    let mut f1 = Band::new(f1c, 5.0);
    let mut f2 = Band::new(f2c, 6.0);
    let mut rng = Noise(66 + voice as u32);
    let mut phase = 0.0f32;
    render(0.55, move |t| {
        let f = f0 * (1.0 + 0.35 * decay(t, 0.0, 0.08) - 0.2 * (t / 0.55));
        phase = (phase + f / RATE as f32).fract();
        let glottal = (1.0 - 2.0 * phase) + 0.15 * rng.next();
        let env = (t / 0.025).min(1.0) * (1.0 - t / 0.55).max(0.0).powf(0.7);
        (f1.run(glottal) + 0.8 * f2.run(glottal)) * env * 2.5
    })
}

fn stinger(level: u8) -> Vec<f32> {
    let level = level.clamp(1, 3);
    let notes: &[f32] = match level {
        1 => &[110.0, 155.5],
        2 => &[110.0, 155.5, 233.0],
        _ => &[110.0, 155.5, 233.0, 880.0, 932.0],
    };
    render(0.5 + 0.35 * level as f32, move |t| {
        let mut out = 0.0;
        for (i, f) in notes.iter().enumerate() {
            let tau = 0.25 + 0.15 * level as f32 - 0.03 * i as f32;
            out += (sine(*f, t) + 0.4 * sine(f * 2.0, t)) * decay(t, 0.0, tau) * 0.5;
        }
        out * (t / 0.01).min(1.0)
    })
}

fn success() -> Vec<f32> {
    let notes = [(220.0f32, 0.0f32), (277.2, 0.1), (329.6, 0.2), (440.0, 0.3)];
    render(1.3, move |t| {
        let mut out = 0.0;
        for (f, t0) in notes {
            out += (sine(f, t) + 0.3 * sine(f * 3.0, t)) * decay(t, t0, 0.22) * 0.4;
        }
        out + 0.3 * sine(110.0, t) * decay(t, 0.3, 0.4)
    })
}

fn caught() -> Vec<f32> {
    let mut rng = Noise(77);
    let mut low = Low::new(500.0);
    render(1.1, move |t| {
        let thud = sine(58.0 - 25.0 * t.min(0.4), t) * decay(t, 0.0, 0.25) * 1.4;
        let crash = low.run(rng.next()) * decay(t, 0.0, 0.2) * 2.0;
        let wail = 0.25 * sine(380.0 - 180.0 * (t / 1.1), t) * decay(t, 0.05, 0.5);
        thud + crash + wail
    })
}

fn near_miss() -> Vec<f32> {
    let mut rng = Noise(88);
    let mut band = Band::new(900.0, 0.6);
    render(1.4, move |t| {
        let w = band.run(rng.next()) * (t / 0.1).min(1.0) * decay(t, 0.0, 0.35) * 2.5;
        let hb = |t0: f32| sine(55.0, t) * decay(t, t0, 0.09) * 1.1;
        w + hb(0.35) + 0.6 * hb(0.5) + hb(0.95) + 0.6 * hb(1.12)
    })
}

fn note() -> Vec<f32> {
    let mut rng = Noise(99);
    let mut b = Band::new(2500.0, 1.0);
    render(0.18, move |t| b.run(rng.next()) * decay(t, 0.0, 0.03) * 1.5 + 0.1 * sine(660.0, t) * decay(t, 0.0, 0.05))
}

pub fn to_wav(samples: &[f32]) -> Vec<u8> {
    let data_len = (samples.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&RATE.to_le_bytes());
    out.extend_from_slice(&(RATE * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for s in samples {
        out.extend_from_slice(&((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
    }
    out
}

pub fn dump(dir: &std::path::Path) -> std::process::ExitCode {
    if let Err(e) = std::fs::create_dir_all(dir) {
        eprintln!("urban_life: {e}");
        return std::process::ExitCode::FAILURE;
    }
    let mut files: Vec<(String, Vec<f32>)> = LAYERS.into_iter().map(|l| (format!("music-{l:?}"), layer(l))).collect();
    files.extend(ALL_SFX.into_iter().chain([Sfx::Note]).map(|s| (format!("sfx-{s:?}"), sfx(s))));
    for (name, samples) in files {
        let path = dir.join(format!("{name}.wav"));
        if let Err(e) = std::fs::write(&path, to_wav(&samples)) {
            eprintln!("urban_life: {}: {e}", path.display());
            return std::process::ExitCode::FAILURE;
        }
        println!("{} ({:.1} s)", path.display(), samples.len() as f32 / RATE as f32);
    }
    std::process::ExitCode::SUCCESS
}
