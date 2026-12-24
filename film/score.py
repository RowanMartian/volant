"""The film's music and sounds, made from nothing but sums: python3 score.py OUT.wav

120 beats a minute, so a bar is two seconds and every cut in film.js lands on
one. Needs numpy."""
import sys, wave
import numpy as np

SR, LEN = 48000, 88
N = SR * LEN
rng = np.random.default_rng(7)
dry, wet, duck = (np.zeros((N, 2)) for _ in range(3))      # wet goes to the reverb; duck dips under the kick
duckwet = np.zeros((N, 2))


def hz(n): return 440 * 2 ** ((n - 69) / 12)
def t_(d): return np.arange(int(d * SR)) / SR
def put(bus, at, x, gain=1.0, pan=0.0):
    i = int(at * SR)
    if i >= N or i < 0: return
    x = x[: N - i]
    if x.ndim == 1: x = np.stack([x * np.cos((pan + 1) * np.pi / 4), x * np.sin((pan + 1) * np.pi / 4)], 1) * 1.414
    bus[i:i + len(x)] += x * gain
def edge(x, a=0.005, r=0.02):
    n, m = max(1, int(a * SR)), max(1, int(r * SR)); x = x.copy()
    x[:n] = (x[:n].T * np.linspace(0, 1, n)).T; x[-m:] = (x[-m:].T * np.linspace(1, 0, m)).T
    return x
def shape(x, curve):
    """Filters x by curve(frequencies) all at once."""
    X = np.fft.rfft(x, axis=0); f = np.fft.rfftfreq(len(x), 1 / SR); g = curve(f)
    return np.fft.irfft((X.T * g).T, n=len(x), axis=0)
def low(x, fc, k=2): return shape(x, lambda f: 1 / np.sqrt(1 + (f / fc) ** (2 * k)))
def high(x, fc, k=2): return shape(x, lambda f: (f / fc) ** k / np.sqrt(1 + (f / fc) ** (2 * k)))
def sweep(x, f0, f1, wide=0.9, power=1.0, hop=1024):
    """A band that moves from f0 to f1 through the noise."""
    w = hop * 2; win = np.hanning(w + 1)[:-1]; out = np.zeros(len(x) + w); f = np.fft.rfftfreq(w, 1 / SR) + 1
    for i in range(0, len(x) - w, hop):
        p = (i / len(x)) ** power; fc = f0 * (f1 / f0) ** p
        out[i:i + w] += np.fft.irfft(np.fft.rfft(x[i:i + w]) * np.exp(-(np.log2(f / fc) / wide) ** 2)) * win
    return out[: len(x)]
def saw(f, d, bright, voices=7, spread=0.11):
    """Detuned saws, built from partials so they never alias."""
    t = t_(d); L = np.zeros(len(t)); R = np.zeros(len(t))
    for v in range(voices):
        c = f * 2 ** ((v - voices // 2) * spread / 12 / (voices // 2 or 1)); ph = rng.random() * 2 * np.pi; s = np.zeros(len(t))
        for h in range(1, int(min(bright * 3, 9000) / c) + 1):
            s += np.sin(2 * np.pi * c * h * t + ph * h) / h / np.sqrt(1 + (c * h / bright) ** 4)
        p = (v / (voices - 1 or 1)) * 1.3 - 0.65; L += s * (1 - p) / 2; R += s * (1 + p) / 2
    return np.stack([L, R], 1) / voices

# --- drums
def kick():
    t = t_(0.42); f = 47 + 130 * np.exp(-t * 34) + 40 * np.exp(-t * 9); x = np.sin(2 * np.pi * np.cumsum(f) / SR) * np.exp(-t * 8.5)
    return edge(np.tanh(1.8 * (x + 0.25 * np.exp(-t * 420) * rng.standard_normal(len(t)))), 0.001)
def clap():
    t = t_(0.3); n = rng.standard_normal(len(t)); e = np.exp(-t * 17) + sum(0.8 * np.exp(-np.abs(t - d) * 380) for d in (0, 0.011, 0.022))
    return edge(shape(n * e, lambda f: np.exp(-(np.log2((f + 1) / 1700) / 1.1) ** 2)), 0.001) * 1.5
def hat(d=0.05): t = t_(d * 3); return edge(high(rng.standard_normal(len(t)) * np.exp(-t / d * 2.2), 8200, 4), 0.001)
def boom(size=1.0):
    t = t_(3.2 * size); f = 33 + 58 * np.exp(-t * 5); x = np.sin(2 * np.pi * np.cumsum(f) / SR) * np.exp(-t * 1.7 / size)
    n = low(rng.standard_normal(len(t)) * np.exp(-t * 7), 1300) * 0.7
    return edge(np.tanh(1.6 * (x + n)), 0.001, 0.2)
def whoosh(d, f0, f1, peak=0.6):
    t = t_(d); p = t / d; e = np.where(p < peak, (p / peak) ** 2.6, ((1 - p) / (1 - peak)) ** 1.7)
    return edge(sweep(rng.standard_normal(len(t)), f0, f1) * e, 0.01, 0.05)
def pluck(n, d=0.5, bright=2600):
    t = t_(d); f = hz(n); x = sum(np.sin(2 * np.pi * f * h * t) / h * np.exp(-t * (5 + h * 2600 / bright * 2.2)) for h in range(1, 12) if f * h < 11000)
    return edge(x, 0.002, 0.05)
def bell(n, d=2.2):
    t = t_(d); f = hz(n); return edge(sum(a * np.sin(2 * np.pi * f * r * t) * np.exp(-t * k) for a, r, k in ((1, 1, 2.2), (0.5, 2.0, 3.6), (0.22, 3.01, 6), (0.12, 5.4, 11))), 0.002, 0.2)
def tick(f=2600): t = t_(0.03); return edge(np.sin(2 * np.pi * f * t) * np.exp(-t * 190), 0.0005, 0.005)

K, CL = kick(), clap(); HATS = [hat(0.035), hat(0.045), hat(0.04)]; OPEN = hat(0.2)

# --- harmony: four chords, two bars each
CH = [(38, (57, 62, 65, 69, 76)), (34, (58, 62, 65, 69, 74)), (41, (57, 60, 65, 69, 72)), (36, (55, 60, 64, 67, 74))]
def chord(t): return CH[int(t // 4) % 4]
def pad(a, b, bright, gain, lift=0):
    t = a
    while t < b - 0.01:
        e = min(b, (t // 4 + 1) * 4); root, notes = chord(t); d = e - t + 0.5
        for i, n in enumerate(notes): x = edge(saw(hz(n + lift), d, bright), 0.12, 0.5); put(duck, t, x, gain * 0.36); put(duckwet, t, x, gain * 0.18)
        t = e
def bass(a, b, gain, pattern=(1, 0, 1, 1, 0, 1, 1, 0)):
    for i in range(int(round((b - a) * 4))):
        t = a + i / 4
        if not pattern[i % 8]: continue
        f = hz(chord(t)[0]); u = t_(0.27); x = np.sin(2 * np.pi * f * u) + sum(np.sin(2 * np.pi * f * h * u) / h * np.exp(-u * h * 4) for h in range(2, 14)) * 0.62
        put(duck, t, edge(np.tanh(1.2 * x) * np.exp(-u * 3.2), 0.004, 0.04), gain * 0.5)
SEQ = (0, 2, 4, 1, 3, 2, 4, 3, 0, 3, 2, 4, 1, 4, 2, 3)
def arp(a, b, gain, bright=lambda t: 2400, lift=12, step=0.125):
    for i in range(int(round((b - a) / step))):
        t = a + i * step; n = chord(t)[1][SEQ[i % 16]] + lift; x = pluck(n, 0.45, bright(t)); p = 0.55 * np.sin(i * 1.9); v = gain * 1.9 * (1 if i % 4 == 0 else 0.68)
        put(duck, t, x, v, p); put(wet, t, x, v * 0.3, p)
        for k, (dt, g) in enumerate(((0.375, 0.36), (0.75, 0.16))): put(duck, t + dt, x, v * g, -p if k == 0 else p)
kicks = []
def beat(a, b, claps=True, hats=True, four=True):
    for i in range(int(round((b - a) * 4))):
        t = a + i / 4
        if i % 2 == 0 and (four or i % 8 in (0, 6)): put(dry, t, K, 0.5); kicks.append(t)
        if claps and i % 4 == 2: put(dry, t, CL, 0.34); put(wet, t, CL, 0.16)
        if hats and i % 2 == 1: put(dry, t, OPEN, 0.12, 0.15)
        if hats:
            for j in (0, 0.125): put(dry, t + j, HATS[(i + (j > 0)) % 3], 0.13 if j else 0.08, 0.3 * (-1) ** i)
def hit(t, g=0.62): put(dry, t, boom(), g); put(wet, t, boom(0.5), g * 0.35); kicks.append(t)
def fly(t, d, f0, f1, g, peak=0.6, frm=-0.8, to=0.8):
    x = whoosh(d, f0, f1, peak); p = np.linspace(frm, to, len(x)); y = np.stack([x * np.cos((p + 1) * np.pi / 4), x * np.sin((p + 1) * np.pi / 4)], 1) * 1.414
    put(dry, t, y, g); put(wet, t, y, g * 0.35)
def rise(a, b, g):
    fly(a, b - a, 260, 7800, g, 0.97, -0.1, 0.1); u = t_(b - a); p = u / (b - a)
    put(wet, a, edge(np.sin(2 * np.pi * np.cumsum(110 * 2 ** (p * 2)) / SR) * p ** 2, 0.05, 0.02), g * 0.12)

# --- 0–12 the thought, the jet, the name
t = t_(6.2); drone = sum(np.sin(2 * np.pi * hz(n) * t + n) for n in (26, 38, 45)) * np.minimum(1, t / 1.5); put(dry, 0, edge(drone, 0.5, 0.3), 0.07)
for i, a in enumerate((0.5, 0.57, 0.64, 0.85, 0.92, 0.99, 1.06)): put(wet, a, pluck((62, 65, 69, 74, 69, 76, 77)[i], 0.9), 0.13, 0.3 * (-1) ** i)
for a in (0.0, 0.5, 1.0, 1.5, 2.0, 2.25, 2.5, 2.75): put(dry, a, low(K, 220), 0.34)
rise(1.9, 3.4, 0.3); hit(3.4, 0.7); [put(wet, 3.4, bell(n), 0.08) for n in (62, 69, 74, 81)]
fly(4.35, 1.75, 380, 1500, 1.15, 0.52, -1, 1); fly(4.7, 1.5, 5200, 900, 0.5, 0.45, -1, 1); rise(5.0, 6.0, 0.16)
hit(6, 0.8); fly(6, 2.4, 2600, 240, 0.4, 0.05, 0.5, -0.5)
pad(6, 12, 2100, 0.5); bass(6, 12, 0.3); beat(6, 11.5); arp(6, 12, 0.085, lambda t: 1400 + 400 * (t - 6)); rise(11, 12, 0.22)
# --- 12–24 less to ship
hit(12); pad(12, 20, 1250, 0.34); bass(12, 20.2, 0.27, (1, 0, 0, 1, 0, 0, 1, 0)); beat(13.5, 20, True, True, False); arp(14, 20, 0.07)
for a, g in ((14.42, 0.8), (15.42, 0.62)): put(dry, a, boom(0.45), g); put(wet, a, boom(0.3), g * 0.3)
put(dry, 16.42, low(K, 900), 0.5); put(wet, 18.0, bell(86), 0.2); put(wet, 18.0, bell(93), 0.12); put(dry, 18.0, tick(1800), 0.3)
rise(20.1, 22, 0.42); arp(20, 22, 0.07, lambda t: 2400 + 1600 * (t - 20))
# --- 22–36 the engine that was there
hit(22, 0.7); pad(22, 36, 950, 0.46); fly(23.7, 1.9, 420, 1300, 0.7, 0.45, -1, 0.3)
for i in range(28):
    t0 = 22 + i / 2; put(wet, t0, pluck(chord(t0)[1][SEQ[i % 16]] + 12, 1.2, 1500), 0.11, 0.5 * (-1) ** i)
for a in (25.0, 29.0): fly(a, 1.9, 300, 900, 0.22, 0.5, -0.3, 0.3)
put(wet, 26.9, bell(74), 0.12); [put(wet, 30.0, bell(n), 0.12) for n in (77, 81, 84)]
bass(26, 34, 0.17, (1, 0, 0, 0, 0, 0, 1, 0)); beat(30, 34, False, True, False); bass(34, 35.5, 0.25); beat(34, 35.5, True); rise(34.2, 36, 0.36)
# --- 36–50 less to load
hit(36); pad(36, 46, 1100, 0.32); bass(38, 45.5, 0.27); beat(38, 45.5, True, True)
for i in range(230):                                         # the requests, thinned out so they patter
    a = 38.4 + 5.2 * i / 230 + 0.62; good = rng.random() < 0.54; n = chord(a)[1][int(rng.integers(5))]
    put(wet if good else dry, a, pluck(n + 24, 0.18, 3000) if good else tick(500 + 500 * rng.random()), 0.05 if good else 0.07, (0.4 + 0.5 * rng.random()) if good else -0.4)
[put(wet, 44.4, bell(n), 0.1) for n in (69, 76, 81)]
fly(45.4, 0.9, 500, 1800, 0.36, 0.5, 0, 0); pad(46, 50, 1500, 0.32); arp(46, 47.4, 0.05); put(dry, 47.5, tick(1500), 0.5); put(dry, 47.5, low(K, 1500), 0.25)
fly(47.45, 0.9, 900, 5200, 0.6, 0.45, -0.8, 0.8); [put(wet, 47.9, bell(n), 0.1) for n in (76, 81, 84)]; bass(48, 50, 0.27); beat(48, 49.5); arp(48, 50, 0.07); rise(48.9, 50, 0.26)
# --- 50–62 less to wait for
hit(50); pad(50, 52.4, 900, 0.3); [put(dry, a, tick(1100), 0.34) for a in (51.5, 52.0)]; hit(52.5, 0.6)
for i in range(22): put(dry, 52.5 + i * 0.125, HATS[i % 3], 0.13, 0.2 * (-1) ** i); 
for i in range(11): put(dry, 52.5 + i * 0.25, tick(700), 0.12)
for s, n, g in ((0.33, (74, 78, 81, 86), 0.17), (0.87, (57, 62), 0.07), (1.81, (55, 60), 0.07), (2.66, (50, 53), 0.09)): [put(wet, 52.5 + s, bell(m), g) for m in n]
put(dry, 52.83, K, 0.6); kicks.append(52.83); pad(52.8, 58, 1000, 0.28); fly(55.8, 0.8, 500, 2200, 0.34, 0.5, 0.8, -0.8)
for i, a in enumerate((57.1, 57.5)): put(dry, a, tick(1900 + 200 * i), 0.4)
put(dry, 58, tick(900), 0.5); put(dry, 58, low(K, 700), 0.6); kicks.append(58)
t = t_(2.64); put(dry, 58, edge(np.sin(2 * np.pi * 55 * t) * (0.6 + 0.4 * np.sin(2 * np.pi * 6 * t)), 0.02, 0.05), 0.12); pad(58, 62, 620, 0.26)
[put(wet, 59.44, bell(n), 0.16) for n in (74, 81, 86)]; [put(wet, 60.64, bell(n), 0.07) for n in (57, 62)]; rise(60.7, 62, 0.34)
# --- 62–70 less to hold
hit(62); pad(62, 65.2, 2000, 0.44); bass(63.5, 65.25, 0.29); beat(63.5, 65.2); arp(63.5, 65.2, 0.08)
pad(65.2, 68.2, 480, 0.44)
for i, n in enumerate((81, 77, 74, 69, 65)): put(wet, 65.2 + i * 0.3, bell(n), 0.13, 0.5 * (-1) ** i)
[put(wet, 68.2 + i * 0.06, bell(n), 0.14) for i, n in enumerate((69, 74, 77, 81))]; pad(68.2, 70, 1700, 0.42); rise(68.4, 70, 0.36)
# --- 70–80 the browser
hit(70, 0.8); pad(70, 80, 2500, 0.52); bass(70, 80, 0.32); beat(70, 79.5); arp(70, 80, 0.095, lambda t: 2600 + 120 * (t - 70))
for a in (72, 74, 75, 76, 78): fly(a - 0.18, 0.55, 700, 3000, 0.34, 0.4, 0.7, -0.7); put(dry, a, boom(0.4), 0.3)
for i, n in enumerate((81, 84, 86, 84, 81, 88, 86, 84, 81, 77)): put(duckwet, 70 + i, bell(n, 1.4), 0.09, 0.2 * (-1) ** i)
rise(78.4, 80, 0.4)
# --- 80–88 the end
fly(80, 2.5, 300, 1500, 1.25, 0.46, 0, 0); fly(80.3, 2.0, 6000, 800, 0.45, 0.42, -0.3, 0.3); put(dry, 80, boom(), 0.5)
hit(81.7, 0.85)
for n in (38, 50, 57, 62, 66, 69, 74, 81): x = edge(saw(hz(n), 6.2, 1700), 0.02, 3.6); put(dry, 81.7, x, 0.085); put(wet, 81.7, x, 0.07)
for i, n in enumerate((74, 78, 81, 86, 90, 93)): put(wet, 81.7 + i * 0.125, bell(n, 3), 0.11, 0.5 * (-1) ** i)
for i, a in enumerate((83.4, 83.5, 83.6, 83.7)): put(wet, a, pluck((62, 66, 69, 74)[i] + 12, 1.2), 0.1)

# --- mix
gain = np.ones(N); r = np.arange(int(0.34 * SR)) / (0.34 * SR); dip = 1 - 0.72 * (1 - r) ** 1.6
for k in kicks: i = int(k * SR); m = min(len(dip), N - i); gain[i:i + m] = np.minimum(gain[i:i + m], dip[:m])
wet += duckwet * gain[:, None]
n = int(2.6 * SR); t = np.arange(n) / SR; ir = rng.standard_normal((n, 2)) * np.exp(-t * 2.7)[:, None]; ir[: int(0.012 * SR)] = 0
ir = high(low(ir, 5200, 1), 240, 1); ir /= np.sqrt((ir ** 2).sum(0))
F = 1 << int(np.ceil(np.log2(N + n))); room = np.fft.irfft(np.fft.rfft(wet, F, axis=0) * np.fft.rfft(ir, F, axis=0), F, axis=0)[:N]
mix = dry + duck * gain[:, None] + room * 0.95 + wet * 0.35
mix = high(mix, 28, 2); mix = shape(mix, lambda f: 10 ** ((2.5 / (1 + (2500 / (f + 1)) ** 2)) / 20)); s = low(mix.mean(1), 130)[:, None]; side = (mix[:, :1] - mix[:, 1:]) / 2; side = high(side, 160); mid = mix.mean(1, keepdims=True); mix = np.concatenate([mid + side, mid - side], 1)
end = np.ones(N); m = int(1.4 * SR); end[-m:] = np.linspace(1, 0, m) ** 1.5; mix *= end[:, None]
mix = np.tanh(mix / np.percentile(np.abs(mix), 99.7) * 0.86); mix *= 0.89 / np.abs(mix).max()
with wave.open(sys.argv[1], 'wb') as w: w.setnchannels(2); w.setsampwidth(2); w.setframerate(SR); w.writeframes((mix * 32767).astype('<i2').tobytes())
