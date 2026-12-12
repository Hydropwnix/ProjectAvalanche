# The avalanche's pace (avalanche.bin in, avalanche_pace.bin out: the frames themselves untouched; the intro plays
# them by it, blending between frames, so it runs smoothly at any frame rate): all of it played FASTER times quicker,
# and its clearing, where the rendered snow slows down as it goes (its flakes crossing the screen at a fifth of the
# pace by the end), quickened frame by frame so it keeps one steady pace (STEADY stage pixels a 60th of a second) till
# it's gone. Each frame's own pace is measured from the frames (how far their fine detail moves, in tiles). Written: "PACE", the frame count, then each frame's time (seconds from
# its first sight, f32). av_retime.py <avalanche.bin> <avalanche_pace.bin> [faster] [steady]
import sys, struct, io, numpy as np
from PIL import Image
from scipy import ndimage
FASTER = float(sys.argv[3]) if len(sys.argv) > 3 else 1.4
STEADY = float(sys.argv[4]) if len(sys.argv) > 4 else 20.0
CLEARING = 51                                   # (the first frame of its clearing: all covered before it)
b = open(sys.argv[1], 'rb').read(); assert b[:4] == b'AVAL'
n, cover = struct.unpack('<II', b[4:12]); at = 12; fr = []
for i in range(n):
    L = struct.unpack('<I', b[at:at + 4])[0]; fr.append(b[at + 4:at + 4 + L]); at += 4 + L

def detail(i):
    im = Image.open(io.BytesIO(fr[i])).convert('RGBA'); bg = Image.new('RGBA', im.size, (40, 60, 110, 255)); bg.alpha_composite(im)
    x = np.asarray(bg.convert('L')).astype(float); return x - ndimage.gaussian_filter(x, 4)
def moved(a, c):
    R = np.fft.fft2(a).conj() * np.fft.fft2(c); R /= np.abs(R) + 1e-9; k = np.fft.ifft2(R).real; k[0, 0] = 0
    y, x = np.unravel_index(k.argmax(), k.shape); H, W = k.shape
    return np.hypot(x - W if x > W // 2 else x, y - H if y > H // 2 else y), k.max()

speed = np.full(n, np.nan); prev = detail(CLEARING - 1); T = 128
for i in range(CLEARING, n - 1):
    cur = detail(i); s = []
    for y0 in range(20, 540 - T, T):
        for x0 in range(0, 1290 - T, T):
            d, q = moved(prev[y0:y0 + T, x0:x0 + T], cur[y0:y0 + T, x0:x0 + T])
            if q > .05: s.append(d)
    speed[i] = np.median(s) if s else np.nan; prev = cur
# (smoothed; where it can't be told, the one before it)
sp = speed[CLEARING:n - 1]; sp = np.where(np.isfinite(sp), sp, np.nan)
for k in range(1, len(sp)):
    if not np.isfinite(sp[k]): sp[k] = sp[k - 1]
sp = ndimage.uniform_filter1d(sp, 5, mode='nearest')
rate = np.full(n, FASTER)
rate[CLEARING:n - 1] = np.maximum(FASTER, STEADY / np.maximum(sp, 1e-3)); rate[n - 1] = rate[n - 2]
# (each frame's time: the one before's, plus a 60th of a second over its rate)
times = np.concatenate([[0.0], np.cumsum(1.0 / (60.0 * rate[:-1]))])
open(sys.argv[2], 'wb').write(b'PACE' + struct.pack('<I', n) + times.astype('<f4').tobytes())
print(f'{n} frames: {n / 60:.2f} s, covering at {cover / 60:.3f} s -> {times[-1]:.2f} s, covering at {times[cover]:.3f} s')
print('clearing pace (px/frame) measured', [round(float(v), 1) for v in sp[::4]], 'rates', [round(float(r), 2) for r in rate[CLEARING::4]])
