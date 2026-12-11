# The ice cut into shards: cells (convex, long along the way the ice grows), when each breaks out, and which way.
import numpy as np, json
from PIL import Image
from scipy import ndimage as nd
A='C:/Users/kenny/Documents/ProjectAvalanche/Engine/assets/intro/'
rng=np.random.default_rng(5)
def clip(poly,a,b,c):  # keep a*x+b*y<=c
    out=[]
    for i in range(len(poly)):
        p,q=poly[i],poly[(i+1)%len(poly)]; dp=a*p[0]+b*p[1]-c; dq=a*q[0]+b*q[1]-c
        if dp<=0: out.append(p)
        if dp*dq<0: t=dp/(dp-dq); out.append((p[0]+t*(q[0]-p[0]),p[1]+t*(q[1]-p[1])))
    return out
cells=[]
def region(tex,mask,T,off,planes,dirv,along,across):
    # mask/T in the piece's own pixels; off = the piece's place in the logo's frame
    H,W=mask.shape; d=np.array(dirv,float); d/=np.linalg.norm(d); n=np.array([-d[1],d[0]])
    M=np.array([d/along,n/across])  # to a space where cells are round
    yy,xx=np.nonzero(mask); ok=np.ones(len(xx),bool)
    for a,b,c in planes: ok&=a*xx+b*yy<=c
    P=np.stack([xx[ok],yy[ok]],1).astype(float)
    if len(P)<20: return
    S=[]
    for i in rng.permutation(len(P)):
        q=M@P[i]
        if all(((q-s)**2).sum()>rng.uniform(.5,1.1)**2 for s in S): S.append(q)
    S=np.array(S); lab=np.argmin((((P@M.T)[:,None]-S[None])**2).sum(2),1)
    for k,s in enumerate(S):
        m=lab==k
        if m.sum()<12: continue
        box=[(-20,-20),(W+20,-20),(W+20,H+20),(-20,H+20)]; poly=box
        for j,o in enumerate(S):
            if j==k: continue
            v=o-s; c=(o@o-s@s)/2; w=v@M
            poly=clip(poly,w[0],w[1],c)
            if not poly: break
        for a,b,c in planes: poly=clip(poly,a,b,c) if poly else poly
        # trimmed to the ice there
        x0,y0=P[m].min(0)-3; x1,y1=P[m].max(0)+3
        for a,b,c in((-1,0,-x0),(1,0,x1),(0,-1,-y0),(0,1,y1)): poly=clip(poly,a,b,c) if poly else poly
        if len(poly)<3: continue
        px=P[m].astype(int)
        cells.append(dict(tex=tex,poly=[(p[0]+off[0],p[1]+off[1]) for p in poly],T=float(T[px[:,1],px[:,0]].mean()),
            area=int(m.sum()),dir=d.tolist(),c=[float(P[m][:,0].mean()+off[0]),float(P[m][:,1].mean()+off[1])],
            pts=(P[m][rng.integers(0,m.sum(),24)]+off).tolist()))
mi=Image.open(A+'ice_mountain.png').convert('RGBA'); a=np.array(mi)[...,3]; T=np.array(Image.open(A+'ice_mountain_time.png')).astype(float)/65535
l,_=nd.label(a>0); big=np.argsort(nd.sum(a>0,l,range(1,l.max()+1)))[::-1]+1
main=l==big[0]
for k in big[2:]: main|=l==k
right=l==big[1]
for nm,m in(('main',main),('right',right)):
    i=np.array(mi); i[...,3]=np.where(m,i[...,3],0); Image.fromarray(i).save(nm+'.png')
Image.open(A+'ice_triangle.png').convert('RGBA').save('tri.png'); ti=np.array(Image.open('tri.png'))[...,3]>0; tT=np.array(Image.open(A+'ice_triangle_time.png')).astype(float)/65535
# the crop's points (540,0) to the piece's (600,103)
X=lambda x:x-60; Y=lambda y:y-103
o=(600,103)
R=lambda planes,d:region('main',main,T,o,planes,d,60,27)
R([(1,0,X(358))],(-.75,.62))
R([(-1,0,-X(358)),(1,0,X(480))],(-.66,.75))
R([(-1,0,-X(480)),(1,0,X(541)),(0,1,Y(373))],(-.66,.75))
R([(-1,0,-X(541)),(0,1,Y(373))],(.64,.77))
R([(-1,0,-X(480)),(0,-1,-Y(373))],(-.78,.62))
region('right',right,T,o,[],(.75,.66),60,26)
region('tri',ti,tT,(1014,937),[],(.0,1),45,26)
tot=sum(c['area'] for c in cells); cells.sort(key=lambda c:c['T']); cum=0
for c in cells:
    f=cum/tot; cum+=c['area']; j=0 if f<.24 else 1 if f<.58 else 2
    lo,hi=((0,.24),(.24,.58),(.58,1))[j]; c['jolt']=j; c['r']=(f-lo)/(hi-lo)
print(len(cells),[sum(c['jolt']==j for c in cells) for j in range(3)])
json.dump(cells,open('cells.json','w'))
