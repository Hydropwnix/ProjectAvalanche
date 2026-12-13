# Packs the avalanche for the game: pack_powder.py <frames> <out.bin>: "AVAL", the count, the frame by which everything is
# covered, then each frame (its length, WebP).
import sys, io, struct, glob, numpy as np
from PIL import Image
F=[Image.open(f) for f in sorted(glob.glob(sys.argv[1]+'/f_*.png'))]; A=[np.asarray(i)[...,3] for i in F]; first=next(k for k,a in enumerate(A) if (a>70).mean()>.002)
last=max(k for k,a in enumerate(A) if a.max()>3)+1; F,A=F[first:last],A[first:last];   # (till the last of it has left the screen)
cover=next(k for k,a in enumerate(A) if (a>250).all()); b=[]
for i in F: o=io.BytesIO(); i.save(o,'WEBP',quality=78,alpha_quality=80,method=6); b.append(o.getvalue())
with open(sys.argv[2],'wb') as f:
    f.write(b'AVAL'+struct.pack('<II',len(b),cover))
    for x in b: f.write(struct.pack('<I',len(x))+x)
print('first',first,'n',len(b),'cover',cover,'bytes',sum(map(len,b)))
