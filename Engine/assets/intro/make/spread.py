# The logo's ice spreading: frost needles racing out from the summit, the ice thickening behind them into the
# logo's own picture, cracks running through it. Writes the frames (grow_mountain.bin, grow_triangle.bin; the sound is
# made to them, ice_cut.py). spread.py <dir of the logo's parts> <out dir> [preview]
import sys, io, json, struct, numpy as np
from PIL import Image, ImageDraw
from scipy import ndimage as nd
from scipy.sparse import coo_matrix
from scipy.sparse.csgraph import dijkstra
src,out=sys.argv[1:3]; rng=np.random.default_rng(12)
FPS=60; DUR=2.0; FRAMES=126          # spreading for DUR s, then the last of it setting
CRACKS=[(.10,.6),(.42,.75),(.74,.85),(1.02,.6),(1.34,1.),(1.62,.7),(1.93,1.25)]   # (s, size)
sm=lambda a,b,x:(lambda t:t*t*(3-2*t))(np.clip((x-a)/(b-a),0,1))
# how far it has spread by each moment: steadily, surging a little at each crack
ts=np.linspace(0,DUR,2001); rate=.55+.35*ts/DUR
for c,s in CRACKS: rate+=1.5*s*np.where(ts>=c,np.exp(-(ts-c)/.07),0)
cum=np.cumsum(rate); cum/=cum[-1]; tau=lambda t:np.interp(t,ts,cum)
def field(art,seeds,needles):
    m=art[...,3]>6; m=nd.binary_dilation(m); H,W=m.shape; idx=-np.ones((H,W),int); idx[m]=np.arange(m.sum())
    def march(cost,seeds):
        r=[];c=[];v=[]
        for dy,dx in((0,1),(1,0),(1,1),(1,-1),(1,2),(2,1),(1,-2),(2,-1)):
            a=idx[max(0,-dy):H-max(0,dy),max(0,-dx):W-max(0,dx)]; b=idx[max(0,-dy)+dy:H-max(0,dy)+dy,max(0,-dx)+dx:W-max(0,dx)+dx]
            ca=cost[max(0,-dy):H-max(0,dy),max(0,-dx):W-max(0,dx)]; cb=cost[max(0,-dy)+dy:H-max(0,dy)+dy,max(0,-dx)+dx:W-max(0,dx)+dx]
            k=(a>=0)&(b>=0); r.append(a[k]);c.append(b[k]);v.append((ca[k]+cb[k])/2*np.hypot(dx,dy))
        g=coo_matrix((np.concatenate(v),(np.concatenate(r),np.concatenate(c))),shape=(m.sum(),)*2).tocsr()
        best=np.full(m.sum(),np.inf)
        for (x,y),t0 in seeds:
            yy,xx=np.nonzero(m); s=np.argmin((xx-x)**2+(yy-y)**2); best=np.minimum(best,dijkstra(g,directed=False,indices=s)+t0)
        T=np.full((H,W),np.inf); T[m]=best; return T
    T0=march(np.ones((H,W)),seeds); F=np.where(np.isfinite(T0),T0,0); F=nd.gaussian_filter(F,4)/np.maximum(nd.gaussian_filter(np.isfinite(T0).astype(float),4),.05)
    gy,gx=np.gradient(F); ang=np.arctan2(gy,gx)
    # needles of frost: quick paths the way it spreads, feathered at 60 degrees
    im=Image.new('F',(W,H),0); d=ImageDraw.Draw(im); ys,xs=np.nonzero(m)
    for q in range(needles):
        k=rng.integers(len(xs)); x,y=xs[k],ys[k]; a=ang[y,x]+rng.choice([0,0,1.05,-1.05])+rng.normal(0,.12); L=rng.uniform(14,60)
        ex,ey=x+L*np.cos(a),y+L*np.sin(a); d.line([x,y,ex,ey],fill=1.,width=1)
        for f in np.arange(.2,1,.16):
            for s in(1,-1):
                l=L*.28*(1-f*.7); d.line([x+(ex-x)*f,y+(ey-y)*f,x+(ex-x)*f+l*np.cos(a+s*.95),y+(ey-y)*f+l*np.sin(a+s*.95)],fill=.6,width=1)
    N=np.array(im); n1=nd.gaussian_filter(rng.standard_normal((H,W)),9); n1/=n1.std(); n2=nd.gaussian_filter(rng.standard_normal((H,W)),2); n2/=n2.std()
    T=march(np.clip(1.25+.3*n1+.15*n2,.6,2.2)*(1-.66*N),seeds)
    return T,N,m
def polyline(T,tnow,rngn):
    ys,xs=np.nonzero(np.isfinite(T)&(T<tnow)&(T>tnow*.35)); segs=[]
    if len(xs)<50: return segs
    k=rngn.integers(len(xs)); start=(float(xs[k]),float(ys[k])); a=rngn.uniform(0,6.28)
    def run(x,y,a,L,depth,at):
        n=0
        while n<L:
            l=rngn.uniform(5,15); a+=rngn.normal(0,.42); nx,ny=x+l*np.cos(a),y+l*np.sin(a); i,j=int(ny),int(nx)
            if not(0<=i<T.shape[0] and 0<=j<T.shape[1]) or not T[i,j]<tnow: return
            segs.append((x,y,nx,ny,at+n,depth)); x,y=nx,ny; n+=l
            if depth<2 and rngn.random()<.28: run(x,y,a+rngn.choice([-1,1])*rngn.uniform(.5,1.1),L*.35,depth+1,at+n)
    run(*start,a,130,0,0); run(*start,a+np.pi+rngn.normal(0,.3),130,0,0); return segs
def render(art,T,N,m,label):
    H,W=m.shape; A=art.astype(np.float32)/255; al=A[...,3]; solid=al>.2; i=nd.distance_transform_edt(~solid,return_distances=False,return_indices=True); rgb=A[...,:3][i[0],i[1]]
    g=nd.gaussian_filter(rng.standard_normal((H,W)),1.1); g/=g.std(); grain=np.clip(.30+.07*g+.75*nd.gaussian_filter(N,.5),0,1)
    lum=rgb.mean(-1,keepdims=True); frost=np.clip(rgb*.38+lum*.12+np.array([.24,.44,.52])+(.55*(grain-.35))[...,None]*np.array([1.,.8,.6]),0,1)
    # each pixel's own moment (s)
    tm=np.where(np.isfinite(T),np.interp(np.where(np.isfinite(T),T,9),cum,ts),99); tm=np.where(m,tm,99)
    crk=[]; rr=np.random.default_rng(5)
    for c,s in CRACKS:
        for _ in range(3 if label=='mountain' else 1):
            segs=polyline(T,float(tau(c+.04)),rr); 
            if len(segs)>3: crk.append((c,s,segs))
    frames=[]; fr_stat=[]
    for f in range(FRAMES):
        t=f/FPS; a=t-tm
        cov=sm(0,.045,a); thick=sm(.02,.34,a); h=nd.gaussian_filter(sm(0,.22,a),1.2); gy,gx=np.gradient(h); light=np.clip((-gx*.6-gy*.8)*-5.,-.12,.6)*(a<.5)
        alpha=al*cov*(.55+.45*grain*(1-thick)+.45*thick).clip(0,1); alpha=np.where(thick>.995,al*cov,alpha)
        col=frost*(1-thick[...,None])+rgb*thick[...,None]
        lead=np.exp(-np.clip(a,0,None)/.05)*(a>0); col=col+(lead*.35+light)[...,None]*np.array([.85,.97,1.])
        for c,s,segs in crk:
            q=t-c
            if 0<=q<.75:
                SS=3; im=Image.new('L',(W*SS,H*SS),0); d=ImageDraw.Draw(im); reach=q/.06*70
                for x,y,nx,ny,at,dep in segs:
                    if at<reach: d.line([x*SS,y*SS,nx*SS,ny*SS],fill=255,width=max(1,int((1.9-.5*dep)*SS*.8*(.8+.3*s))))
                w=np.asarray(im.resize((W,H),Image.LANCZOS),np.float32)/255*(1-sm(.22,.75,q))*.9
                dark=nd.shift(w,(1.6,1.2),order=1)*.5
                col=col*(1-dark[...,None]*.75)+np.array([.02,.12,.30])*dark[...,None]*.75; col=col*(1-w[...,None])+np.array([.93,.99,1.])*w[...,None]
        if f>=FRAMES-1: alpha,col=al,A[...,:3]
        frames.append(np.dstack([np.clip(col,0,1),np.clip(alpha,0,1)]))
    return frames
E0=json.load(open(src+'/layers.json'))['layers']
mount=np.array(Image.open(src+'/ice_mountain.png').convert('RGBA')); tri=np.array(Image.open(src+'/ice_triangle.png').convert('RGBA'))
T,N,m=field(mount,[((479,3),0),((709,174),165)],900); T/=T[np.isfinite(T)].max()
Tt,Nt,mt=field(tri,[((64,3),0)],90); Tt=.50+.46*Tt/Tt[np.isfinite(Tt)].max()
fm=render(mount,T,N,m,'mountain'); ft=render(tri,Tt,Nt,mt,'triangle')
tot=0
for name,fs in(('grow_mountain',fm),('grow_triangle',ft)):
    b=[]
    for x in fs:
        o=io.BytesIO(); Image.fromarray((x*255+.5).astype(np.uint8)).save(o,'WEBP',quality=90,alpha_quality=92,method=4); b.append(o.getvalue())
    with open(f'{out}/{name}.bin','wb') as f:
        f.write(b'SEQ1'+struct.pack('<I',len(b)))
        for x in b: f.write(struct.pack('<I',len(x))+x)
    print(name,len(b),sum(map(len,b)))
if len(sys.argv)>3:
    sheet=Image.new('RGBA',(946*2,424*5+10),(20,58,82,255))
    for k,f in enumerate((12,30,48,62,76,88,98,108,117,125)):
        sheet.alpha_composite(Image.fromarray((fm[f]*255).astype(np.uint8)),((k%2)*946,(k//2)*424))
    sheet.convert('RGB').save('sheet.png')
