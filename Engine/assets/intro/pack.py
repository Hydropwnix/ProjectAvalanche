# Packs the rendered spray for the game: its frames from its first sight (WebP), and each frame's front by band
# (the stage x left of which the spray has covered the logo), as `spray.bin` (see intro.rs, Spray::load).
import sys, io, struct, glob
import numpy as np
from PIL import Image, ImageFilter
src, out = sys.argv[1], sys.argv[2]
OUT_FADE = int(0.3 * 60)
BANDS, BAND_Y, BEYOND = 240, (-120.0, 840.0), (-400.0, 2080.0)
files = sorted(glob.glob(src + '/f_*.png'))
ims = [Image.open(f).convert('RGBA') for f in files]
W, H = ims[0].size; S = 1280.0 / W
alpha = [np.asarray(im.getchannel('A').filter(ImageFilter.BoxBlur(5)), np.float32) / 255 for im in ims]
seen = [float((a > 0.3).mean()) for a in alpha]
first = next(k for k, v in enumerate(seen) if v > 0.004)
cm = np.zeros((H, W), np.float32)
fronts = []
for k in range(first, len(ims)):
    cm = np.maximum(cm, alpha[k])
    row = []
    for b in range(BANDS):
        y = BAND_Y[0] + (b + 0.5) * (BAND_Y[1] - BAND_Y[0]) / BANDS
        r = int(np.clip(y / S, 0, H - 1))
        un = np.nonzero(cm[r] < 0.93)[0]
        px = un[0] if len(un) else W
        row.append(BEYOND[0] if px == 0 else BEYOND[1] if px >= W - 2 else px * S)
    fronts.append(row)
fronts = np.array(fronts, np.float32)
# the cut a little behind the spray (some frames and pixels), so it never shows through the spray's gaps
LAG, BACK = 4, 70.0
lagged = np.concatenate([np.full((LAG, BANDS), BEYOND[0], np.float32), fronts[:-LAG]])
fronts = np.where(lagged >= BEYOND[1], BEYOND[1], np.where(lagged - BACK <= 0, BEYOND[0], lagged - BACK)).astype(np.float32)
n = len(fronts)
full = next((k for k in range(n) if (fronts[k] >= BEYOND[1]).all()), None)
print('frames', len(ims), 'first', first, 'kept', n, 'all covered at', full)
# a floor: everything covered by the time the spray starts fading out at the latest
end = n - OUT_FADE - 6
for k in range(n):
    floor = BEYOND[0] + (BEYOND[1] - BEYOND[0]) * min(1.0, k / end)
    fronts[k] = np.maximum(fronts[k], floor)
    if k / end >= 1.0: fronts[k] = BEYOND[1]
fronts = np.maximum.accumulate(fronts, axis=0)
blobs = []
for im in ims[first:]:
    buf = io.BytesIO(); im.save(buf, 'WEBP', quality=82, alpha_quality=90, method=6); blobs.append(buf.getvalue())
with open(out, 'wb') as f:
    f.write(b'SPRY' + struct.pack('<III', n, 0, BANDS))
    f.write(fronts.astype('<f4').tobytes())
    for bl in blobs:
        f.write(struct.pack('<I', len(bl)) + bl)
print('bytes', sum(map(len, blobs)), 'mid-band fronts by frame:', [int(fronts[k][120]) for k in range(0, n, 8)])
