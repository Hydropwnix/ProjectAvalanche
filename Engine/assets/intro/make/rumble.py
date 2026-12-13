# The rumble leading into the avalanche: played as the wind starts to rise (intro.rs: `rise`), LEAD seconds before the
# avalanche's own sound, so it runs straight into it. Far up the mountain the snow lets go: a deep, rolling rumble, as
# of thunder, many slow swells of low noise overlapping, each its own pitch and side; under them the ground's tremor;
# now and then the muffled boom of a slab breaking far off. It grows and comes nearer the whole time: louder, the
# swells thicker and quicker, its top opening up, the echo of the far valley giving way to the sound close by.
# 44.1 kHz stereo. rumble.py <out wav> [seed]
import sys, numpy as np, soundfile as sf, pedalboard
from scipy import signal
SR = 44100; LEAD = 2.4; TAIL = .7; D = LEAD + TAIL; n = int(D * SR); t = np.arange(n) / SR
rng = np.random.default_rng(int(sys.argv[2]) if len(sys.argv) > 2 else 3)
def filt(x, f, k, o=2): return signal.sosfilt(signal.butter(o, f, btype=k, fs=SR, output='sos'), x, axis=0)

near = np.clip(t / LEAD, 0, 1) ** 1.6                           # (0 far off, 1 as the avalanche comes)
grow = 10 ** ((-34 + 34 * np.clip(t / LEAD, 0, 1) ** .8) / 20)  # (34 dB of growth over the lead)
grow *= np.where(t > LEAD, np.exp(-(t - LEAD) / .35), 1)         # (handed over to the avalanche's sound)
out = np.zeros((n, 2))

# the rolling swells: brown noise in a low band, each swell a slow rise and fall, its pitch and side its own
k = -.3
while k < D:
    c = float(np.interp(max(k, 0), t, near)); k += rng.exponential(1 / (5 + 22 * c))
    L = int(rng.uniform(.35, 1.1) * SR); i0 = int(max(k, 0) * SR); L = min(L, n - i0)
    if L < 64: continue
    u = np.arange(L) / L; sw = np.sin(np.pi * u) ** 1.5
    lo = rng.uniform(25, 45); hi = rng.uniform(110, 160) + 450 * c * rng.uniform(.5, 1)
    x = np.cumsum(rng.standard_normal(L)); x = filt(x - np.linspace(x[0], x[-1], L), [lo, hi], 'band', 2)
    x = x / (np.abs(x).max() + 1e-9) * sw * rng.uniform(.5, 1.2)
    pan = rng.uniform(-.7, .7) * (.4 + .6 * c); a = (pan + 1) * np.pi / 4
    out[i0:i0 + L] += np.stack([x * np.cos(a), x * np.sin(a)], 1)

# the ground's tremor: a very low, unsteady shudder
trem = filt(rng.standard_normal(n), [22, 48], 'band', 3)
trem *= np.clip(1 + .6 * filt(rng.standard_normal(n), 9, 'low', 2) / .02, .1, None)
out += (trem / np.abs(trem).max() * .9)[:, None] * (.3 + .7 * near)[:, None]

# slabs breaking far off: muffled booms, a few, more and nearer toward the end
for at in sorted(rng.uniform(.2, LEAD - .1, 7)):
    i0 = int(at * SR); L = int(.9 * SR); u = np.arange(L) / SR; c = float(np.interp(at, t, near))
    f = 34 + 40 * np.exp(-u / .06)
    b = np.sin(2 * np.pi * np.cumsum(f) / SR) * np.exp(-u / .3) * (1 - np.exp(-u / .02))
    b += filt(rng.standard_normal(L), 140 + 500 * c, 'low', 2) * np.exp(-u / .12) * .6
    b = b[:n - i0] * (.35 + .9 * c); a = rng.uniform(.25, .75) * np.pi / 2
    out[i0:i0 + len(b)] += np.stack([b * np.cos(a), b * np.sin(a)], 1)

out *= grow[:, None]
# far, then near: the far valley's echo heard more at first
far = pedalboard.Reverb(room_size=.95, damping=.7, wet_level=1, dry_level=0, width=1)(out.T.astype(np.float32), SR).T
wet = (.55 - .4 * near)[:, None]
out = out * (1 - wet) + far * wet * np.sqrt((out ** 2).mean() / max((far ** 2).mean(), 1e-12))
out = filt(out, 20, 'high', 2)
out = filt(out, 2500, 'low', 2)
out *= .9 / np.abs(out).max()
f = int(.1 * SR); out[-f:] *= np.linspace(1, 0, f)[:, None]
out += (rng.random(out.shape) - rng.random(out.shape)) / 32768
sf.write(sys.argv[1], np.clip(out, -1, 1), SR, subtype='PCM_16')
m = out.mean(1); print([int(20 * np.log10(np.sqrt((m[int(s * SR):int((s + .2) * SR)] ** 2).mean()) + 1e-7)) for s in np.arange(0, D - .1, .2)])
