#!/usr/bin/env python3
"""Synthesises every sound effect of the game (no samples, nothing to license).

    python3 tools/synth_sounds.py [name …]       # all sounds, or only the named ones

Writes `crates/game/assets/audio/<name>.ogg` (mono, 44.1 kHz, Vorbis) through ffmpeg. Needs numpy
and ffmpeg. Every sound is a short recipe of oscillators, filtered noise, envelopes and a little
reverb; the names are the files `crates/game/src/audio.rs` plays. Peak level is normalised per
sound; the game sets the loudness (`Sfx::gain`).
"""
import subprocess
import sys
import tempfile
import wave
from pathlib import Path

import numpy as np

SR = 44100
OUT = Path(__file__).resolve().parent.parent / "crates/game/assets/audio"
rng = np.random.default_rng(20261217)


# --- Building blocks ---------------------------------------------------------------------------

def t_(seconds):
    return np.arange(int(seconds * SR)) / SR


def env(n, attack=0.005, release=0.05, curve=2.0):
    """Attack / release envelope over n samples."""
    e = np.ones(n)
    a = max(1, min(n, int(attack * SR)))
    e[:a] = np.linspace(0, 1, a)
    r = max(1, min(n, int(release * SR)))
    e[n - r:] *= np.linspace(1, 0, r) ** curve
    return e


def decay(n, tau):
    return np.exp(-np.arange(n) / (tau * SR))


def sine(freq, seconds, phase=0.0):
    t = t_(seconds)
    f = np.broadcast_to(freq, t.shape)
    return np.sin(2 * np.pi * np.cumsum(f) / SR + phase)


def sweep(f0, f1, seconds):
    """Exponential frequency sweep."""
    t = np.linspace(0, 1, int(seconds * SR))
    return sine(f0 * (f1 / f0) ** t, seconds)


def saw(freq, seconds):
    t = t_(seconds)
    f = np.broadcast_to(freq, t.shape)
    return 2 * ((np.cumsum(f) / SR) % 1.0) - 1


def square(freq, seconds, duty=0.5):
    t = t_(seconds)
    f = np.broadcast_to(freq, t.shape)
    return np.where((np.cumsum(f) / SR) % 1.0 < duty, 1.0, -1.0)


def noise(seconds):
    return rng.standard_normal(int(seconds * SR))


def lowpass(x, cutoff):
    """One-pole low-pass; `cutoff` may be a scalar or a per-sample array (sweeps)."""
    c = np.broadcast_to(np.asarray(cutoff, dtype=float), x.shape)
    a = 1 - np.exp(-2 * np.pi * c / SR)
    y = np.empty_like(x)
    s = 0.0
    for i in range(len(x)):
        s += a[i] * (x[i] - s)
        y[i] = s
    return y


def lowpass2(x, cutoff):
    return lowpass(lowpass(x, cutoff), cutoff)


def highpass(x, cutoff):
    return x - lowpass(x, cutoff)


def bandpass(x, lo, hi):
    return lowpass(highpass(x, lo), hi)


def mix(*parts):
    n = max(len(p) for p in parts)
    out = np.zeros(n)
    for p in parts:
        out[:len(p)] += p
    return out


def delay(x, seconds):
    return np.concatenate([np.zeros(int(seconds * SR)), x])


def reverb(x, seconds=0.8, wet=0.3, darkness=3500):
    """Convolution with decaying filtered noise (a small hall)."""
    n = int(seconds * SR)
    ir = lowpass(noise(seconds), darkness) * decay(n, seconds / 4.5)
    ir[0] = 0
    ir /= np.abs(ir).max()
    pad = np.concatenate([x, np.zeros(n)])
    size = len(pad) + n
    wet_sig = np.fft.irfft(np.fft.rfft(pad, size) * np.fft.rfft(ir, size))[:len(pad)]
    wet_sig *= np.abs(x).max() / max(np.abs(wet_sig).max(), 1e-9)
    return mix(pad * (1 - wet * 0.5), wet_sig * wet)


def soft_clip(x, drive=2.0):
    return np.tanh(x * drive) / np.tanh(drive)


def bell(freq, seconds=1.0, bright=1.0):
    """Struck metal: inharmonic partials with their own decay."""
    n = int(seconds * SR)
    out = np.zeros(n)
    for ratio, amp, tau in [(1.0, 1.0, 0.45), (2.76, 0.5 * bright, 0.28), (5.4, 0.28 * bright, 0.16), (8.93, 0.12 * bright, 0.08)]:
        out += amp * sine(freq * ratio, seconds) * decay(n, tau * seconds)
    return out * env(n, 0.002, 0.02)


def fade_tail(x, ms=8):
    k = min(len(x), int(ms / 1000 * SR))
    x = x.copy()
    x[-k:] *= np.linspace(1, 0, k)
    return x


# --- Interface ---------------------------------------------------------------------------------------

def ui_click():
    n = int(0.07 * SR)
    tick = highpass(noise(0.07), 1500) * decay(n, 0.006) * 0.7
    body = sine(2400, 0.07) * decay(n, 0.012)
    return mix(tick, body * 0.6)


def select():
    # A soft rising two-partial blip.
    n = int(0.11 * SR)
    a = sweep(700, 1100, 0.11) * env(n, 0.004, 0.06)
    b = sweep(1400, 2200, 0.11) * env(n, 0.004, 0.06) * 0.35
    return mix(a, b)


def order():
    a = sine(520, 0.05) * env(int(0.05 * SR), 0.003, 0.03)
    b = sine(780, 0.07) * env(int(0.07 * SR), 0.003, 0.05)
    return mix(a, delay(b, 0.055)) * 0.9


def order_attack():
    n = int(0.22 * SR)
    a = soft_clip(saw(np.linspace(260, 340, n), 0.22), 2.5) * env(n, 0.004, 0.12)
    a = lowpass(a, 2600)
    hit = highpass(noise(0.08), 900) * decay(int(0.08 * SR), 0.015) * 0.5
    return mix(a * 0.8, hit)


def place():
    n = int(0.4 * SR)
    thud = sweep(150, 55, 0.4) * decay(n, 0.09)
    knock = lowpass(noise(0.4), 700) * decay(n, 0.035) * 0.8
    ring = bell(430, 0.4, 0.5) * 0.25
    return soft_clip(mix(thud * 1.2, knock, ring), 1.5)


def error():
    n = int(0.22 * SR)
    f = np.linspace(190, 120, n)
    buzz = soft_clip(square(f, 0.22, 0.4) + 0.6 * square(f * 1.01, 0.22, 0.5), 1.2)
    return lowpass(buzz, 1400) * env(n, 0.004, 0.09) * 0.7


def chime(notes, spacing=0.11, seconds=1.2, bright=1.0, tail=0.9):
    return reverb(mix(*[delay(bell(f, seconds, bright), i * spacing) for i, f in enumerate(notes)]), tail, 0.28)


def building_done():
    # Rising major arpeggio: construction finished.
    return chime([392.0, 493.9, 587.3, 784.0], 0.12, 1.4)


def unit_ready():
    return chime([880.0, 1318.5], 0.13, 0.9, 0.8, 0.5)


def research_done():
    # A slow, shimmering open chord.
    return chime([261.6, 392.0, 523.3, 659.3, 784.0], 0.09, 1.8, 0.8, 1.2)


def alert():
    # Under attack: a two-tone klaxon, three pulses.
    pulses = []
    for i in range(3):
        n = int(0.26 * SR)
        f = np.where(np.arange(n) < n // 2, 880.0, 620.0)
        tone = soft_clip(square(f, 0.26) * 0.6 + saw(f, 0.26) * 0.4, 1.5)
        pulses.append(delay(lowpass(tone, 3200) * env(n, 0.006, 0.04), i * 0.3))
    return mix(*pulses)


def victory():
    parts = []
    for f, at in [(392.0, 0.0), (523.3, 0.16), (659.3, 0.32), (784.0, 0.48), (1046.5, 0.8)]:
        n = int(1.3 * SR)
        tone = (saw(f, 1.3) + 0.5 * saw(f * 1.005, 1.3)) * 0.4
        tone = lowpass(tone, np.linspace(5000, 1500, n)) * env(n, 0.01, 0.5) * decay(n, 0.9)
        parts.append(delay(tone, at))
    parts.append(delay(bell(1046.5, 2.0), 0.8) * 0.5)
    return reverb(mix(*parts), 1.4, 0.3)


def defeat():
    parts = []
    for f, at in [(392.0, 0.0), (349.2, 0.35), (311.1, 0.7), (261.6, 1.1)]:
        n = int(1.6 * SR)
        tone = lowpass(saw(f, 1.6) + 0.5 * saw(f * 0.5, 1.6), 1100) * env(n, 0.02, 0.8) * decay(n, 1.0) * 0.5
        parts.append(delay(tone, at))
    return reverb(mix(*parts), 1.8, 0.35, 2200)


def comm_open():
    # Radio squelch + a short beep: the assistant starts to speak.
    sq = bandpass(noise(0.09), 700, 3200) * decay(int(0.09 * SR), 0.03) * 0.8
    beep = sine(1480, 0.07) * env(int(0.07 * SR), 0.004, 0.03) * 0.5
    return mix(sq, delay(beep, 0.04))


def comm_close():
    sq = bandpass(noise(0.1), 800, 3000) * decay(int(0.1 * SR), 0.035) * 0.7
    beep = sine(990, 0.06) * env(int(0.06 * SR), 0.003, 0.03) * 0.4
    return mix(beep, delay(sq, 0.03))


# --- Weapons and explosions -----------------------------------------------------------------------------------

def fire_kinetic():
    n = int(0.16 * SR)
    crack = highpass(noise(0.16), 1200) * decay(n, 0.012)
    thump = sweep(180, 70, 0.16) * decay(n, 0.04)
    return soft_clip(mix(crack * 0.9, thump * 1.1), 1.4)


def fire_laser():
    n = int(0.26 * SR)
    f = np.linspace(2600, 380, n)
    zap = sine(f, 0.26) * env(n, 0.002, 0.12)
    sub = sine(f * 0.5 + 40 * np.sin(np.arange(n) / SR * 90), 0.26) * 0.4
    return mix(zap, sub) * decay(n, 0.2)


def fire_explosive():
    # A rocket leaving the tube: a whoosh and a thump.
    n = int(0.4 * SR)
    air = lowpass(noise(0.4), np.linspace(500, 4500, n)) * env(n, 0.04, 0.25) * 0.8
    thump = sweep(120, 45, 0.4) * decay(n, 0.06)
    return soft_clip(mix(air, thump * 1.2), 1.3)


def fire_plasma():
    n = int(0.42 * SR)
    wob = 1 + 0.25 * np.sin(2 * np.pi * 38 * t_(0.42))
    core = soft_clip(saw(np.linspace(150, 70, n) * wob, 0.42), 3.0)
    fizz = bandpass(noise(0.42), 1500, 6000) * decay(n, 0.1) * 0.5
    return lowpass(mix(core * 0.8, fizz), 3500) * env(n, 0.01, 0.2) * decay(n, 0.3)


def fire_ion():
    n = int(0.3 * SR)
    jitter = np.cumsum(rng.standard_normal(n)) / 40
    f = 1400 + 700 * np.sin(2 * np.pi * 55 * t_(0.3)) + 300 * np.clip(jitter, -2, 2)
    zap = soft_clip(sine(f, 0.3) + 0.5 * sine(f * 2.01, 0.3), 2.0)
    crackle = highpass(noise(0.3), 3000) * (rng.random(n) < 0.04) * 1.5
    return mix(zap * 0.7, crackle) * env(n, 0.003, 0.15) * decay(n, 0.25)


def explosion_small():
    n = int(0.7 * SR)
    boom = lowpass2(noise(0.7), np.linspace(2600, 160, n)) * decay(n, 0.16)
    thump = sweep(140, 40, 0.7) * decay(n, 0.12)
    crack = highpass(noise(0.7), 2000) * decay(n, 0.02) * 0.6
    return soft_clip(mix(boom * 1.4, thump * 1.2, crack), 1.6) * env(n, 0.002, 0.2)


def explosion_large():
    n = int(1.8 * SR)
    boom = lowpass2(noise(1.8), np.linspace(2200, 70, n)) * decay(n, 0.5)
    thump = sweep(90, 30, 1.8) * decay(n, 0.35)
    flutter = 0.5 + 0.5 * np.sin(2 * np.pi * 7 * t_(1.8)) ** 2
    debris = lowpass(highpass(noise(1.8), 400), 3000) * decay(n, 0.7) * flutter * 0.35
    crack = highpass(noise(1.8), 1800) * decay(n, 0.03) * 0.7
    return soft_clip(mix(boom * 1.5, thump * 1.5, debris, crack), 1.5) * env(n, 0.002, 0.4)


SOUNDS = {
    "ui_click": ui_click, "select": select, "order": order, "order_attack": order_attack, "place": place,
    "error": error, "building_done": building_done, "unit_ready": unit_ready, "research_done": research_done,
    "alert": alert, "victory": victory, "defeat": defeat, "comm_open": comm_open, "comm_close": comm_close,
    "fire_kinetic": fire_kinetic, "fire_laser": fire_laser, "fire_explosive": fire_explosive,
    "fire_plasma": fire_plasma, "fire_ion": fire_ion, "explosion_small": explosion_small,
    "explosion_large": explosion_large,
}


def write_ogg(name, samples):
    samples = fade_tail(samples)
    samples = samples / max(np.abs(samples).max(), 1e-9) * 0.8  # -2 dBFS
    pcm = (samples * 32767).astype("<i2")
    with tempfile.TemporaryDirectory() as tmp:
        wav = Path(tmp) / f"{name}.wav"
        with wave.open(str(wav), "wb") as w:
            w.setnchannels(1)
            w.setsampwidth(2)
            w.setframerate(SR)
            w.writeframes(pcm.tobytes())
        out = OUT / f"{name}.ogg"
        subprocess.run(["ffmpeg", "-v", "error", "-y", "-i", str(wav), "-c:a", "libvorbis", "-q:a", "4", str(out)], check=True)
    print(f"{name}.ogg: {len(samples) / SR:.2f} s, {out.stat().st_size // 1024} KiB")


def main():
    names = sys.argv[1:] or list(SOUNDS)
    OUT.mkdir(parents=True, exist_ok=True)
    for name in names:
        write_ogg(name, SOUNDS[name]())


if __name__ == "__main__":
    main()
