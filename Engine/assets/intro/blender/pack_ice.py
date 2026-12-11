# Packs the rendered ice for the game: pack_ice.py <ice frames> <assets dir>
# Each file: "SEQ1", the count, then each frame (its length, WebP).
import sys, io, struct, glob
from PIL import Image
ice, out = sys.argv[1:3]
def pack(name, files, crop, size, q):
    b = []
    for f in files:
        i = Image.open(f).convert('RGBA')
        if crop: i = i.crop(crop)
        if size: i = i.resize(size, Image.LANCZOS)
        w = io.BytesIO(); i.save(w, 'WEBP', quality=q, alpha_quality=95, method=5); b.append(w.getvalue())
    with open(f'{out}/{name}', 'wb') as f:
        f.write(b'SEQ1' + struct.pack('<I', len(b)))
        for x in b: f.write(struct.pack('<I', len(x)) + x)
    print(name, len(b), i.size, sum(map(len, b)))
I = sorted(glob.glob(ice + '/i_*.png'))
pack('grow_mountain.bin', I, (0, 0, 946, 496), None, 94)
pack('grow_triangle.bin', I, (376, 736, 582, 942), None, 94)
