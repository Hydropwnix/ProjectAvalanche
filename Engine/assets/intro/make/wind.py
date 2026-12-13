# The intro's wind, two seamless 8-second loops played together, their levels steered by the intro: a light, airy
# wind over the logo, gusting as the snow drifts (the gusts' shape is the intro's own `gust()`, the same numbers); a
# rushing wind the calm one hands over to as it builds to meet the avalanche.
# Made like real wind: air moving in several layers, each wandering on its own (no smooth repeating curves), its tone
# rising and brightening as it blows harder, a faint whistle only in the strongest gusts, fine snow hissing along it,
# and a little open space around it. Everything is made periodic (built over exactly the loop's length in frequency),
# so each loop joins itself with no crossfade.
# wind.py <calm out wav> <rush out wav> [seed]
import sys, numpy as np, soundfile as sf, pedalboard
SR = 44100; LOOP = 8.0; N = int(LOOP * SR)
rng = np.random.default_rng(int(sys.argv[3]) if len(sys.argv) > 3 else 11)
t = np.arange(N) / SR
f = np.fft.rfftfreq(N, 1 / SR)

def gust(t):
    # (as `gust()` in intro.rs: 0 to about 1, repeating every 8 s; shifted so a gust comes as the ice's sound ends)
    w = 2 * np.pi / LOOP; t = t + 4.0
    return 0.5 + 0.28 * np.sin(w * t + 0.4) + 0.14 * np.sin(3 * w * t + 2.1) + 0.08 * np.sin(5 * w * t + 4.0)

def wander(top):
    # (a slow random wander, periodic over the loop: under `top` Hz, about 0 mean, 1 deviation)
    s = np.zeros(len(f), complex); k = (f > 0) & (f < top)
    s[k] = (rng.normal(size=k.sum()) + 1j * rng.normal(size=k.sum())) / np.sqrt(1 + (f[k] / (top / 3)) ** 2)
    x = np.fft.irfft(s, N); return x / x.std()

def noise(tilt):
    # (periodic stereo noise, its spectrum falling `tilt` dB an octave: the sides partly shared, so it sounds wide)
    mag = np.where(f > 15, (np.maximum(f, 15) / 1000) ** (tilt / 6.02), 0)
    def one():
        return np.fft.irfft(mag * np.exp(2j * np.pi * rng.random(len(f))), N)
    m = one(); x = np.stack([.6 * m + .8 * one(), .6 * m + .8 * one()], 1); return x / x.std()

def shape(x, centre, width, hi_boost=None):
    # (a band that moves: shaped in short windows round the loop, each its own centre (Hz) and width (octaves))
    B = 2048; H = 512; win = np.hanning(B)[:, None]; fb = np.fft.rfftfreq(B, 1 / SR)
    lf = np.log2(np.maximum(fb, 1)); out = np.zeros_like(x); norm = np.zeros(N)
    xx = np.concatenate([x, x[:B]])
    for s in range(0, N, H):
        c = centre[s % N]; wdt = width[s % N]
        g = np.exp(-0.5 * ((lf - np.log2(c)) / wdt) ** 2)
        if hi_boost is not None:
            g = g + hi_boost[s % N] * np.clip((lf - np.log2(c)) / 3, 0, 1) * 0.06
        seg = np.fft.irfft(np.fft.rfft(xx[s:s + B] * win, axis=0) * g[:, None], B, axis=0) * win
        idx = (s + np.arange(B)) % N; np.add.at(out, idx, seg); np.add.at(norm, idx, win[:, 0] ** 2)
    return out / np.maximum(norm, 1e-6)[:, None]

def level(x, db):
    return x * (10 ** (db / 20) / np.sqrt((x ** 2).mean()))

def space(x, wet, room):
    # (a little open space, the loop's own tail wrapped back to its start so it still joins)
    v = pedalboard.Pedalboard([pedalboard.Reverb(room_size=room, damping=.6, wet_level=1, dry_level=0, width=1)])
    y = v(np.concatenate([x, x]).T.astype(np.float32), SR).T[N:]
    return x * (1 - wet) + level(y, 20 * np.log10(np.sqrt((x ** 2).mean()))) * wet

def save(path, x):
    sf.write(path, np.clip(x, -1, 1), SR, subtype='PCM_16')

# calm: the gusts as the snow drifts, made uneven by wanders of their own; three layers of air, each its own wander
g = np.clip(gust(t) + .10 * wander(.5), 0, 1.2)
layers = []
for base, spread, rate, w in ((300, 600, .35, .9), (550, 900, .6, .6), (180, 260, .25, .5)):
    mv = np.clip(g + .18 * wander(rate), 0, 1.3)
    c = base + spread * mv ** 1.5 * (1 + .08 * wander(2.5))
    layers.append(level(shape(noise(-3), c, .55 + .1 * wander(1)), -20) * (w * (.35 + .65 * mv ** 1.7))[:, None])
calm = sum(layers)
# (the whistle: a thin tone gliding with the strongest gusts, only heard at their tops)
wh_c = 650 + 450 * g + 40 * wander(1.5)
whistle = level(shape(noise(0), wh_c, np.full(N, .035)), -20) * (.10 * np.clip((g - .6) / .5, 0, 1) ** 2.5)[:, None]
# (fine snow hissing along, grainy, swelling with the gusts)
grain = np.clip(1 + .7 * wander(25), 0, 2.5)
hiss = level(shape(noise(0), np.full(N, 6500.0), np.full(N, .7)), -20) * (.10 * g ** 2 * grain)[:, None]
calm = space(calm + whistle + hiss, .18, .55)
calm = level(calm, -21)                  # (the intro sets how loud; the loop itself at a steady level)

# rush: stronger, quicker, more turbulent; its band starts near the calm one's, so the one runs on into the other
fast = np.clip(.6 + .22 * wander(.8) + .12 * wander(3), 0, 1.3)
rlayers = []
for base, spread, w in ((380, 1050, 1.0), (600, 1000, .5), (240, 400, .6)):
    mv = np.clip(fast + .15 * wander(1.2), 0, 1.4)
    c = base + spread * mv ** 1.3 * (1 + .1 * wander(4))
    rlayers.append(level(shape(noise(-3), c, .65 + .12 * wander(1.5), mv), -20) * (w * (.4 + .6 * mv))[:, None])
rwh = level(shape(noise(0), 900 + 700 * fast, np.full(N, .04)), -20) * (.07 * np.clip((fast - .7) / .5, 0, 1) ** 2)[:, None]
rhiss = level(shape(noise(0), np.full(N, 5500.0), np.full(N, .8)), -20) * (.09 * fast ** 1.5 * np.clip(1 + .6 * wander(30), 0, 2.5))[:, None]
strong = space(sum(rlayers) + rwh + rhiss, .14, .7)
strong = level(strong, -19)

save(sys.argv[1], calm); save(sys.argv[2], strong)
for n, x in (('calm', calm), ('rush', strong)):
    jump = 20 * np.log10(np.abs(x[0] - x[-1]).max() / np.percentile(np.abs(np.diff(x, axis=0)), 99))
    print(n, round(20 * np.log10(np.abs(x).max()), 1), 'peak', 'join step vs the 99th percentile step', round(jump, 1), 'dB')
