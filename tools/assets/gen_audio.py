import math
import wave
from pathlib import Path
import numpy as np
from scipy import signal

SR = 44100
ROOT = Path(__file__).resolve().parents[2]
OUT_DIR = ROOT / "assets" / "audio"


def rng_for(name):
    h = 2166136261
    for ch in name.encode("utf-8"):
        h = ((h ^ ch) * 16777619) & 0xFFFFFFFF
    return np.random.default_rng(h)


def colored_noise(n, beta, rng):
    if n <= 0:
        return np.zeros(0, dtype=np.float64)
    w = rng.standard_normal(n)
    if beta == 0.0:
        return w
    spec = np.fft.rfft(w)
    freqs = np.fft.rfftfreq(n, 1.0 / SR)
    scale = np.ones_like(freqs)
    mask = freqs > 0.0
    scale[mask] = (freqs[mask] / 1000.0) ** (-0.5 * beta)
    scale[0] = 0.0
    out = np.fft.irfft(spec * scale, n=n)
    std = np.std(out)
    return out / std if std > 1e-12 else out


def bp_filter(x, f_lo, f_hi, order=3):
    nyq = 0.5 * SR
    lo = max(20.0, min(f_lo, nyq * 0.92)) / nyq
    hi = max(lo + 0.002, min(f_hi, nyq * 0.96)) / nyq
    sos = signal.butter(order, [lo, hi], btype="bandpass", output="sos")
    return signal.sosfilt(sos, x)


def lp_filter(x, fc, order=3):
    nyq = 0.5 * SR
    w = max(20.0, min(fc, nyq * 0.96)) / nyq
    sos = signal.butter(order, w, btype="lowpass", output="sos")
    return signal.sosfilt(sos, x)


def hp_filter(x, fc, order=2):
    nyq = 0.5 * SR
    w = max(12.0, min(fc, nyq * 0.94)) / nyq
    sos = signal.butter(order, w, btype="highpass", output="sos")
    return signal.sosfilt(sos, x)


def peak_resonator(x, fc, q):
    nyq = 0.5 * SR
    w0 = max(25.0, min(fc, nyq * 0.92)) / nyq
    b, a = signal.iirpeak(w0, max(0.5, q))
    return signal.lfilter(b, a, x)


def modal_bank(exc, modes):
    out = np.zeros_like(exc)
    for freq, q, gain in modes:
        out += peak_resonator(exc, freq, q) * gain
    return out


def env_ad(n, attack_s, decay_s, curve=1.0):
    t = np.arange(n, dtype=np.float64) / SR
    a = np.clip(t / max(attack_s, 1e-4), 0.0, 1.0)
    a = 0.5 - 0.5 * np.cos(np.pi * a)
    d = np.exp(-((t / max(decay_s, 1e-4)) ** curve))
    return a * d


def env_asr(n, attack_s, release_s):
    out = np.ones(n, dtype=np.float64)
    na = min(n, max(1, int(round(attack_s * SR))))
    nr = min(n, max(1, int(round(release_s * SR))))
    out[:na] = 0.5 - 0.5 * np.cos(np.pi * np.linspace(0.0, 1.0, na))
    out[-nr:] *= 0.5 + 0.5 * np.cos(np.pi * np.linspace(0.0, 1.0, nr))
    return out


def add_at(buf, chunk, start_s, gain=1.0):
    idx = int(round(start_s * SR))
    if idx >= len(buf) or idx + len(chunk) <= 0:
        return
    src0 = max(0, -idx)
    dst0 = max(0, idx)
    length = min(len(chunk) - src0, len(buf) - dst0)
    if length > 0:
        buf[dst0:dst0 + length] += chunk[src0:src0 + length] * gain


def add_at_stereo(buf, chunk, start_s, pan=0.0, gain=1.0):
    ang = (np.clip(pan, -1.0, 1.0) + 1.0) * (0.25 * np.pi)
    add_at(buf[0], chunk, start_s, gain * math.cos(ang))
    add_at(buf[1], chunk, start_s, gain * math.sin(ang))


def multi_tap_reverb(x, wet=0.22, decay=0.35, room=1.0, rng=None):
    if rng is None:
        rng = np.random.default_rng(42)
    base_taps = np.array([0.011, 0.017, 0.023, 0.031, 0.043, 0.059, 0.079, 0.107, 0.143, 0.191]) * room
    tail_len = int(round((base_taps[-1] + decay * 2.5) * SR))
    ir = np.zeros(tail_len, dtype=np.float64)
    for k, dt in enumerate(base_taps):
        idx = int(round(dt * SR))
        if idx < tail_len:
            sign = 1.0 if (k % 2 == 0) else -1.0
            ir[idx] += sign * (0.72 ** k)
    diff_t = np.arange(tail_len, dtype=np.float64) / SR
    diff = colored_noise(tail_len, 0.8, rng) * np.exp(-diff_t / max(decay, 0.03))
    diff = lp_filter(diff, 3800.0 / max(0.5, math.sqrt(room)), order=2)
    ir += diff * 0.12
    ir[0] = 0.0
    ir_norm = np.sqrt(np.sum(ir * ir)) + 1e-12
    ir = ir / ir_norm
    rev = signal.fftconvolve(x, ir, mode="full")[:len(x)]
    return (1.0 - wet) * x + wet * rev


def seamless_loop_mono(x, length_s, fade_s):
    n = int(round(length_s * SR))
    fade = min(n // 3, int(round(fade_s * SR)))
    if len(x) < n + fade:
        raise ValueError("input shorter than loop + fade")
    out = x[:n].copy()
    ang = np.linspace(0.0, 0.5 * np.pi, fade)
    out[:fade] = out[:fade] * np.sin(ang) + x[n:n + fade] * np.cos(ang)
    return out


def seamless_loop_stereo(left, right, length_s, fade_s):
    l = seamless_loop_mono(left, length_s, fade_s)
    r = seamless_loop_mono(right, length_s, fade_s)
    return np.vstack([l, r])


def swept_sine(n, f0, f1, curve=1.0, vib_hz=0.0, vib_depth=0.0):
    t = np.arange(n, dtype=np.float64) / SR
    u = np.linspace(0.0, 1.0, n)
    freq = f0 + (f1 - f0) * (u ** curve)
    if vib_hz > 0.0 and vib_depth != 0.0:
        freq = freq * (1.0 + vib_depth * np.sin(2.0 * np.pi * vib_hz * t))
    phase = 2.0 * np.pi * np.cumsum(np.maximum(freq, 1.0)) / SR
    return np.sin(phase)


def glottal_source(n, f_arr, roughness=0.04, open_q=0.55, rng=None):
    if rng is None:
        rng = np.random.default_rng(7)
    f = np.maximum(f_arr, 20.0)
    if roughness > 0.0:
        jitter = lp_filter(rng.standard_normal(n), 35.0, order=2)
        jitter = jitter / (np.std(jitter) + 1e-9)
        f = f * np.clip(1.0 + roughness * jitter, 0.7, 1.35)
    phase = np.cumsum(f / SR) % 1.0
    g = np.zeros(n, dtype=np.float64)
    m = phase < open_q
    u = phase[m] / open_q
    g[m] = 0.5 * (1.0 - np.cos(np.pi * u))
    r = ~m
    v = (phase[r] - open_q) / max(1e-6, 1.0 - open_q)
    g[r] = 0.5 * (1.0 + np.cos(np.pi * v))
    g = np.diff(g, prepend=g[0]) * SR / np.maximum(f, 40.0)
    return g


def formant_chain(x, formants):
    y = x.copy()
    acc = np.zeros_like(x)
    for freq, q, gain in formants:
        acc += peak_resonator(y, freq, q) * gain
    return acc


def granular_burst(length_s, count, f_range, q_range, dur_range, spread_s, rng, beta=0.2, power=1.5):
    n = int(round(length_s * SR))
    out = np.zeros(n, dtype=np.float64)
    for _ in range(count):
        t0 = (rng.random() ** power) * spread_s
        gdur = rng.uniform(dur_range[0], dur_range[1])
        gn = max(24, int(round(gdur * SR)))
        grain = colored_noise(gn, beta, rng) * env_ad(gn, gdur * 0.12, gdur * 0.35)
        fc = rng.uniform(f_range[0], f_range[1])
        q = rng.uniform(q_range[0], q_range[1])
        grain = peak_resonator(grain, fc, q)
        add_at(out, grain, t0, rng.uniform(0.35, 1.0))
    return out


def bird_phrase(kind, rng):
    if kind == "a":
        n = int(round(0.56 * SR))
        out = np.zeros(n, dtype=np.float64)
        notes = [
            (0.01, 0.12, 2650.0, 3950.0, 26.0, 0.032, 0.9),
            (0.14, 0.15, 3850.0, 2700.0, 20.0, 0.028, 1.0),
            (0.31, 0.11, 2950.0, 4250.0, 30.0, 0.035, 0.8),
            (0.43, 0.10, 4150.0, 3250.0, 22.0, 0.022, 0.65),
        ]
    elif kind == "b":
        n = int(round(0.46 * SR))
        out = np.zeros(n, dtype=np.float64)
        notes = [
            (0.01, 0.085, 3250.0, 4650.0, 36.0, 0.04, 0.95),
            (0.11, 0.095, 3500.0, 4900.0, 32.0, 0.035, 1.0),
            (0.22, 0.090, 4750.0, 3450.0, 26.0, 0.025, 0.85),
            (0.33, 0.095, 3600.0, 4400.0, 34.0, 0.03, 0.72),
        ]
    else:
        n = int(round(0.52 * SR))
        out = np.zeros(n, dtype=np.float64)
        notes = [
            (0.01, 0.16, 1850.0, 2320.0, 14.0, 0.022, 0.95),
            (0.19, 0.21, 2280.0, 1680.0, 12.0, 0.020, 1.0),
        ]
    for st, dur, f0, f1, vib, vd, g in notes:
        ln = int(round(dur * SR))
        s = swept_sine(ln, f0, f1, 0.9, vib, vd)
        s += 0.22 * swept_sine(ln, f0 * 2.0, f1 * 2.0, 0.9, vib, vd)
        breath = bp_filter(rng.standard_normal(ln), min(f0, f1) * 0.7, max(f0, f1) * 1.3, order=2) * 0.06
        chunk = (s + breath) * env_asr(ln, dur * 0.18, dur * 0.35)
        add_at(out, chunk, st, g)
    return multi_tap_reverb(out, wet=0.22, decay=0.28, room=1.4, rng=rng)


def cricket_phrase(rng, base_hz=4350.0):
    n = int(round(0.32 * SR))
    out = np.zeros(n, dtype=np.float64)
    for k in range(3):
        dur = 0.056
        ln = int(round(dur * SR))
        t = np.arange(ln, dtype=np.float64) / SR
        tooth = 0.5 + 0.5 * np.sin(2.0 * np.pi * 48.0 * t)
        carrier = np.sin(2.0 * np.pi * (base_hz + k * 25.0) * t)
        harm = 0.28 * np.sin(2.0 * np.pi * (base_hz * 2.0) * t)
        chunk = (carrier + harm) * (tooth ** 1.3) * env_asr(ln, 0.008, 0.016)
        add_at(out, chunk, 0.01 + k * 0.078, 0.95 - k * 0.08)
    return multi_tap_reverb(out, wet=0.14, decay=0.18, room=1.1, rng=rng)


def owl_phrase(rng):
    n = int(round(1.15 * SR))
    out = np.zeros(n, dtype=np.float64)
    for st, dur, f0, f1, g in [(0.04, 0.28, 415.0, 385.0, 0.88), (0.44, 0.48, 380.0, 338.0, 1.0)]:
        ln = int(round(dur * SR))
        tone = swept_sine(ln, f0, f1, 1.2, 5.2, 0.015)
        tone += 0.14 * swept_sine(ln, f0 * 2.0, f1 * 2.0, 1.2, 5.2, 0.015)
        air = bp_filter(colored_noise(ln, 0.8, rng), 260.0, 950.0, order=2) * 0.14
        chunk = (tone + air) * env_asr(ln, 0.06, 0.16)
        add_at(out, chunk, st, g)
    return multi_tap_reverb(out, wet=0.36, decay=0.45, room=1.8, rng=rng)


def pigeon_phrase(rng):
    n = int(round(0.95 * SR))
    out = np.zeros(n, dtype=np.float64)
    syllables = [
        (0.02, 0.22, 470.0, 545.0, 29.0, 0.85),
        (0.27, 0.30, 530.0, 445.0, 27.0, 1.0),
        (0.61, 0.20, 465.0, 425.0, 25.0, 0.72),
    ]
    for st, dur, f0, f1, trill, g in syllables:
        ln = int(round(dur * SR))
        t = np.arange(ln, dtype=np.float64) / SR
        am = 0.78 + 0.22 * np.sin(2.0 * np.pi * trill * t)
        tone = swept_sine(ln, f0, f1, 1.1, trill, 0.022)
        tone += 0.18 * swept_sine(ln, f0 * 2.0, f1 * 2.0, 1.1, trill, 0.022)
        air = bp_filter(colored_noise(ln, 0.9, rng), 340.0, 1100.0, order=2) * 0.10
        chunk = (tone * am + air) * env_asr(ln, 0.04, 0.09)
        add_at(out, chunk, st, g)
    return multi_tap_reverb(out, wet=0.22, decay=0.28, room=1.3, rng=rng)


def crow_phrase(rng):
    n = int(round(0.92 * SR))
    out = np.zeros(n, dtype=np.float64)
    for st, dur, f0, f1, g in [(0.02, 0.31, 610.0, 430.0, 1.0), (0.42, 0.34, 590.0, 395.0, 0.88)]:
        ln = int(round(dur * SR))
        u = np.linspace(0.0, 1.0, ln)
        t = np.arange(ln, dtype=np.float64) / SR
        f = f0 + (f1 - f0) * (u ** 1.35)
        f = f * (1.0 + 0.08 * np.sin(2.0 * np.pi * 44.0 * t))
        src = glottal_source(ln, f, roughness=0.14, open_q=0.45, rng=rng)
        rasp = bp_filter(rng.standard_normal(ln), 900.0, 3600.0, order=2) * 0.35
        vox = formant_chain(src + rasp, [(920.0, 4.5, 1.0), (1780.0, 5.5, 0.85), (2950.0, 6.0, 0.45)])
        chunk = vox * env_asr(ln, 0.022, 0.11)
        add_at(out, chunk, st, g)
    return multi_tap_reverb(out, wet=0.24, decay=0.30, room=1.5, rng=rng)


def gen_amb_wind(rng):
    dur, fade = 10.0, 1.5
    tot = int(round((dur + fade) * SR))
    t = np.arange(tot, dtype=np.float64) / SR
    ch = []
    for k in range(2):
        p = k * 1.4
        base = colored_noise(tot, 1.45, rng)
        low_gust = 0.68 + 0.32 * np.sin(2.0 * np.pi * 0.17 * t + p) * np.cos(2.0 * np.pi * 0.09 * t + 0.5)
        body = bp_filter(base, 45.0, 340.0, order=3) * low_gust
        mid = bp_filter(colored_noise(tot, 1.0, rng), 260.0, 1150.0, order=3) * (0.45 + 0.35 * np.sin(2.0 * np.pi * 0.23 * t + 1.1 + p))
        howl = peak_resonator(colored_noise(tot, 0.6, rng), 520.0 + 18.0 * k, 9.0) * np.maximum(0.0, np.sin(2.0 * np.pi * 0.14 * t + 0.4 + p)) ** 2 * 0.16
        air = bp_filter(colored_noise(tot, 0.7, rng), 1200.0, 3800.0, order=2) * (0.14 + 0.10 * np.sin(2.0 * np.pi * 0.31 * t + p))
        ch.append(body * 1.0 + mid * 0.52 + howl + air)
    return seamless_loop_stereo(ch[0], ch[1], dur, fade)


def rain_bed_raw(tot, dur_tot, rng):
    shared = bp_filter(colored_noise(tot, 0.45, rng), 450.0, 7500.0, order=2) * 0.32
    ch = []
    for _ in range(2):
        sheet = bp_filter(colored_noise(tot, 0.35, rng), 800.0, 9500.0, order=2) * 0.48
        patter = bp_filter(colored_noise(tot, 0.85, rng), 240.0, 1800.0, order=2) * 0.34
        drops = np.zeros(tot, dtype=np.float64)
        for _ in range(360):
            t0 = rng.uniform(0.0, dur_tot - 0.04)
            gn = int(round(rng.uniform(0.006, 0.018) * SR))
            g = peak_resonator(rng.standard_normal(gn), rng.uniform(1400.0, 6200.0), rng.uniform(3.0, 8.0)) * env_ad(gn, 0.001, 0.004)
            add_at(drops, g, t0, rng.uniform(0.18, 0.65))
        ch.append(shared + sheet + patter + drops * 0.45)
    return ch


def gen_amb_rain(rng):
    dur, fade = 10.0, 1.5
    tot = int(round((dur + fade) * SR))
    ch = rain_bed_raw(tot, dur + fade, rng)
    return seamless_loop_stereo(ch[0], ch[1], dur, fade)


def gen_amb_rain_indoor(rng):
    dur, fade = 10.0, 1.5
    tot = int(round((dur + fade) * SR))
    raw = rain_bed_raw(tot, dur + fade, rng)
    ch = []
    for k in range(2):
        m = lp_filter(raw[k], 720.0, order=3)
        m += peak_resonator(raw[k], 145.0, 2.5) * 0.16
        ch.append(multi_tap_reverb(m, wet=0.28, decay=0.35, room=0.75, rng=rng))
    return seamless_loop_stereo(ch[0], ch[1], dur, fade)


def gen_amb_city(rng):
    dur, fade = 10.0, 1.5
    tot = int(round((dur + fade) * SR))
    t = np.arange(tot, dtype=np.float64) / SR
    hum = 0.06 * np.sin(2.0 * np.pi * 60.0 * t) + 0.04 * np.sin(2.0 * np.pi * 120.0 * t)
    ch = []
    for k in range(2):
        rumble = bp_filter(colored_noise(tot, 1.55, rng), 32.0, 220.0, order=3) * 0.95
        wash = bp_filter(colored_noise(tot, 1.1, rng), 180.0, 1100.0, order=2) * (0.34 + 0.14 * np.sin(2.0 * np.pi * 0.19 * t + k * 1.5))
        tire_swells = np.zeros(tot, dtype=np.float64)
        for st in np.linspace(0.8 + k * 0.6, dur + fade - 1.5, 4):
            ln = int(round(2.4 * SR))
            sw = bp_filter(colored_noise(ln, 1.0, rng), 120.0, 750.0, order=2) * env_asr(ln, 0.9, 1.1)
            add_at(tire_swells, sw, st, rng.uniform(0.25, 0.5))
        ch.append(rumble + wash + tire_swells + hum)
    return seamless_loop_stereo(ch[0], ch[1], dur, fade)


def gen_amb_water(rng):
    dur, fade = 10.0, 1.5
    tot = int(round((dur + fade) * SR))
    t = np.arange(tot, dtype=np.float64) / SR
    ch = []
    for k in range(2):
        flow = bp_filter(colored_noise(tot, 1.0, rng), 180.0, 2800.0, order=2) * (0.65 + 0.25 * np.sin(2.0 * np.pi * 0.28 * t + k * 1.1))
        foam = bp_filter(colored_noise(tot, 0.4, rng), 1800.0, 6200.0, order=2) * (0.20 + 0.12 * np.cos(2.0 * np.pi * 0.37 * t + k))
        bubbles = np.zeros(tot, dtype=np.float64)
        for _ in range(190):
            t0 = rng.uniform(0.0, dur + fade - 0.08)
            bdur = rng.uniform(0.018, 0.055)
            bn = int(round(bdur * SR))
            f0 = rng.uniform(340.0, 1450.0)
            b = swept_sine(bn, f0, f0 * rng.uniform(1.25, 1.65), 0.7) * env_ad(bn, 0.003, bdur * 0.38)
            add_at(bubbles, b, t0, rng.uniform(0.08, 0.28))
        ch.append(flow + foam + bubbles)
    return seamless_loop_stereo(ch[0], ch[1], dur, fade)


def gen_amb_birds_day(rng):
    dur, fade = 12.0, 1.5
    tot = int(round((dur + fade) * SR))
    buf = np.zeros((2, tot), dtype=np.float64)
    for k in range(2):
        buf[k] = bp_filter(colored_noise(tot, 1.25, rng), 60.0, 950.0, order=2) * 0.12
    events = [
        (0.4, "a", -0.65, 0.72),
        (1.9, "b", 0.55, 0.65),
        (3.4, "c", -0.20, 0.55),
        (5.1, "p", 0.70, 0.52),
        (6.6, "a", 0.35, 0.68),
        (8.2, "b", -0.58, 0.60),
        (9.8, "c", 0.15, 0.58),
        (11.1, "b", -0.35, 0.62),
    ]
    for st, kind, pan, gain in events:
        if kind == "p":
            phrase = pigeon_phrase(rng)
        else:
            phrase = bird_phrase(kind, rng)
        add_at_stereo(buf, phrase, st, pan=pan, gain=gain)
    return seamless_loop_stereo(buf[0], buf[1], dur, fade)


def cricket_trill(rng, base_hz):
    pulses = int(rng.integers(2, 6))
    gap = rng.uniform(0.055, 0.105)
    dur = rng.uniform(0.035, 0.07)
    tooth_hz = rng.uniform(38.0, 62.0)
    n = int(round((0.05 + pulses * gap + dur) * SR))
    out = np.zeros(n, dtype=np.float64)
    for k in range(pulses):
        d = dur * rng.uniform(0.8, 1.2)
        ln = int(round(d * SR))
        t = np.arange(ln, dtype=np.float64) / SR
        f0 = base_hz * rng.uniform(0.992, 1.008)
        tooth = 0.5 + 0.5 * np.sin(2.0 * np.pi * tooth_hz * t + rng.uniform(0.0, 6.28))
        carrier = np.sin(2.0 * np.pi * f0 * t)
        harm = rng.uniform(0.06, 0.22) * np.sin(2.0 * np.pi * f0 * 2.0 * t)
        chunk = (carrier + harm) * (tooth ** 1.3) * env_asr(ln, 0.006, 0.014)
        add_at(out, chunk, 0.01 + k * gap * rng.uniform(0.9, 1.1), rng.uniform(0.6, 1.0))
    return multi_tap_reverb(out, wet=rng.uniform(0.1, 0.3), decay=0.2, room=rng.uniform(0.9, 1.6), rng=rng)


def gen_amb_crickets_night(rng):
    dur, fade = 29.0, 2.0
    tot = int(round((dur + fade) * SR))
    buf = np.zeros((2, tot), dtype=np.float64)
    for k in range(2):
        buf[k] = bp_filter(colored_noise(tot, 1.4, rng), 45.0, 520.0, order=2) * 0.10
        swell = bp_filter(colored_noise(tot, 0.0, rng), 3600.0, 5400.0, order=2)
        mod = np.abs(np.interp(np.arange(tot), np.linspace(0, tot, 40), rng.uniform(0.0, 1.0, 40)))
        buf[k] += swell * mod * 0.012
    singers = [
        (rng.uniform(3900.0, 4150.0), rng.uniform(-0.9, -0.3), 0.36, (0.4, 1.9)),
        (rng.uniform(4250.0, 4500.0), rng.uniform(0.2, 0.9), 0.32, (0.55, 2.5)),
        (rng.uniform(4600.0, 4900.0), rng.uniform(-0.4, 0.4), 0.22, (0.9, 4.0)),
        (rng.uniform(3500.0, 3800.0), rng.uniform(-0.8, 0.8), 0.18, (1.4, 5.0)),
    ]
    for hz, pan, gain, (lo, hi) in singers:
        st = rng.uniform(0.1, hi)
        while st < dur + fade - 0.6:
            if rng.uniform() < 0.08:
                st += rng.uniform(1.5, 4.0)
                continue
            add_at_stereo(buf, cricket_trill(rng, hz), st, pan=float(np.clip(pan + rng.uniform(-0.15, 0.15), -1.0, 1.0)), gain=gain * rng.uniform(0.55, 1.15))
            st += rng.uniform(lo, hi) * rng.choice([1.0, 1.0, 0.5, 1.7])
    add_at_stereo(buf, owl_phrase(rng), rng.uniform(9.0, 17.0), pan=-0.55, gain=0.22)
    return seamless_loop_stereo(buf[0], buf[1], dur, fade)


def gen_amb_drain(rng):
    dur, fade = 10.0, 1.5
    tot = int(round((dur + fade) * SR))
    buf = np.zeros((2, tot), dtype=np.float64)
    for k in range(2):
        draft = colored_noise(tot, 1.45, rng)
        pipe = modal_bank(draft, [(92.0, 5.5, 0.55), (186.0, 7.0, 0.35), (370.0, 6.5, 0.18)])
        trickle = bp_filter(colored_noise(tot, 0.85, rng), 320.0, 2600.0, order=2) * 0.28
        buf[k] = pipe * 0.52 + trickle
    for _ in range(18):
        t0 = rng.uniform(0.3, dur + fade - 0.6)
        dn = int(round(0.045 * SR))
        f0 = rng.uniform(750.0, 1800.0)
        drip = swept_sine(dn, f0, f0 * 1.9, 0.65) * env_ad(dn, 0.002, 0.012)
        drip_pad = np.pad(drip, (0, int(round(0.45 * SR))))
        drip_wet = multi_tap_reverb(drip_pad, wet=0.68, decay=0.45, room=1.6, rng=rng)
        add_at_stereo(buf, drip_wet, t0, pan=rng.uniform(-0.75, 0.75), gain=rng.uniform(0.35, 0.75))
    return seamless_loop_stereo(buf[0], buf[1], dur, fade)


def gen_amb_indoor(rng):
    dur, fade = 10.0, 1.5
    tot = int(round((dur + fade) * SR))
    t = np.arange(tot, dtype=np.float64) / SR
    hum = 0.045 * np.sin(2.0 * np.pi * 60.0 * t) + 0.025 * np.sin(2.0 * np.pi * 120.0 * t + 0.4) + 0.012 * np.sin(2.0 * np.pi * 180.0 * t)
    ch = []
    for _k in range(2):
        room = bp_filter(colored_noise(tot, 1.5, rng), 38.0, 380.0, order=3) * 0.62
        air = bp_filter(colored_noise(tot, 1.1, rng), 280.0, 1600.0, order=2) * 0.16
        ch.append(room + air + hum)
    return seamless_loop_stereo(ch[0], ch[1], dur, fade)


def gen_step_asphalt(rng):
    n = int(round(0.16 * SR))
    heel = swept_sine(n, 140.0, 52.0, 2.2) * env_ad(n, 0.002, 0.018) * 0.65
    tap = bp_filter(colored_noise(n, 0.4, rng), 550.0, 2900.0, order=3) * env_ad(n, 0.002, 0.016) * 0.75
    grit = granular_burst(0.16, 18, (1800.0, 5600.0), (2.5, 6.0), (0.004, 0.012), 0.055, rng) * 0.48
    out = heel + tap + grit
    return multi_tap_reverb(out, wet=0.14, decay=0.12, room=0.7, rng=rng)


def gen_step_grass(rng):
    n = int(round(0.22 * SR))
    thump = swept_sine(n, 85.0, 38.0, 2.0) * env_ad(n, 0.005, 0.028) * 0.35
    swish = bp_filter(colored_noise(n, 0.35, rng), 700.0, 4800.0, order=2) * env_ad(n, 0.014, 0.062) * 0.78
    blades = granular_burst(0.22, 34, (1600.0, 6800.0), (2.0, 5.5), (0.008, 0.024), 0.095, rng) * 0.55
    return thump + swish + blades


def gen_step_gravel(rng):
    n = int(round(0.24 * SR))
    thud = swept_sine(n, 110.0, 48.0, 2.1) * env_ad(n, 0.004, 0.024) * 0.32
    stones = granular_burst(0.24, 58, (1200.0, 6800.0), (3.5, 9.5), (0.004, 0.014), 0.12, rng, beta=0.1, power=1.2) * 1.0
    roll = bp_filter(colored_noise(n, 0.5, rng), 800.0, 3400.0, order=2) * env_ad(n, 0.012, 0.068) * 0.35
    return thud + stones + roll


def gen_step_wood(rng):
    n = int(round(0.19 * SR))
    exc = colored_noise(n, 0.6, rng) * env_ad(n, 0.0015, 0.012)
    plank = modal_bank(exc, [(128.0, 5.5, 0.95), (255.0, 6.5, 0.68), (512.0, 7.5, 0.38), (940.0, 6.0, 0.18)])
    tap = bp_filter(colored_noise(n, 0.4, rng), 900.0, 3200.0, order=2) * env_ad(n, 0.001, 0.010) * 0.42
    return multi_tap_reverb(plank + tap, wet=0.16, decay=0.14, room=0.55, rng=rng)


def gen_step_metal(rng):
    n = int(round(0.28 * SR))
    exc = colored_noise(n, 0.2, rng) * env_ad(n, 0.001, 0.008)
    plate = modal_bank(exc, [(342.0, 14.0, 0.72), (784.0, 18.0, 0.58), (1490.0, 22.0, 0.42), (2640.0, 18.0, 0.25)])
    click = bp_filter(rng.standard_normal(n), 2200.0, 7200.0, order=2) * env_ad(n, 0.0008, 0.008) * 0.55
    return multi_tap_reverb(plate + click, wet=0.18, decay=0.22, room=0.9, rng=rng)


def gen_step_water(rng):
    n = int(round(0.26 * SR))
    plop = swept_sine(n, 290.0, 520.0, 0.8) * env_ad(n, 0.003, 0.028) * 0.38
    splash = bp_filter(colored_noise(n, 0.25, rng), 950.0, 6800.0, order=2) * env_ad(n, 0.006, 0.068) * 0.85
    drops = granular_burst(0.26, 28, (1800.0, 6400.0), (4.0, 10.0), (0.005, 0.016), 0.13, rng) * 0.52
    return plop + splash + drops


def gen_step_snow(rng):
    n = int(round(0.24 * SR))
    thud = lp_filter(colored_noise(n, 1.3, rng), 260.0, order=2) * env_ad(n, 0.010, 0.045) * 0.55
    crunch = granular_burst(0.24, 65, (1900.0, 7800.0), (2.2, 5.5), (0.006, 0.018), 0.11, rng, beta=0.0, power=1.15) * 0.95
    squeak = bp_filter(colored_noise(n, 0.1, rng), 2400.0, 4200.0, order=3) * env_ad(n, 0.016, 0.055) * 0.42
    return thud + crunch + squeak


def gen_step_indoor(rng):
    n = int(round(0.18 * SR))
    exc = colored_noise(n, 0.7, rng) * env_ad(n, 0.0015, 0.010)
    body = modal_bank(exc, [(165.0, 4.5, 0.85), (390.0, 5.0, 0.48), (1120.0, 4.5, 0.22)])
    return multi_tap_reverb(body, wet=0.22, decay=0.16, room=0.5, rng=rng)


def gen_jump(rng):
    n = int(round(0.24 * SR))
    push = swept_sine(n, 115.0, 240.0, 0.75) * env_ad(n, 0.005, 0.055) * 0.62
    whoosh = bp_filter(colored_noise(n, 0.7, rng), 320.0, 2100.0, order=2) * env_ad(n, 0.016, 0.068) * 0.78
    scuff = granular_burst(0.24, 16, (1100.0, 3800.0), (2.5, 5.0), (0.006, 0.015), 0.045, rng) * 0.35
    return push + whoosh + scuff


def gen_land(rng):
    n = int(round(0.30 * SR))
    thud = swept_sine(n, 145.0, 36.0, 2.4) * env_ad(n, 0.002, 0.052) * 0.95
    body = lp_filter(colored_noise(n, 1.2, rng), 420.0, order=3) * env_ad(n, 0.004, 0.058) * 0.75
    scatter = granular_burst(0.30, 30, (900.0, 4600.0), (2.5, 6.0), (0.005, 0.016), 0.095, rng) * 0.55
    return multi_tap_reverb(thud + body + scatter, wet=0.15, decay=0.16, room=0.8, rng=rng)


def gen_climb(rng):
    n = int(round(0.24 * SR))
    scrape = bp_filter(colored_noise(n, 0.45, rng), 850.0, 4200.0, order=2) * env_ad(n, 0.006, 0.048) * 0.72
    claws = granular_burst(0.24, 24, (1800.0, 6200.0), (3.5, 8.0), (0.004, 0.012), 0.085, rng) * 0.85
    thump = swept_sine(n, 145.0, 72.0, 1.8) * env_ad(n, 0.004, 0.025) * 0.38
    return scrape + claws + thump


def gen_swim(rng):
    n = int(round(0.48 * SR))
    churn = bp_filter(colored_noise(n, 0.8, rng), 260.0, 2400.0, order=2) * env_asr(n, 0.06, 0.18) * 0.82
    spray = bp_filter(colored_noise(n, 0.3, rng), 1400.0, 5800.0, order=2) * env_ad(n, 0.04, 0.14) * 0.52
    bubbles = np.zeros(n, dtype=np.float64)
    for _ in range(22):
        t0 = rng.uniform(0.02, 0.34)
        bn = int(round(rng.uniform(0.018, 0.048) * SR))
        f0 = rng.uniform(240.0, 780.0)
        b = swept_sine(bn, f0, f0 * 1.55, 0.7) * env_ad(bn, 0.004, 0.018)
        add_at(bubbles, b, t0, rng.uniform(0.18, 0.42))
    return churn + spray + bubbles


def gen_wing_flap(rng):
    n = int(round(0.46 * SR))
    out = np.zeros(n, dtype=np.float64)
    for st, g in [(0.01, 1.0), (0.17, 0.82)]:
        ln = int(round(0.22 * SR))
        thump = swept_sine(ln, 125.0, 52.0, 1.6) * env_ad(ln, 0.012, 0.048) * 0.75
        feathers = bp_filter(colored_noise(ln, 0.55, rng), 650.0, 4400.0, order=2) * env_ad(ln, 0.010, 0.055) * 0.85
        air = lp_filter(colored_noise(ln, 1.1, rng), 420.0, order=2) * env_ad(ln, 0.018, 0.065) * 0.65
        add_at(out, thump + feathers + air, st, g)
    return multi_tap_reverb(out, wet=0.14, decay=0.18, room=1.2, rng=rng)


def gen_rustle(rng):
    n = int(round(0.65 * SR))
    t = np.arange(n, dtype=np.float64) / SR
    mod = 0.68 + 0.32 * np.sin(2.0 * np.pi * 6.5 * t)
    leaves = bp_filter(colored_noise(n, 0.45, rng), 750.0, 4200.0, order=2) * env_asr(n, 0.11, 0.28) * mod * 0.68
    crackle = lp_filter(granular_burst(0.65, 28, (900.0, 2600.0), (1.2, 2.6), (0.025, 0.055), 0.36, rng, power=0.6), 2200.0, order=2) * 0.10
    return leaves + crackle


def gen_splash(rng):
    n = int(round(0.58 * SR))
    plunge = swept_sine(n, 360.0, 125.0, 1.4) * env_ad(n, 0.005, 0.065) * 0.52
    burst = bp_filter(colored_noise(n, 0.45, rng), 650.0, 6400.0, order=2) * env_ad(n, 0.012, 0.14) * 0.95
    drops = granular_burst(0.58, 48, (1200.0, 5800.0), (4.5, 11.0), (0.006, 0.022), 0.38, rng, power=1.3) * 0.65
    return multi_tap_reverb(plunge + burst + drops, wet=0.18, decay=0.22, room=1.0, rng=rng)


def gen_door_creak(rng):
    n = int(round(0.72 * SR))
    t = np.arange(n, dtype=np.float64) / SR
    rate = 68.0 + 48.0 * np.sin(np.pi * t / 0.72) ** 1.3 + 12.0 * np.sin(2.0 * np.pi * 6.5 * t)
    phase = np.cumsum(rate / SR) % 1.0
    imp = (phase < (rate / SR * 1.8)).astype(np.float64)
    imp = imp * (0.75 + 0.25 * rng.standard_normal(n))
    wood = modal_bank(imp, [(310.0, 8.0, 0.65), (685.0, 11.0, 0.95), (1240.0, 12.0, 0.65), (2180.0, 10.0, 0.32)])
    wood = wood * env_asr(n, 0.08, 0.18)
    return multi_tap_reverb(wood, wet=0.24, decay=0.26, room=0.8, rng=rng)


def gen_cat_flap(rng):
    n = int(round(0.42 * SR))
    out = np.zeros(n, dtype=np.float64)
    for st, g, f0 in [(0.01, 1.0, 290.0), (0.14, 0.58, 320.0), (0.24, 0.26, 340.0)]:
        ln = int(round(0.12 * SR))
        exc = colored_noise(ln, 0.45, rng) * env_ad(ln, 0.001, 0.012)
        flap = modal_bank(exc, [(f0, 4.5, 0.85), (f0 * 2.4, 5.5, 0.55), (1650.0, 4.0, 0.35)])
        slap = bp_filter(rng.standard_normal(ln), 900.0, 3800.0, order=2) * env_ad(ln, 0.001, 0.010) * 0.48
        add_at(out, flap + slap, st, g)
    return multi_tap_reverb(out, wet=0.16, decay=0.15, room=0.55, rng=rng)


def gen_bin_open(rng):
    n = int(round(0.46 * SR))
    out = np.zeros(n, dtype=np.float64)
    exc = colored_noise(int(round(0.18 * SR)), 0.5, rng) * env_ad(int(round(0.18 * SR)), 0.002, 0.025)
    hollow = modal_bank(exc, [(145.0, 6.0, 0.9), (320.0, 7.5, 0.65), (690.0, 6.5, 0.35)])
    add_at(out, hollow, 0.01, 0.95)
    sq_n = int(round(0.22 * SR))
    squeak = swept_sine(sq_n, 1480.0, 1920.0, 0.85, 18.0, 0.025) * env_asr(sq_n, 0.03, 0.06) * 0.22
    add_at(out, squeak, 0.06, 0.7)
    exc2 = colored_noise(int(round(0.16 * SR)), 0.4, rng) * env_ad(int(round(0.16 * SR)), 0.002, 0.022)
    clack = modal_bank(exc2, [(195.0, 5.5, 0.8), (540.0, 6.0, 0.5)])
    add_at(out, clack, 0.24, 0.75)
    return multi_tap_reverb(out, wet=0.18, decay=0.20, room=0.85, rng=rng)


def gen_bin_crash(rng):
    n = int(round(0.95 * SR))
    out = np.zeros(n, dtype=np.float64)
    thud = swept_sine(n, 140.0, 38.0, 2.2) * env_ad(n, 0.002, 0.095) * 0.85
    exc = colored_noise(n, 0.25, rng) * env_ad(n, 0.002, 0.045)
    clang = modal_bank(exc, [(215.0, 9.0, 0.85), (468.0, 12.0, 0.72), (890.0, 14.0, 0.58), (1540.0, 16.0, 0.42), (2420.0, 14.0, 0.26)])
    rattle = granular_burst(0.95, 54, (600.0, 4800.0), (5.0, 14.0), (0.008, 0.032), 0.58, rng, power=1.4) * 0.85
    out = thud + clang + rattle
    exc2 = colored_noise(int(round(0.32 * SR)), 0.3, rng) * env_ad(int(round(0.32 * SR)), 0.003, 0.035)
    bounce = modal_bank(exc2, [(230.0, 8.5, 0.65), (520.0, 11.0, 0.52), (1120.0, 12.0, 0.35)])
    add_at(out, bounce, 0.26, 0.58)
    return multi_tap_reverb(out, wet=0.26, decay=0.32, room=1.2, rng=rng)


def gen_eat_crunch(rng):
    n = int(round(0.46 * SR))
    out = np.zeros(n, dtype=np.float64)
    for st, g in [(0.01, 1.0), (0.14, 0.88), (0.28, 0.72)]:
        bite = granular_burst(0.14, 34, (900.0, 6400.0), (2.2, 6.5), (0.004, 0.014), 0.065, rng, beta=0.05)
        jaw = swept_sine(int(round(0.08 * SR)), 155.0, 85.0, 1.8) * env_ad(int(round(0.08 * SR)), 0.004, 0.022) * 0.28
        add_at(out, bite, st, g)
        add_at(out, jaw, st, g)
    return out


def gen_chew(rng):
    n = int(round(0.44 * SR))
    out = np.zeros(n, dtype=np.float64)
    for st, g, f0 in [(0.005, 1.0, 140.0), (0.17, 0.55, 165.0)]:
        crunch = granular_burst(0.12, 26, (380.0, 2600.0), (1.6, 4.5), (0.006, 0.02), 0.05, rng, beta=0.3, power=1.1)
        ln = int(round(0.1 * SR))
        jaw = swept_sine(ln, f0, f0 * 0.55, 1.6) * env_ad(ln, 0.003, 0.03) * 0.6
        squelch = bp_filter(colored_noise(ln, 0.8, rng), 250.0, 1200.0, order=2) * env_ad(ln, 0.01, 0.05) * 0.5
        add_at(out, crunch, st, g)
        add_at(out, jaw + squelch, st, g)
    peak = max(float(np.max(np.abs(out))), 1e-9)
    return np.tanh(3.0 * out / peak)


def gen_drink_lap(rng):
    n = int(round(0.48 * SR))
    out = np.zeros(n, dtype=np.float64)
    for st, g, f0 in [(0.01, 0.95, 320.0), (0.15, 1.0, 355.0), (0.30, 0.82, 335.0)]:
        ln = int(round(0.12 * SR))
        plop = swept_sine(ln, f0, f0 * 1.75, 0.85) * env_ad(ln, 0.005, 0.026) * 0.55
        wet = bp_filter(colored_noise(ln, 0.35, rng), 900.0, 4200.0, order=2) * env_ad(ln, 0.006, 0.032) * 0.72
        add_at(out, plop + wet, st, g)
    return out


def gen_dig_earth(rng):
    n = int(round(0.48 * SR))
    out = np.zeros(n, dtype=np.float64)
    for st, g in [(0.02, 0.75), (0.21, 0.62)]:
        ln = int(round(0.24 * SR))
        scrape = bp_filter(colored_noise(ln, 0.75, rng), 280.0, 1800.0, order=2) * env_ad(ln, 0.022, 0.075) * 0.68
        soil = granular_burst(0.24, 24, (700.0, 3200.0), (2.0, 5.0), (0.009, 0.022), 0.12, rng, power=0.7) * 0.42
        thump = swept_sine(ln, 98.0, 48.0, 1.9) * env_ad(ln, 0.014, 0.042) * 0.22
        add_at(out, scrape + soil + thump, st, g)
    return out


def gen_sniff(rng):
    n = int(round(0.62 * SR))
    out = np.zeros(n, dtype=np.float64)
    for st, ln_s, g, lo, hi in [(0.01, 0.07, 0.72, 1300.0, 5200.0), (0.12, 0.065, 0.86, 1400.0, 5600.0), (0.23, 0.075, 0.8, 1200.0, 5400.0), (0.345, 0.11, 1.0, 1100.0, 6000.0)]:
        ln = int(round(ln_s * SR))
        air = bp_filter(colored_noise(ln, 0.4, rng), lo, hi, order=2)
        nasal = peak_resonator(air, 2600.0 + 400.0 * rng.random(), 3.5) * 0.55
        shape = env_ad(ln, ln_s * 0.25, ln_s * 0.45, curve=1.6)
        add_at(out, (air * 0.7 + nasal) * shape, st, g)
    return out


def gen_car_pass(rng, wet_road=False):
    dur = 1.65
    n = int(round(dur * SR))
    t = np.arange(n, dtype=np.float64) / SR
    tau = (t - 0.72) / 0.24
    doppler = 1.0 - 0.16 * np.tanh(tau)
    prox = 1.0 / (1.0 + tau * tau)
    eng = np.sin(2.0 * np.pi * np.cumsum(82.0 * doppler) / SR) * 0.32
    eng += np.sin(2.0 * np.pi * np.cumsum(164.0 * doppler) / SR) * 0.18
    tires = bp_filter(colored_noise(n, 1.15, rng), 75.0, 620.0, order=3) * (prox ** 0.85) * 0.95
    air = bp_filter(colored_noise(n, 0.75, rng), 380.0, 2200.0, order=2) * (prox ** 1.1) * 0.62
    out = (eng * (prox ** 0.9) + tires + air) * env_asr(n, 0.18, 0.32)
    if wet_road:
        spray = bp_filter(colored_noise(n, 0.25, rng), 1300.0, 6800.0, order=2) * (prox ** 1.0) * 0.78
        out = out + spray * env_asr(n, 0.14, 0.28)
    return out


def gen_car_horn(rng):
    n = int(round(0.68 * SR))
    out = np.zeros(n, dtype=np.float64)
    for st, dur, g in [(0.02, 0.18, 0.92), (0.26, 0.30, 1.0)]:
        ln = int(round(dur * SR))
        t = np.arange(ln, dtype=np.float64) / SR
        s = np.zeros(ln, dtype=np.float64)
        for f0 in (398.0, 498.0):
            for h in range(1, 7):
                s += (1.0 / (h ** 1.15)) * np.sin(2.0 * np.pi * f0 * h * t)
        s = bp_filter(s, 300.0, 3200.0, order=2) * env_asr(ln, 0.012, 0.032)
        add_at(out, s, st, g)
    return multi_tap_reverb(out, wet=0.28, decay=0.35, room=1.6, rng=rng)


def gen_shutter(rng):
    n = int(round(0.18 * SR))
    out = np.zeros(n, dtype=np.float64)
    for st, g, f0 in [(0.004, 1.0, 2200.0), (0.048, 0.82, 1850.0)]:
        ln = int(round(0.055 * SR))
        snap = bp_filter(rng.standard_normal(ln), 1400.0, 8200.0, order=2) * env_ad(ln, 0.0008, 0.008)
        body = modal_bank(snap, [(f0, 4.5, 0.6), (f0 * 1.9, 5.5, 0.4)])
        add_at(out, snap * 0.65 + body * 0.55, st, g)
    return out


def gen_lid_clank(rng):
    n = int(round(0.62 * SR))
    exc = colored_noise(n, 0.2, rng) * env_ad(n, 0.001, 0.015)
    ring = modal_bank(exc, [(485.0, 18.0, 0.8), (945.0, 24.0, 0.72), (1560.0, 26.0, 0.48), (2410.0, 22.0, 0.28)])
    settle = granular_burst(0.62, 12, (700.0, 3200.0), (10.0, 18.0), (0.012, 0.035), 0.35, rng, power=1.6) * 0.45
    return multi_tap_reverb(ring + settle, wet=0.22, decay=0.26, room=1.0, rng=rng)


def gen_rummage(rng):
    n = int(round(0.68 * SR))
    out = np.zeros(n, dtype=np.float64)
    for st, dur, g in [(0.02, 0.22, 0.85), (0.19, 0.24, 1.0), (0.39, 0.25, 0.78)]:
        ln = int(round(dur * SR))
        crinkle = bp_filter(colored_noise(ln, 0.35, rng), 900.0, 5600.0, order=2) * env_asr(ln, 0.03, 0.08) * 0.62
        bits = granular_burst(dur, 28, (1100.0, 6200.0), (3.0, 7.5), (0.006, 0.020), dur * 0.75, rng) * 0.75
        add_at(out, crinkle + bits, st, g)
    return out


def gen_stash(rng):
    n = int(round(0.38 * SR))
    rustle = bp_filter(colored_noise(n, 0.55, rng), 650.0, 3400.0, order=2) * env_ad(n, 0.015, 0.085) * 0.65
    exc = colored_noise(n, 0.5, rng) * env_ad(n, 0.003, 0.025)
    tuck = modal_bank(exc, [(240.0, 5.0, 0.55), (520.0, 7.0, 0.38)])
    chime = swept_sine(n, 587.0, 592.0) * env_ad(n, 0.012, 0.11) * 0.22
    return rustle + tuck + chime


def gen_kingdom(rng):
    n = int(round(1.05 * SR))
    out = np.zeros(n, dtype=np.float64)
    for st, freq, g in [(0.02, 293.66, 0.80), (0.14, 440.0, 0.86), (0.28, 587.33, 1.0)]:
        ln = int(round(0.72 * SR))
        t = np.arange(ln, dtype=np.float64) / SR
        note = np.sin(2.0 * np.pi * freq * t) + 0.35 * np.sin(2.0 * np.pi * freq * 2.0 * t) * np.exp(-t / 0.18) + 0.14 * np.sin(2.0 * np.pi * freq * 3.0 * t) * np.exp(-t / 0.10)
        note *= env_ad(ln, 0.028, 0.26)
        add_at(out, note, st, g)
    return multi_tap_reverb(out, wet=0.35, decay=0.45, room=1.5, rng=rng)


def gen_rest(rng):
    n = int(round(0.72 * SR))
    nest = bp_filter(colored_noise(n, 0.75, rng), 320.0, 2200.0, order=2) * env_asr(n, 0.12, 0.28) * 0.75
    sigh = bp_filter(colored_noise(n, 1.0, rng), 240.0, 920.0, order=2) * env_asr(n, 0.18, 0.30) * 0.45
    warm = swept_sine(n, 260.0, 195.0, 1.2) * env_asr(n, 0.14, 0.26) * 0.18
    return nest + sigh + warm


def gen_drop_item(rng):
    n = int(round(0.26 * SR))
    out = np.zeros(n, dtype=np.float64)
    for st, g, f0 in [(0.005, 1.0, 155.0), (0.095, 0.42, 185.0), (0.155, 0.18, 210.0)]:
        ln = int(round(0.08 * SR))
        thud = swept_sine(ln, f0, f0 * 0.55, 1.8) * env_ad(ln, 0.002, 0.020) * 0.75
        tap = bp_filter(colored_noise(ln, 0.5, rng), 600.0, 2800.0, order=2) * env_ad(ln, 0.001, 0.012) * 0.62
        add_at(out, thud + tap, st, g)
    return out


def gen_heartbeat(rng):
    n = int(round(0.48 * SR))
    out = np.zeros(n, dtype=np.float64)
    for st, f0, f1, g in [(0.02, 74.0, 42.0, 1.0), (0.19, 62.0, 38.0, 0.72)]:
        ln = int(round(0.16 * SR))
        s = swept_sine(ln, f0, f1, 1.7) * env_ad(ln, 0.015, 0.048)
        s += lp_filter(colored_noise(ln, 1.4, rng), 130.0, order=2) * env_ad(ln, 0.010, 0.036) * 0.35
        add_at(out, s, st, g)
    return out


def gen_thunder(rng):
    n = int(round(3.6 * SR))
    t = np.arange(n, dtype=np.float64) / SR
    crack = bp_filter(colored_noise(n, 0.7, rng), 180.0, 1400.0, order=2) * env_ad(n, 0.035, 0.22) * 0.65
    roll_env = env_ad(n, 0.18, 1.25, 1.15) * (0.72 + 0.28 * np.sin(2.0 * np.pi * 1.8 * t + 0.4) * np.cos(2.0 * np.pi * 0.7 * t))
    rumble = bp_filter(colored_noise(n, 1.65, rng), 24.0, 185.0, order=3) * roll_env * 1.15
    sub = swept_sine(n, 64.0, 32.0, 1.6, 2.4, 0.06) * env_ad(n, 0.16, 0.95) * 0.45
    return multi_tap_reverb(crack + rumble + sub, wet=0.42, decay=0.95, room=2.6, rng=rng)


def gen_time_skip(rng):
    n = int(round(0.58 * SR))
    air = bp_filter(colored_noise(n, 0.85, rng), 260.0, 2600.0, order=2) * env_asr(n, 0.12, 0.24) * 0.65
    shimmer = swept_sine(n, 440.0, 660.0, 0.9) * env_asr(n, 0.08, 0.26) * 0.34
    shimmer += swept_sine(n, 660.0, 880.0, 0.9) * env_asr(n, 0.14, 0.24) * 0.26
    return multi_tap_reverb(air + shimmer, wet=0.30, decay=0.35, room=1.4, rng=rng)


def gen_sprint_whoosh(rng):
    n = int(round(0.30 * SR))
    air = bp_filter(colored_noise(n, 0.65, rng), 360.0, 2800.0, order=2) * env_ad(n, 0.020, 0.095) * 0.95
    punch = swept_sine(n, 165.0, 72.0, 1.9) * env_ad(n, 0.008, 0.045) * 0.42
    return air + punch


def gen_bark(rng):
    n = int(round(0.36 * SR))
    u = np.linspace(0.0, 1.0, n)
    f = 330.0 * np.exp(-2.8 * u) + 125.0
    src = glottal_source(n, f, roughness=0.09, open_q=0.48, rng=rng)
    breath = bp_filter(colored_noise(n, 0.5, rng), 450.0, 2600.0, order=2) * 0.42
    vox = formant_chain(src + breath, [(460.0, 4.2, 1.0), (1120.0, 5.2, 0.78), (2380.0, 6.0, 0.38)])
    out = vox * env_ad(n, 0.007, 0.072, 1.2)
    return multi_tap_reverb(out, wet=0.24, decay=0.28, room=1.4, rng=rng)


def gen_growl(rng):
    n = int(round(0.88 * SR))
    t = np.arange(n, dtype=np.float64) / SR
    f = 84.0 + 11.0 * np.sin(2.0 * np.pi * 4.5 * t) - 10.0 * (t / 0.88)
    src = glottal_source(n, f, roughness=0.18, open_q=0.42, rng=rng)
    rasp = bp_filter(colored_noise(n, 0.9, rng), 180.0, 1400.0, order=2) * 0.45
    vox = formant_chain(src + rasp, [(240.0, 3.8, 0.95), (560.0, 4.5, 0.75), (1280.0, 5.0, 0.35)])
    return vox * env_asr(n, 0.12, 0.24)


def gen_cat_hiss(rng):
    n = int(round(0.68 * SR))
    hi = bp_filter(colored_noise(n, 0.1, rng), 2600.0, 9200.0, order=3) * env_ad(n, 0.025, 0.26) * 0.92
    mid = bp_filter(colored_noise(n, 0.4, rng), 1200.0, 3400.0, order=2) * env_ad(n, 0.018, 0.18) * 0.42
    throat = peak_resonator(colored_noise(n, 0.6, rng), 1950.0, 6.0) * env_ad(n, 0.020, 0.16) * 0.25
    return hi + mid + throat


def gen_cat_purr(rng):
    n = int(round(1.60 * SR))
    t = np.arange(n, dtype=np.float64) / SR
    pulse = 0.5 + 0.5 * np.sin(2.0 * np.pi * 26.0 * t)
    breath = 0.70 + 0.30 * np.sin(2.0 * np.pi * 0.75 * t)
    low = bp_filter(colored_noise(n, 1.35, rng), 42.0, 260.0, order=3) * (pulse ** 1.4) * breath
    tone = (np.sin(2.0 * np.pi * 52.0 * t) * 0.32 + np.sin(2.0 * np.pi * 78.0 * t) * 0.18) * (pulse ** 1.1) * breath
    return (low * 1.15 + tone) * env_asr(n, 0.18, 0.24)


def gen_fox_yip(rng):
    n = int(round(0.32 * SR))
    u = np.linspace(0.0, 1.0, n)
    f = 620.0 + 480.0 * np.sin(np.pi * (u ** 0.7)) - 290.0 * u
    src = glottal_source(n, f, roughness=0.10, open_q=0.50, rng=rng)
    air = bp_filter(colored_noise(n, 0.4, rng), 1100.0, 3800.0, order=2) * 0.32
    vox = formant_chain(src + air, [(840.0, 5.5, 1.0), (1860.0, 6.5, 0.75), (3200.0, 6.0, 0.35)])
    out = vox * env_ad(n, 0.008, 0.075, 1.15)
    return multi_tap_reverb(out, wet=0.22, decay=0.26, room=1.4, rng=rng)


def gen_raccoon_chitter(rng):
    n = int(round(0.56 * SR))
    out = np.zeros(n, dtype=np.float64)
    for k, (st, f0, f1) in enumerate([(0.01, 720.0, 980.0), (0.095, 920.0, 680.0), (0.185, 760.0, 1080.0), (0.28, 960.0, 740.0), (0.37, 800.0, 1020.0)]):
        ln = int(round(0.075 * SR))
        u = np.linspace(0.0, 1.0, ln)
        f = f0 + (f1 - f0) * u
        src = glottal_source(ln, f, roughness=0.11, open_q=0.52, rng=rng)
        vox = formant_chain(src, [(920.0, 5.0, 1.0), (2150.0, 6.0, 0.62)])
        add_at(out, vox * env_asr(ln, 0.009, 0.025), st, 0.95 - k * 0.07)
    return out


def gen_squirrel_chatter(rng):
    n = int(round(0.52 * SR))
    out = np.zeros(n, dtype=np.float64)
    for st, dur, f0, f1, g in [(0.01, 0.055, 1650.0, 2350.0, 0.95), (0.085, 0.052, 1800.0, 1380.0, 1.0), (0.16, 0.058, 1720.0, 2480.0, 0.92), (0.25, 0.14, 1580.0, 1180.0, 0.82)]:
        ln = int(round(dur * SR))
        u = np.linspace(0.0, 1.0, ln)
        f = f0 + (f1 - f0) * u
        src = glottal_source(ln, f, roughness=0.14, open_q=0.45, rng=rng)
        rasp = bp_filter(rng.standard_normal(ln), 2200.0, 6200.0, order=2) * 0.35
        vox = formant_chain(src + rasp, [(1950.0, 5.5, 1.0), (3650.0, 6.5, 0.65)])
        add_at(out, vox * env_ad(ln, 0.005, dur * 0.45), st, g)
    return out


def gen_skunk_stomp(rng):
    n = int(round(0.36 * SR))
    out = np.zeros(n, dtype=np.float64)
    for st, g in [(0.01, 1.0), (0.11, 0.88)]:
        ln = int(round(0.11 * SR))
        thud = swept_sine(ln, 155.0, 52.0, 2.1) * env_ad(ln, 0.002, 0.024) * 0.9
        slap = bp_filter(colored_noise(ln, 0.5, rng), 450.0, 2600.0, order=2) * env_ad(ln, 0.002, 0.018) * 0.65
        add_at(out, thud + slap, st, g)
    huff_n = int(round(0.14 * SR))
    huff = bp_filter(colored_noise(huff_n, 0.4, rng), 1200.0, 4800.0, order=2) * env_ad(huff_n, 0.010, 0.045) * 0.38
    add_at(out, huff, 0.19, 1.0)
    return out


def gen_skunk_spray(rng):
    n = int(round(0.72 * SR))
    jet = bp_filter(colored_noise(n, 0.05, rng), 3200.0, 11500.0, order=3) * env_ad(n, 0.014, 0.30) * 0.95
    mist = bp_filter(colored_noise(n, 0.35, rng), 1300.0, 4200.0, order=2) * env_ad(n, 0.012, 0.22) * 0.48
    sizzle = granular_burst(0.72, 60, (3600.0, 9800.0), (3.0, 7.0), (0.005, 0.016), 0.52, rng) * 0.42
    return jet + mist + sizzle


def gen_swipe_hit(rng):
    n = int(round(0.26 * SR))
    whip = bp_filter(colored_noise(n, 0.55, rng), 700.0, 3800.0, order=2) * env_ad(n, 0.012, 0.058) * 0.65
    thud = swept_sine(n, 210.0, 62.0, 2.3) * env_ad(n, 0.006, 0.048) * 0.68
    snap = bp_filter(rng.standard_normal(n), 1100.0, 3600.0, order=2) * env_ad(n, 0.004, 0.018) * 0.24
    return whip + thud + snap


def gen_hurt(rng):
    n = int(round(0.34 * SR))
    thud = swept_sine(n, 145.0, 38.0, 2.5) * env_ad(n, 0.006, 0.072) * 0.72
    u = np.linspace(0.0, 1.0, n)
    src = glottal_source(n, 220.0 - 110.0 * u, roughness=0.12, open_q=0.45, rng=rng)
    vox = formant_chain(src, [(420.0, 4.0, 0.75), (980.0, 4.5, 0.50)]) * env_ad(n, 0.010, 0.080) * 0.58
    slap = bp_filter(colored_noise(n, 0.75, rng), 360.0, 1600.0, order=2) * env_ad(n, 0.008, 0.052) * 0.26
    return thud + vox + slap


def gen_human_hey(rng):
    n = int(round(0.46 * SR))
    u = np.linspace(0.0, 1.0, n)
    f = 195.0 + 55.0 * np.sin(np.pi * (u ** 0.75)) - 42.0 * u
    src = glottal_source(n, f, roughness=0.05, open_q=0.58, rng=rng)
    asp = bp_filter(colored_noise(n, 0.4, rng), 900.0, 3600.0, order=2) * env_ad(n, 0.008, 0.045) * 0.55
    vox_e = formant_chain(src, [(520.0, 5.5, 1.0), (1950.0, 7.0, 0.78), (2650.0, 7.5, 0.40)])
    vox_i = formant_chain(src, [(340.0, 6.0, 0.85), (2280.0, 8.0, 0.82), (3050.0, 8.0, 0.42)])
    blend = np.clip((u - 0.35) / 0.45, 0.0, 1.0)
    vox = (vox_e * (1.0 - blend) + vox_i * blend) * env_asr(n, 0.032, 0.14)
    out = asp + vox
    return multi_tap_reverb(out, wet=0.28, decay=0.34, room=1.5, rng=rng)


def gen_grunt(rng):
    n = int(round(0.24 * SR))
    u = np.linspace(0.0, 1.0, n)
    src = glottal_source(n, 148.0 - 52.0 * (u ** 1.4), roughness=0.09, open_q=0.52, rng=rng)
    snort = bp_filter(colored_noise(n, 0.9, rng), 260.0, 1100.0, order=2) * 0.28
    vox = formant_chain(src + snort, [(280.0, 4.0, 0.85), (680.0, 4.5, 0.50), (1250.0, 5.0, 0.18)])
    return vox * env_ad(n, 0.028, 0.085) * 0.65


def gen_meow(rng):
    n = int(round(0.56 * SR))
    u = np.linspace(0.0, 1.0, n)
    t = np.arange(n, dtype=np.float64) / SR
    f = 480.0 + 270.0 * np.sin(np.pi * (u ** 0.78)) - 130.0 * (u ** 1.5)
    f = f * (1.0 + 0.024 * np.sin(2.0 * np.pi * 6.8 * t))
    src = glottal_source(n, f, roughness=0.04, open_q=0.58, rng=rng)
    open_v = formant_chain(src, [(740.0, 5.5, 1.0), (1780.0, 6.5, 0.75), (2950.0, 7.0, 0.35)])
    close_v = formant_chain(src, [(420.0, 6.0, 0.95), (960.0, 6.5, 0.65), (2450.0, 7.0, 0.28)])
    blend = np.clip((u - 0.48) / 0.42, 0.0, 1.0)
    vox = (open_v * (1.0 - blend) + close_v * blend) * env_asr(n, 0.045, 0.16)
    return multi_tap_reverb(vox, wet=0.16, decay=0.20, room=0.9, rng=rng)


def wood_note(freq, dur, rng, bright=0.35):
    n = int(round(dur * SR))
    t = np.arange(n, dtype=np.float64) / SR
    s = np.sin(2.0 * np.pi * freq * t) * np.exp(-t / (dur * 0.32))
    s += bright * np.sin(2.0 * np.pi * freq * 2.0 * t) * np.exp(-t / (dur * 0.16))
    s += (bright * 0.4) * np.sin(2.0 * np.pi * freq * 3.0 * t) * np.exp(-t / (dur * 0.09))
    tap = bp_filter(rng.standard_normal(n), freq * 1.4, min(freq * 4.5, 9000.0), order=2) * env_ad(n, 0.0008, 0.005) * 0.16
    return (s + tap) * env_asr(n, 0.002, min(0.025, dur * 0.3))


def gen_ui_click(rng):
    n = int(round(0.065 * SR))
    exc = rng.standard_normal(n) * env_ad(n, 0.0006, 0.003)
    wood = modal_bank(exc, [(920.0, 8.0, 0.75), (1860.0, 10.0, 0.45)])
    body = wood_note(780.0, 0.055, rng, bright=0.22)
    out = np.zeros(n, dtype=np.float64)
    out += wood * 0.72
    add_at(out, body, 0.0, 0.65)
    return out


def gen_ui_hover(rng):
    n = int(round(0.042 * SR))
    exc = rng.standard_normal(n) * env_ad(n, 0.0006, 0.0025)
    tick = modal_bank(exc, [(1350.0, 7.0, 0.55), (2650.0, 8.0, 0.32)])
    return tick * env_asr(n, 0.001, 0.012)


def gen_ui_open(rng):
    n = int(round(0.18 * SR))
    out = np.zeros(n, dtype=np.float64)
    add_at(out, wood_note(587.33, 0.12, rng, bright=0.28), 0.002, 0.85)
    add_at(out, wood_note(880.0, 0.14, rng, bright=0.25), 0.032, 0.92)
    air = bp_filter(colored_noise(n, 0.7, rng), 1100.0, 3400.0, order=2) * env_ad(n, 0.008, 0.032) * 0.14
    return out + air


def gen_ui_close(rng):
    n = int(round(0.17 * SR))
    out = np.zeros(n, dtype=np.float64)
    add_at(out, wood_note(783.99, 0.11, rng, bright=0.24), 0.002, 0.82)
    add_at(out, wood_note(523.25, 0.13, rng, bright=0.20), 0.030, 0.90)
    return out


def gen_ui_alert(rng):
    n = int(round(0.42 * SR))
    out = np.zeros(n, dtype=np.float64)
    add_at(out, wood_note(783.99, 0.24, rng, bright=0.40), 0.004, 0.90)
    add_at(out, wood_note(1046.50, 0.32, rng, bright=0.38), 0.085, 1.0)
    return multi_tap_reverb(out, wet=0.20, decay=0.24, room=0.8, rng=rng)


def gen_ui_quest(rng):
    n = int(round(0.72 * SR))
    out = np.zeros(n, dtype=np.float64)
    for st, freq, g in [(0.005, 523.25, 0.80), (0.075, 659.25, 0.86), (0.150, 783.99, 0.92), (0.230, 1046.50, 1.0)]:
        add_at(out, wood_note(freq, 0.44, rng, bright=0.36), st, g)
    return multi_tap_reverb(out, wet=0.26, decay=0.34, room=1.1, rng=rng)


def gen_ui_deny(rng):
    n = int(round(0.18 * SR))
    out = np.zeros(n, dtype=np.float64)
    add_at(out, wood_note(260.0, 0.085, rng, bright=0.18), 0.002, 0.90)
    add_at(out, wood_note(215.0, 0.105, rng, bright=0.15), 0.062, 0.95)
    return out


def gen_save_ok(rng):
    n = int(round(0.34 * SR))
    out = np.zeros(n, dtype=np.float64)
    add_at(out, wood_note(659.25, 0.20, rng, bright=0.30), 0.004, 0.85)
    add_at(out, wood_note(987.77, 0.26, rng, bright=0.28), 0.068, 0.96)
    return multi_tap_reverb(out, wet=0.18, decay=0.22, room=0.8, rng=rng)


def gen_rank_up(rng):
    n = int(round(0.88 * SR))
    out = np.zeros(n, dtype=np.float64)
    for st, freq, g in [(0.005, 392.0, 0.82), (0.08, 493.88, 0.86), (0.16, 587.33, 0.92), (0.25, 783.99, 1.0)]:
        add_at(out, wood_note(freq, 0.56, rng, bright=0.42), st, g)
    return multi_tap_reverb(out, wet=0.30, decay=0.38, room=1.2, rng=rng)


def master_audio(sig, target_dbfs=-4.0, is_loop=False):
    arr = np.asarray(sig, dtype=np.float64)
    if arr.ndim == 1:
        arr = arr[np.newaxis, :]
    out = np.zeros_like(arr)
    for c in range(arr.shape[0]):
        x = arr[c] - np.mean(arr[c])
        if is_loop:
            n = len(x)
            x = hp_filter(np.concatenate([x, x]), 20.0, order=2)[n:]
        else:
            x = hp_filter(x, 20.0, order=2)
            x = x * env_asr(len(x), min(0.003, len(x) / SR * 0.1), min(0.018, len(x) / SR * 0.2))
        x = x - np.mean(x)
        out[c] = x
    peak = float(np.max(np.abs(out)))
    if peak < 1e-9:
        raise ValueError("silent audio buffer")
    target_lin = 10.0 ** (target_dbfs / 20.0)
    out = out * (target_lin / peak)
    out = np.clip(out, -0.99, 0.99)
    return out


def write_wav(path, audio_2d):
    channels, frames = audio_2d.shape
    pcm = np.round(audio_2d.T * 32767.0).astype(np.int16)
    with wave.open(str(path), "wb") as wf:
        wf.setnchannels(channels)
        wf.setsampwidth(2)
        wf.setframerate(SR)
        wf.writeframes(pcm.tobytes())
    return channels, frames, float(np.max(np.abs(audio_2d))), float(np.max(np.abs(np.mean(audio_2d, axis=1))))


def build_specs():
    return [
        ("amb_wind", gen_amb_wind, -5.0, True),
        ("amb_rain", gen_amb_rain, -5.0, True),
        ("amb_rain_indoor", gen_amb_rain_indoor, -5.5, True),
        ("amb_city", gen_amb_city, -5.5, True),
        ("amb_water", gen_amb_water, -5.0, True),
        ("amb_birds_day", gen_amb_birds_day, -4.5, True),
        ("amb_crickets_night", gen_amb_crickets_night, -5.0, True),
        ("amb_drain", gen_amb_drain, -5.0, True),
        ("amb_indoor", gen_amb_indoor, -6.0, True),
        ("step_asphalt", gen_step_asphalt, -4.0, False),
        ("step_grass", gen_step_grass, -4.5, False),
        ("step_gravel", gen_step_gravel, -4.0, False),
        ("step_wood", gen_step_wood, -4.0, False),
        ("step_metal", gen_step_metal, -4.0, False),
        ("step_water", gen_step_water, -4.0, False),
        ("step_snow", gen_step_snow, -4.5, False),
        ("step_indoor", gen_step_indoor, -4.5, False),
        ("jump", gen_jump, -4.0, False),
        ("land", gen_land, -3.5, False),
        ("climb", gen_climb, -4.0, False),
        ("swim", gen_swim, -4.5, False),
        ("wing_flap", gen_wing_flap, -4.0, False),
        ("rustle", gen_rustle, -4.5, False),
        ("splash", gen_splash, -3.5, False),
        ("door_creak", gen_door_creak, -4.5, False),
        ("cat_flap", gen_cat_flap, -4.0, False),
        ("bin_open", gen_bin_open, -4.0, False),
        ("bin_crash", gen_bin_crash, -3.0, False),
        ("eat_crunch", gen_eat_crunch, -4.0, False),
        ("chew", gen_chew, -3.5, False),
        ("drink_lap", gen_drink_lap, -4.5, False),
        ("dig_earth", gen_dig_earth, -4.0, False),
        ("sniff", gen_sniff, -4.5, False),
        ("car_pass", lambda r: gen_car_pass(r, False), -4.0, False),
        ("car_horn", gen_car_horn, -3.5, False),
        ("shutter", gen_shutter, -4.0, False),
        ("lid_clank", gen_lid_clank, -3.5, False),
        ("rummage", gen_rummage, -4.5, False),
        ("stash", gen_stash, -4.5, False),
        ("kingdom", gen_kingdom, -4.0, False),
        ("rest", gen_rest, -5.0, False),
        ("drop_item", gen_drop_item, -4.0, False),
        ("heartbeat", gen_heartbeat, -4.0, False),
        ("whoosh_wet", lambda r: gen_car_pass(r, True), -4.0, False),
        ("thunder", gen_thunder, -3.0, False),
        ("time_skip", gen_time_skip, -4.5, False),
        ("sprint_whoosh", gen_sprint_whoosh, -4.0, False),
        ("bark", gen_bark, -3.5, False),
        ("growl", gen_growl, -4.0, False),
        ("cat_hiss", gen_cat_hiss, -4.0, False),
        ("cat_purr", gen_cat_purr, -5.0, False),
        ("fox_yip", gen_fox_yip, -3.5, False),
        ("raccoon_chitter", gen_raccoon_chitter, -4.0, False),
        ("squirrel_chatter", gen_squirrel_chatter, -4.0, False),
        ("crow_caw", crow_phrase, -3.5, False),
        ("pigeon_coo", pigeon_phrase, -4.5, False),
        ("skunk_stomp", gen_skunk_stomp, -3.5, False),
        ("skunk_spray", gen_skunk_spray, -3.5, False),
        ("swipe_hit", gen_swipe_hit, -3.5, False),
        ("hurt", gen_hurt, -3.5, False),
        ("human_hey", gen_human_hey, -3.5, False),
        ("bird_a", lambda r: bird_phrase("a", r), -4.5, False),
        ("bird_b", lambda r: bird_phrase("b", r), -4.5, False),
        ("bird_c", lambda r: bird_phrase("c", r), -4.5, False),
        ("cricket", cricket_phrase, -5.0, False),
        ("owl", owl_phrase, -4.5, False),
        ("grunt", gen_grunt, -4.0, False),
        ("meow", gen_meow, -4.0, False),
        ("ui_click", gen_ui_click, -5.0, False),
        ("ui_hover", gen_ui_hover, -6.0, False),
        ("ui_open", gen_ui_open, -5.0, False),
        ("ui_close", gen_ui_close, -5.0, False),
        ("ui_alert", gen_ui_alert, -4.5, False),
        ("ui_quest", gen_ui_quest, -4.5, False),
        ("ui_deny", gen_ui_deny, -5.0, False),
        ("save_ok", gen_save_ok, -5.0, False),
        ("rank_up", gen_rank_up, -4.5, False),
    ]


def main():
    OUT_DIR.mkdir(parents=True, exist_ok=True)
    specs = build_specs()
    total_bytes = 0
    for name, fn, dbfs, is_loop in specs:
        rng = rng_for(name)
        raw = fn(rng)
        mastered = master_audio(raw, target_dbfs=dbfs, is_loop=is_loop)
        out_path = OUT_DIR / f"{name}.wav"
        ch, frames, peak, dc = write_wav(out_path, mastered)
        fsize = out_path.stat().st_size
        total_bytes += fsize
        peak_db = 20.0 * math.log10(max(peak, 1e-9))
        if peak_db < -6.2 or peak_db > -2.8 or dc > 0.005:
            raise RuntimeError(f"QA fail on {name}: peak_db={peak_db:.2f}, dc={dc:.5f}")
        if is_loop:
            seam = float(np.max(np.abs(mastered[:, 0] - mastered[:, -1])))
            if seam > 0.12:
                raise RuntimeError(f"Loop seam too large on {name}: {seam:.4f}")
    print(f"OK generated {len(specs)} wav files ({total_bytes / (1024 * 1024):.2f} MB)")


if __name__ == "__main__":
    main()
