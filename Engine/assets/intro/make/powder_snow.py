# The snow in the avalanche (powder.py's frames, drawn over them): grains and lumps thrown off its front, flakes
# streaming by inside it and after it, so it reads as snow and not as cloud. powder_snow.py <in> <out> <frames,.. or all>
import sys, os, glob, numpy as np, scipy.ndimage as nd
from PIL import Image
IN,OUT=sys.argv[1:3]; N=len(glob.glob(IN+'/f_*.png')); FS=range(N) if sys.argv[3]=='all' else [int(x) for x in sys.argv[3].split(',')]
os.makedirs(OUT,exist_ok=True); W,H=1290,540; SC=W/1.5; K_=8; SH=(np.arange(K_+1)/K_-.5)/60;   # (the shutter, as powder.py's: the whole frame, its way through it in K_ steps)
sm=lambda a,b,x:(lambda u:u*u*(3-2*u))(np.clip((x-a)/(b-a),0,1))
D,T=34.,.60; V=30+76*T
def dist(t):                                              # (as powder.py's)
    t=np.asarray(t,float); x=t-T
    return np.where(t<T,D-30*t-38*t*t,D-30*T-38*T*T-60*x-(V-60)*.2*(1-np.exp(-np.maximum(x,0)/.2)))
def screen(x,a,p): y=p*.835+a*.55; z=-p*.55+a*.835; zz=np.maximum(z,.05); return W/2+x/zz*SC,H/2-y/zz*SC,z
rng=np.random.default_rng(21)
# --- the grains: each leaves the front at te, faster than it, and is run over by it again
n=90000; G=dict(te=rng.uniform(-.45,.58,n),x=rng.uniform(-30,30,n),p0=rng.uniform(-1,1,n),sp=1+np.where(rng.random(n)<.72,.16,.45)*rng.random(n)**1.6,vx=rng.normal(0,3.2,n),vp=rng.normal(1.5,4.5,n),r=.012+.05*rng.random(n)**7,fl=rng.uniform(0,6.28,n))
# (in jets: where the front bursts)
jet=rng.uniform(-30,30,160); j=rng.integers(0,160,n); on=rng.random(n)<.55; G['x']=np.where(on,jet[j]+rng.normal(0,1.1,n),G['x']); G['te']=np.where(on,np.clip(rng.uniform(-.4,.54,160)[j]+rng.normal(0,.05,n),-.45,.58),G['te']); G['p0']=np.where(on,rng.uniform(-1,.7,160)[j]+rng.normal(0,.12,n),G['p0']); G['vp']+=np.where(on,rng.normal(2,4,160)[j],0)
def thrown(g,t):                                          # (they ride with the front, rolling down its face and hopping off it, and come at the viewer only as it does)
    s=t-g['te']; s=s+0*g['x']; hop=g['sp']-1; R=7+4.6*(.5+.5*np.sin(g['fl']*3))**1.4+.5*np.sin(g['x']*.9)+.6*np.sin(g['x']*.37+1); p0=np.clip(g['p0'],-1,1)*R; p=p0+g['vp']*s*.75-11*s*s; al=-np.sqrt(np.maximum(R*R-p*p,0))*1.1-10*hop*s
    x=g['x']+g['vx']*s*.8+.3*np.sin(s*8+g['fl'])*np.minimum(s*4,1)
    return x,dist(t)+al,p,np.where((s>0)&(np.abs(p)<R*1.04),sm(0,.10,s)*sm(.62,.30,s)*sm(.56,.46,t),0)
# --- the lumps: the same, bigger and fewer, as tumbling clods
m=1500; C=dict(te=rng.uniform(-.35,.53,m),x=rng.uniform(-22,22,m),p0=rng.uniform(-.9,.9,m),sp=1.0+.30*rng.random(m)**1.5,vx=rng.normal(0,2.,m),vp=rng.normal(3,3.5,m),r=.05+.20*rng.random(m)**3,fl=rng.uniform(0,6.28,m),rot=rng.uniform(-400,400,m))
def lump(seed):
    q=np.random.default_rng(seed); yy,xx=np.mgrid[-1.25:1.25:64j,-1.25:1.25:64j]; z2=0; h=np.zeros((64,64))
    for _ in range(7): cx,cy=q.normal(0,.30,2); R=q.uniform(.35,.68); h=np.maximum(h,np.sqrt(np.maximum(R*R-(xx-cx)**2-(yy-cy)**2,0)))
    h=h+nd.gaussian_filter(q.standard_normal((64,64)),1.6)*.16*(h>0); gy,gx=np.gradient(nd.gaussian_filter(h,.9)*12); nn=np.sqrt(1+gx*gx+gy*gy); L=np.clip((.5*gx+.55*gy*1+.75)/nn,0,1)
    return np.stack([.66+.36*L,nd.gaussian_filter((h>.04).astype(float),1.0)],-1)
LUMPS=[lump(s) for s in range(10)]
# --- the flakes streaming by, inside it and off its back: each has its own place in it (so far behind its head), fewer to
# its end, and flies past the viewer with it, off the screen
WHITE=36.; k=59400; END=53.+WHITE;   # (WHITE: how much longer its solid white middle is, as in powder.cl)
rows=rng.random(k); rows=np.where(rows<.89,rows/.89*(36+WHITE),36+WHITE+17*(1-np.sqrt(np.maximum(1-(rows-.89)/.11,0)))); F=dict(x=rng.uniform(-1,1,k),y=rng.uniform(-1,1,k),z=rows,r=.007+.024*rng.random(k)**4,fl=rng.uniform(0,6.28,k),dark=rng.random(k)<.42,w=rng.uniform(1,3,k))
def flakes(t):                                            # (down the avalanche's slope, at its pace)
    a=F['z']+dist(t); u=max(t-.8,0); x=F['x']*11+.2*np.sin(t*F['w']*2+F['fl'])*min(u*3,1); p=-3.8+F['y']*5.4
    px,py,z=screen(x,a,p)
    return px,py,z,a,sm(16.5,11.,a)*sm(.55,1.4,z)
# --- the chunks tumbling by with them, the last of it
cn=340; B=dict(x=rng.uniform(-9,9,cn),y=rng.uniform(-8.5,.6,cn),z=WHITE+53*rng.random(cn)**.6,r=.03+.09*rng.random(cn)**2,rot=rng.uniform(-500,500,cn),fl=np.zeros(cn))
def chunks(t): a=B['z']+dist(t); px,py,z=screen(B['x'],a,B['y']); return px,py,z,sm(24,15,a)
RB=np.array([.55,.8,1.15,1.7,2.6,4.,6.5])
def splat(px,py,on,rad,al,val,boost=.55):                 # soft dots drawn out along their way (px, py: where each is at the shutter's steps; on: whether it's there then); [coverage, value]
    ok=(al>.01)&on.any(0)&(px.min(0)<W+30)&(px.max(0)>-30)&(py.min(0)<H+30)&(py.max(0)>-30); out=np.zeros((2,H,W)); P=40
    px,py,on=px[:,ok],py[:,ok],on[:,ok].astype(float); rad,al,val=rad[ok],al[ok],val[ok]
    al=al*np.minimum(1,(rad/RB[0])**2); rad=np.clip(rad,RB[0],RB[-1]); b=np.abs(np.log(rad[:,None]/RB)).argmin(1); ln=np.minimum(np.hypot(np.diff(px,axis=0),np.diff(py,axis=0)),600).sum(0)
    for i,R in enumerate(RB):
        s=b==i
        if not s.any(): continue
        q=np.clip(np.ceil(ln[s]/(R*.7)),1,420).astype(int); idx=np.repeat(np.nonzero(s)[0],q); fr=(np.concatenate([np.arange(c) for c in q])+.5)/np.repeat(q,q)
        g=fr*K_; g0=np.minimum(g.astype(int),K_-1); g=g-g0; way=lambda c:c[g0,idx]*(1-g)+c[g0+1,idx]*g; x,y=np.clip(way(px),-1e6,1e6)+P,np.clip(way(py),-1e6,1e6)+P; sg=R*.62; wt=way(on)*al[idx]*2*np.pi*sg*sg*(1.25/np.repeat(q,q))*np.repeat(np.maximum(1,q*.7),q)**boost
        lay=np.zeros((2,H+2*P,W+2*P)); xi,yi=np.floor(x).astype(int),np.floor(y).astype(int); fx,fy=x-xi,y-yi; in_=(xi>=0)&(xi<W+2*P-1)&(yi>=0)&(yi<H+2*P-1)
        for dx in(0,1):
            for dy in(0,1):
                ww=(wt*(fx if dx else 1-fx)*(fy if dy else 1-fy))[in_]; pos=(yi[in_]+dy)*(W+2*P)+xi[in_]+dx
                for c,v in((0,ww),(1,ww*val[idx][in_])): lay[c]+=np.bincount(pos,v,(H+2*P)*(W+2*P)).reshape(H+2*P,W+2*P)
        out+=np.stack([nd.gaussian_filter(l,sg) for l in lay])[:,P:-P,P:-P]
    return 1-np.exp(-out[0]*1.3), out[1]/np.maximum(out[0],1e-6)
TINT=np.array([.97,.99,1.02])
def way_of(g,t): w=[thrown(g,t+s) for s in SH]; q=[screen(*u[:3]) for u in w]; return np.stack([u[0] for u in q]),np.stack([u[1] for u in q]),np.stack([u[2] for u in q]),w[K_//2][3]
def over(rgb,A,c,v,tint=TINT):
    B=c+A*(1-c); col=v[...,None]*tint; return (col*c[...,None]+rgb*(A*(1-c))[...,None])/np.maximum(B,1e-5)[...,None],B
def tumble(g,px,py,z1,al,t,rgb,A,most):                  # lumps drawn out along their way, the furthest first
    for i in np.argsort(-z1):
        R=g['r'][i]/max(z1[i],.5)*SC
        if al[i]<.03 or R<1 or not(-80<px[K_//2,i]<W+80 and -80<py[K_//2,i]<H+80): continue
        R=min(R,most); L=LUMPS[i%10]; L=nd.rotate(L,g['rot'][i]*t,reshape=False,order=1,mode='constant'); sz=max(3,int(R*2.5)); Li=np.stack([np.asarray(Image.fromarray(L[...,c].astype(np.float32)).resize((sz,sz),2)) for c in(0,1)],-1)
        K=int(np.clip(np.hypot(np.diff(px[:,i]),np.diff(py[:,i])).sum()/1.5,1,72)); acc=np.zeros((H,W)); vv=np.zeros((H,W))
        for q in range(K):
            u=(q+.5)/K*K_; cx,cy=int(np.interp(u,range(K_+1),px[:,i])-sz/2),int(np.interp(u,range(K_+1),py[:,i])-sz/2); xa,xb,ya,yb=max(cx,0),min(cx+sz,W),max(cy,0),min(cy+sz,H)
            if xa>=xb or ya>=yb: continue
            pa=Li[ya-cy:yb-cy,xa-cx:xb-cx]; acc[ya:yb,xa:xb]+=pa[...,1]; vv[ya:yb,xa:xb]+=pa[...,1]*pa[...,0]
        rgb,A=over(rgb,A,np.clip(acc/K*1.25,0,1)*al[i],vv/np.maximum(acc,1e-6))
    return rgb,A
for f in FS:
    im=np.asarray(Image.open(f'{IN}/f_{f:03d}.png')).astype(float)/255; rgb,A=im[...,:3],im[...,3]; t=f/60
    if t<.55:
        px,py,z,al=way_of(G,t)
        c,v=splat(px,py,z>.6,G['r']/np.maximum(z[K_//2],.6)*SC,al*.95,np.where(G['fl']<2.2,.86,1.)); rgb,A=over(rgb,A,c,v)
        px,py,z,al=way_of(C,t); al=np.where(z.min(0)>.7,al,0); x1,y1,z1=px[K_//2],py[K_//2],z[K_//2]
        rgb,A=tumble(C,px,py,z1,al,t,rgb,A,34)
    g=sm(.41,.50,t)
    if g>0:
        w=[flakes(t+s) for s in SH]; px,py,z,a=[np.stack([u[j] for u in w]) for j in range(4)]; al=w[K_//2][4]; z1=z[K_//2]; on=z>.3
        c,v=splat(px,py,on,F['r']/np.maximum(z1,.3)*SC,al*g,np.where(F['dark'],.80,1.06)); 
        # (within the white, the darker flakes are those in shadow: blue)
        tint=np.array([.95,.985,1.05]); cov=(A>.9).mean(); rgb,A=over(rgb,A,c,np.where(v<1,v*cov+(1-cov)*1.,v),tint)
        w=[chunks(t+s) for s in SH]; px,py,z=[np.stack([u[j] for u in w]) for j in range(3)]; z1=z[K_//2]; al=np.where(z.min(0)>.45,w[K_//2][3]*g,0); rgb,A=tumble(B,px,py,z1,al,t,rgb,A,60)
    Image.fromarray((np.clip(np.concatenate([rgb,A[...,None]],-1),0,1)*255+.5).astype(np.uint8),'RGBA').save(f'{OUT}/f_{f:03d}.png')
