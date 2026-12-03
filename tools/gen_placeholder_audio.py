#!/usr/bin/env python3
"""Generates the placeholder sound effects in assets/audio.

Every file is synthesised from noise and sine waves, so nothing here is borrowed
from anywhere. Replace any of the .wav files with real recordings of the same name
and the game will use them as they are.

Usage: python3 tools/gen_placeholder_audio.py
"""
import math
import os
import random
import struct
import wave

RATE = 22050
OUT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "assets", "audio")
random.seed(1977)


def write(name, samples):
    peak = max(1e-9, max(abs(s) for s in samples))
    gain = min(1.0, 0.89 / peak)
    path = os.path.join(OUT, name + ".wav")
    with wave.open(path, "wb") as f:
        f.setnchannels(1)
        f.setsampwidth(2)
        f.setframerate(RATE)
        f.writeframes(b"".join(struct.pack("<h", int(max(-1.0, min(1.0, s * gain)) * 32767)) for s in samples))
    print(f"{name}.wav  {len(samples) / RATE:.2f}s")


def lowpass(samples, alpha):
    out, y = [], 0.0
    for s in samples:
        y += alpha * (s - y)
        out.append(y)
    return out


def noise(n):
    return [random.uniform(-1.0, 1.0) for _ in range(n)]


def env(i, n, attack, power=2.0):
    t = i / n
    a = min(1.0, t / attack) if attack > 0 else 1.0
    return a * (1.0 - t) ** power


def boom(seconds, rumble, crack, tone):
    n = int(RATE * seconds)
    low = lowpass(noise(n), rumble)
    high = lowpass(noise(n), 0.5)
    out = []
    for i in range(n):
        t = i / RATE
        body = low[i] * 3.0 * env(i, n, 0.004, 2.2)
        snap = high[i] * crack * env(i, n, 0.001, 9.0)
        thump = math.sin(2 * math.pi * tone * t * (1.0 - 0.5 * i / n)) * env(i, n, 0.002, 3.0)
        out.append(body + snap + thump * 0.9)
    return out


def sweep(seconds, f0, f1, power=2.0, shape=math.sin):
    n = int(RATE * seconds)
    out, phase = [], 0.0
    for i in range(n):
        f = f0 + (f1 - f0) * (i / n)
        phase += 2 * math.pi * f / RATE
        out.append(shape(phase) * env(i, n, 0.01, power))
    return out


def tone(seconds, freq, power=2.0):
    return sweep(seconds, freq, freq, power)


def mix(*tracks):
    n = max(len(t) for t in tracks)
    return [sum(t[i] for t in tracks if i < len(t)) for i in range(n)]


def seq(*tracks):
    out = []
    for t in tracks:
        out.extend(t)
    return out


def engine(seconds):
    # Seamless loop: every partial completes a whole number of cycles.
    n = int(RATE * seconds)
    out = []
    for i in range(n):
        t = i / n
        chug = 0.6 + 0.4 * math.sin(2 * math.pi * 12 * t) ** 2
        s = sum(math.sin(2 * math.pi * k * 34 * seconds * t) / k for k in (1, 2, 3, 5))
        out.append(s * chug)
    return lowpass(out, 0.35)


os.makedirs(OUT, exist_ok=True)
write("shot", boom(0.55, 0.08, 1.6, 95))
write("tracer", mix(sweep(0.35, 1500, 500, 2.5), [s * 0.3 for s in boom(0.25, 0.3, 0.8, 200)]))
write("explosion", boom(1.3, 0.035, 1.2, 55))
write("explosion_big", boom(2.2, 0.02, 1.0, 38))
write("bounce", mix(tone(0.12, 190, 4.0), [s * 0.5 for s in lowpass(noise(int(RATE * 0.06)), 0.4)]))
write("impact", mix(tone(0.2, 320, 5.0), tone(0.25, 517, 5.0), [s * 0.6 for s in lowpass(noise(int(RATE * 0.12)), 0.6)]))
write("break", mix(sweep(0.5, 700, 90, 3.0), [s * 0.9 for s in boom(0.5, 0.25, 1.5, 140)]))
write("engine", engine(1.0))
write("click", tone(0.05, 880, 3.0))
write("turn", seq(tone(0.12, 523, 2.0), tone(0.2, 784, 2.0)))
write("victory", seq(tone(0.16, 523), tone(0.16, 659), tone(0.16, 784), tone(0.5, 1047, 1.5)))
write("defeat", seq(tone(0.25, 392), tone(0.25, 330), tone(0.6, 262, 1.5)))
