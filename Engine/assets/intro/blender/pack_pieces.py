# Packs the splinters (pieces.py) for the game, each turned the way it flies, and prints their flights (intro.rs,
# PIECES): pack_pieces.py <pictures> <assets dir>
import sys, io, json, struct, os, numpy as np
from PIL import Image
from scipy import ndimage as nd
src,out=sys.argv[1:3]; b=[]; TURN=12; PX=80; rng=np.random.default_rng(9); K=840/2158
def bleed(im):
    a=np.array(im); m=a[...,3]>25; i=nd.distance_transform_edt(~m,return_distances=False,return_indices=True); a[...,:3]=np.where(m[...,None],a[...,:3],a[...,:3][i[0],i[1]]); return Image.fromarray(a)
cells=json.load(open(os.path.dirname(os.path.abspath(__file__))+'/born.json')); at=(1.30,1.70,2.14); row=0
for j,(points,each) in enumerate(((1,14),(2,8),(3,7))):
    cs=[c for c in cells if c['jolt']==j and c['tex']!='tri']; P=np.array([c['c'] for c in cs],float); A=np.array([c['area'] for c in cs],float)
    C=P[np.linspace(0,len(P)-1,points).astype(int)] if points>1 else P[:1]
    C=np.stack([np.linspace(P[:,0].min(),P[:,0].max(),points+2)[1:-1],np.full(points,P[:,1].mean())],1)
    for _ in range(20):
        w=np.argmin(((P[:,None]-C[None])**2).sum(-1),1); C=np.stack([np.average(P[w==q],axis=0,weights=A[w==q]) if (w==q).any() else C[q] for q in range(points)])
    for q in range(points):
        cx,cy=640+(C[q][0]-1079)*K,352+(C[q][1]-601.5)*K; off=rng.uniform(0,6.28); print('//',j,q,round(cx),round(cy),file=sys.stderr)
        for i in range(each):
            an=off+(i+rng.uniform(-.32,.32))/each*2*np.pi; u=rng.random(); sp=(520+780*u**1.2)*(1,1,1.1)[j]; size=13+17*rng.random()**1.5; r0=rng.uniform(6,16); k=rng.integers(6)
            for f in range(TURN):
                im=bleed(Image.open(f'{src}/p_{k}_{f:02d}.png').convert('RGBA')); a=im.getchannel('A').rotate(-np.degrees(an),Image.BICUBIC); im=im.convert('RGB').rotate(-np.degrees(an),Image.BICUBIC,fillcolor=(170,225,250)); im.putalpha(a)
                im=im.resize((PX,PX),Image.LANCZOS); o=io.BytesIO(); im.save(o,'WEBP',lossless=True,exact=True); b.append(o.getvalue())
            print(f'    [{at[j]+rng.uniform(.015,.05):.3f}, {cx+r0*np.cos(an):.0f}.0, {cy+r0*np.sin(an):.0f}.0, {np.cos(an)*sp:.0f}.0, {np.sin(an)*sp:.0f}.0, {size:.1f}, {row}.0, {rng.uniform(1.,2.2):.2f}, {rng.uniform(.38,.68):.2f}],'); row+=1
with open(out+'/pieces.bin','wb') as f:
    f.write(b'SEQ1'+struct.pack('<I',len(b)))
    for x in b: f.write(struct.pack('<I',len(x))+x)
print('//',len(b),sum(map(len,b)),file=sys.stderr)
