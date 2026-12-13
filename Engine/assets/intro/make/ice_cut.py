# The ice spreading, from a clean recording (kyles, "ice grinding cracking freezing designed", Freesound 452645, CC0:
# sources/): fitted to the ice's growth by cutting only, never stretched or pitched, so it stays as recorded. Its quiet
# opening builds with the first ice, its loudest crackles fall on the ice's biggest surge, its own dying away ends it.
# Each join made at the quietest moment near it, crossfaded over a few hundredths of a second. Then a touch of tone (its
# brightest top eased a little), a gentle follow of the growth's loudness, its few sharpest snaps held, and its level.
# ice_cut.py <recording> <dir of the grow bins> <out wav> [loudness dBFS rms]
import sys, io, struct, numpy as np, soundfile as sf, soxr, pedalboard
from PIL import Image
from scipy import signal

# how much ice each frame adds (its new opaqueness over the one before's)
def growth(path):
    b = open(path, 'rb').read(); at = 8; prev = 0; out = []
    for _ in range(struct.unpack('<I', b[4:8])[0]):
        size = struct.unpack('<I', b[at:at + 4])[0]
        a = np.asarray(Image.open(io.BytesIO(b[at + 4:at + 4 + size])).convert('RGBA'))[:, :, 3].astype(float) / 255
        out.append(np.clip(a - prev, 0, None).sum()); prev = a; at += 4 + size
    return np.array(out) / max(out)

a, sr = sf.read(sys.argv[1], always_2d=True); a = a.mean(1)
SR = 44100; x = soxr.resample(a, sr, SR, quality='VHQ')
LEVEL = float(sys.argv[4]) if len(sys.argv) > 4 else -28.0; D = 2.91; fps = 52.0

env = np.sqrt(np.maximum(signal.sosfiltfilt(signal.butter(2, 40, fs=SR, output='sos'), x ** 2), 0))
def quiet_near(s, reach=.05):
    i, j = int((s - reach) * SR), int((s + reach) * SR); return (i + int(np.argmin(env[i:j]))) / SR

# (pieces of the recording: from, to, in seconds of it; each placed after the one before)
PIECES = [(0.0, 1.50), (5.25, 5.75), (5.75, 7.0)]
X = .03; k = int(X * SR); fade = np.sin(np.linspace(0, np.pi / 2, k)) ** 2
out = np.zeros(0)
for idx, (s, e) in enumerate(PIECES):
    s = quiet_near(s) if s > 0 else 0.0; e = quiet_near(e) if e < len(x) / SR - .06 else len(x) / SR
    seg = x[int(s * SR):int(e * SR)].copy()
    if len(out) == 0:
        out = seg
    else:
        out = np.concatenate([out[:-k], out[-k:] * fade[::-1] + seg[:k] * fade, seg[k:]])
out = out[:int(D * SR)]
if len(out) < int(D * SR): out = np.concatenate([out, np.zeros(int(D * SR) - len(out))])

# tone: the rumble below and the brightest top eased (high shelf, 3 dB down from 7 kHz)
out = signal.sosfiltfilt(signal.butter(2, 150, 'hp', fs=SR, output='sos'), out)
w0 = 2 * np.pi * 7000 / SR; A = 10 ** (-3 / 40); al = np.sin(w0) / 2 * np.sqrt(2); c = np.cos(w0); s2 = 2 * np.sqrt(A) * al
b = [A * ((A + 1) + (A - 1) * c + s2), -2 * A * ((A - 1) + (A + 1) * c), A * ((A + 1) + (A - 1) * c - s2)]
d = [(A + 1) - (A - 1) * c + s2, 2 * ((A - 1) - (A + 1) * c), (A + 1) - (A - 1) * c - s2]
out = signal.lfilter(b, d, out)

# a gentle follow of the growth's loudness (slow, partial: the recording's own life kept)
gr = growth(sys.argv[2] + '/grow_mountain.bin') + 0.8 * growth(sys.argv[2] + '/grow_triangle.bin'); gr[0] = 0
t = np.arange(len(out)) / SR
gg = signal.sosfiltfilt(signal.butter(2, 4, fs=SR, output='sos'), np.interp(t * fps, np.arange(len(gr)), gr))
gg = np.clip(gg / gg.max(), 0, 1)
out *= (0.55 + 0.45 * gg) ** 0.8 * np.clip(t / .02, 0, 1)

# (its few sharpest snaps held by a transparent limiter, so the rest can sit as loud as the sound before it)
out *= 10 ** (LEVEL / 20) / np.sqrt((out ** 2).mean())
for _ in range(3):
    out = pedalboard.Limiter(threshold_db=-4, release_ms=60)(out[None].astype(np.float32), SR)[0].astype(np.float64)
    out *= 10 ** (LEVEL / 20) / np.sqrt((out ** 2).mean())
pk = np.abs(out).max()
if pk > .9: out *= .9 / pk
f = int(.012 * SR); out[-f:] *= np.linspace(1, 0, f)
y = np.stack([out, out], 1) + (np.random.default_rng(1).random((len(out), 2)) - np.random.default_rng(2).random((len(out), 2))) / 32768
sf.write(sys.argv[3], np.clip(y, -1, 1), SR, subtype='PCM_16')
print('length', round(len(out) / SR, 2), 'peak', round(20 * np.log10(np.abs(out).max()), 1), 'levels',
      [int(20 * np.log10(np.sqrt((out[int(i * SR):int(i * SR) + 4410] ** 2).mean()) + 1e-6)) for i in np.arange(0, D - .1, .1)])
