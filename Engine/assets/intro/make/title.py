# The logo's lines and words fading in: each brings in its own soft, glassy note as it appears, the three making one
# open, bright chord (E: the lines E5, PROJECT B5, AVALANCHE E6 with a breath of G#6), each note a few voices a hair
# apart so it shimmers, swelling exactly as its part fades in (intro.rs's LINES_IN, PROJECT_IN, AVALANCHE_IN), no
# strike. Under each a breath of air rising with it, and over it a few fine glints of light, as frost catching the
# light; all in a wide, gentle shimmer of echo, dying away as the ice spreads.
# title.py <out wav> (played from TITLE_FROM)
import sys, numpy as np, soundfile as sf, pedalboard
from scipy import signal
SR = 44100; FROM = .3; N = int(2.9 * SR); t = np.arange(N) / SR; rng = np.random.default_rng(9)
out = np.zeros((N, 2))

def swell(fade, fall):
    a, b = fade[0] - FROM, fade[1] - FROM; x = np.clip((t - a) / (b - a), 0, 1)
    return x * x * (3 - 2 * x) * np.exp(-np.maximum(t - b, 0) / fall)

def note(f, e, g, pan):
    # (a glassy note: its first partials, each three voices a few cents apart, gently drifting, so it shimmers)
    for ch in (0, 1):
        y = np.zeros(N)
        for k, amp in ((1, 1.0), (2, .22), (3, .06)):
            for cents in (-5, 0, 5):
                fr = f * k * 2 ** ((cents + 1.5 * np.sin(2 * np.pi * rng.uniform(.15, .4) * t + rng.uniform(0, 6.3))) / 1200)
                y += amp * np.sin(2 * np.pi * np.cumsum(fr) / SR + rng.uniform(0, 6.3)) / 3
        out[:, ch] += g * e * y * (1 + (pan if ch else -pan))

def breath(f, e, g, pan):
    # (air: soft noise round the note's upper partials, rising a little as it comes in)
    for ch in (0, 1):
        x = rng.standard_normal(N); y = np.zeros(N); B = 2048; H = 512; win = np.hanning(B); fb = np.fft.rfftfreq(B, 1 / SR); nrm = np.zeros(N)
        for s in range(0, N - B, H):
            c = f * (2 + 1.5 * e[s + B // 2]); gg = np.exp(-.5 * (np.log2(np.maximum(fb, 1) / c) / .6) ** 2)
            y[s:s + B] += np.fft.irfft(np.fft.rfft(x[s:s + B] * win) * gg, B) * win; nrm[s:s + B] += win ** 2
        y /= np.maximum(nrm, 1e-6); y /= y.std()
        out[:, ch] += g * e * y * (1 + (pan if ch else -pan))

def glints(fade, count, g):
    # (fine glints of light: tiny high pings, most as the part is half in)
    a, b = fade[0] - FROM, fade[1] - FROM
    for _ in range(count):
        k = a + (b - a) * rng.beta(2.2, 2.2); i = int(k * SR); L = int(.09 * SR); u = np.arange(L) / SR; f = rng.uniform(5200, 9800)
        p = np.sin(2 * np.pi * f * u) * np.exp(-u / rng.uniform(.012, .03)) * (1 - np.exp(-u / .0015)) * g * rng.uniform(.4, 1)
        pan = rng.uniform(-.8, .8); out[i:i + L, 0] += p[:N - i] * (1 - pan); out[i:i + L, 1] += p[:N - i] * (1 + pan)

LINES, PROJECT, AVALANCHE = (.35, 1.15), (.70, 1.40), (.95, 1.65)
e1, e2, e3 = swell(LINES, .9), swell(PROJECT, .9), swell(AVALANCHE, 1.0)
note(659.26, e1, .55, -.3); breath(659.26, e1, .05, -.3); glints(LINES, 7, .05)
note(987.77, e2, .42, .3); breath(987.77, e2, .045, .3); glints(PROJECT, 7, .05)
note(1318.5, e3, .34, 0.); note(1661.2, e3, .10, .15); breath(1318.5, e3, .045, 0.); glints(AVALANCHE, 9, .055)

out = signal.sosfiltfilt(signal.butter(2, 320, 'high', fs=SR, output='sos'), out, axis=0)
out = pedalboard.Pedalboard([pedalboard.Reverb(room_size=.82, damping=.35, wet_level=.32, dry_level=.8, width=1)])(
    out.T.astype(np.float32), SR).T.astype(np.float64)
n = int(.8 * SR); out[-n:] *= (np.cos(np.linspace(0, np.pi / 2, n)) ** 2)[:, None]
out *= 10 ** (-24.7 / 20) / np.sqrt((out.mean(1) ** 2).mean())        # (as loud as the one before it)
if np.abs(out).max() > .5: out *= .5 / np.abs(out).max()
out += (rng.random(out.shape) - rng.random(out.shape)) / 32768
sf.write(sys.argv[1], np.clip(out, -1, 1), SR, subtype='PCM_16')
m = out.mean(1); print('peak', round(20 * np.log10(np.abs(out).max()), 1), [round(20 * np.log10(np.sqrt((m[i:i + 4410] ** 2).mean()) + 1e-6)) for i in range(0, N - 4410, 4410)])
