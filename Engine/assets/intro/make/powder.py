# Renders the avalanche (powder.cl) on the graphics card through OpenCL: powder.py <out> <w> <h> <subframes> <frames,.. or all>
# Its motion blur: the shutter's open the whole of each frame, half a frame either side of its moment, so one frame's blur
# ends where the next's begins, and the intro blurs it further by averaging frames (intro.rs, Avalanche::exposed). 48
# subframes or more.
import ctypes as C, numpy as np, sys, os
from scipy.spatial import cKDTree
import scipy.ndimage as nd
from PIL import Image
OUT,W,H,SUB=sys.argv[1],int(sys.argv[2]),int(sys.argv[3]),int(sys.argv[4]); FRAMES=136; FS=range(FRAMES) if sys.argv[5]=='all' else [int(x) for x in sys.argv[5].split(',')]
cl=C.CDLL('OpenCL.dll'); P=C.c_void_p
for f in('clCreateContext','clCreateCommandQueue','clCreateProgramWithSource','clCreateKernel','clCreateBuffer','clCreateImage3D'): getattr(cl,f).restype=P
plat=P(); cl.clGetPlatformIDs(1,C.byref(plat),None); dev=P(); cl.clGetDeviceIDs(plat,C.c_ulong(4),1,C.byref(dev),None); e=C.c_int()
ctx=P(cl.clCreateContext(None,1,C.byref(dev),None,None,C.byref(e))); q=P(cl.clCreateCommandQueue(ctx,dev,C.c_ulonglong(0),C.byref(e)))
src=open(os.path.join(os.path.dirname(os.path.abspath(__file__)),'powder.cl'),'rb').read(); sp=C.c_char_p(src); pr=P(cl.clCreateProgramWithSource(ctx,1,C.byref(sp),None,C.byref(e)))
if cl.clBuildProgram(pr,1,C.byref(dev),b'-cl-fast-relaxed-math',None,None):
    b=C.create_string_buffer(20000); cl.clGetProgramBuildInfo(pr,dev,0x1183,C.c_size_t(20000),b,None); sys.exit(b.value.decode())
k=P(cl.clCreateKernel(pr,b'render',C.byref(e)))
# the billows: rounded lobes of three sizes (the distance to the nearest of scattered points) and soft noise, tiling
G=144
if not os.path.exists('noise.npy'):
    g=np.stack(np.meshgrid(*[np.arange(G)/G]*3,indexing='ij'),-1).reshape(-1,3); rng=np.random.default_rng(4); ch=[]
    for c in(4,9,20):
        pts=((np.stack(np.meshgrid(*[np.arange(c)]*3,indexing='ij'),-1)+rng.random((c,c,c,3)))/c%1).reshape(-1,3); d=cKDTree(pts,boxsize=1).query(g,workers=-1)[0].reshape(G,G,G)*c; ch.append(np.clip(d/1.05,0,1))
    z=sum(a*(lambda n:n/n.std())(nd.gaussian_filter(rng.standard_normal((G,)*3),s,mode='wrap')) for s,a in((12,1),(6,.6),(3,.35),(1.5,.2))); ch.append(np.clip(.5+z/z.std()*.2,0,1))
    np.save('noise.npy',np.stack(ch,-1).astype(np.float32))
n=np.ascontiguousarray(np.load('noise.npy')); fmt=(C.c_uint*2)(0x10B5,0x10DE)
img=P(cl.clCreateImage3D(ctx,C.c_ulonglong(4|32),C.byref(fmt),C.c_size_t(G),C.c_size_t(G),C.c_size_t(G),C.c_size_t(0),C.c_size_t(0),n.ctypes.data_as(P),C.byref(e))); assert e.value==0,e.value
zero=np.zeros((H,W,4),np.float32)
buf=P(cl.clCreateBuffer(ctx,C.c_ulonglong(1),C.c_size_t(zero.nbytes),None,C.byref(e)))
def dist(t):   # how far up the slope its head is: rushing down, then on past and away, hardly slowing
    D=34.; T=.60; v=30+2*38*T; x=t-T
    return D-30*t-38*t*t if t<T else D-30*T-38*T*T-60*x-(v-60)*.2*(1-np.exp(-x/.2))
os.makedirs(OUT,exist_ok=True)
# (the camera in front of the snow is the origin; clods flung ahead of it come later)
def clods(t):
    rng=np.random.default_rng(6); n=1100; X=rng.uniform(-24,24,n); a=rng.uniform(-9,4,n); pe=rng.uniform(-7,6,n); r=.012+.06*rng.random(n)**6; lob=rng.uniform(0,5,n); col=np.zeros((H,W)); al=np.zeros((H,W)); d=dist(t)+a
    y=pe*.835+d*.55+lob*t*(1-t)*1.5; z=-pe*.55+d*.835; ok=z>1.2; s=W/1.5; px=W/2+X/z*s; py=H/2-y/z*s; pr=r/z*s
    return px[ok],py[ok],pr[ok]
def draw(t,acc):
    px,py,pr=clods(t); ok=(px>-40)&(px<W+40)&(py>-40)&(py<H+40)&(pr>.25)
    for x,y,r in zip(px[ok],py[ok],pr[ok]):
        R=int(r+2); x0,x1,y0,y1=max(0,int(x)-R),min(W,int(x)+R+1),max(0,int(y)-R),min(H,int(y)+R+1)
        if x0>=x1 or y0>=y1: continue
        yy,xx=np.mgrid[y0:y1,x0:x1]; u,v=(xx-x)/r,(yy-y)/r; dd=np.hypot(u,v); m=np.clip((1-dd)*r+.5,0,1)*min(1,r*1.2); sh=np.clip(.82-.22*u*.6-.26*v,.5,1.05)
        acc[y0:y1,x0:x1,0]=acc[y0:y1,x0:x1,0]*(1-m)+sh*m; acc[y0:y1,x0:x1,1]=acc[y0:y1,x0:x1,1]*(1-m)+m
for f in FS:
    cl.clEnqueueWriteBuffer(q,buf,1,C.c_size_t(0),C.c_size_t(zero.nbytes),zero.ctypes.data_as(P),0,None,None); cc=np.zeros((H,W,2))
    for s in range(SUB):
        t=(f-.5+(s+.5)/SUB)/60; h=.5/SUB/60
        for i,v in enumerate((img,buf,C.c_int(W),C.c_int(H),C.c_float(dist(t)),C.c_float(t),C.c_float(dist(t+h)-dist(t-h)),C.c_float(2*h),C.c_int(f*997+s))): assert cl.clSetKernelArg(k,i,C.c_size_t(C.sizeof(v)),C.byref(v))==0,i
        for y0 in range(0,H,60):   # (in strips, so the card still has time for the screen)
            at=(C.c_size_t*2)(0,y0); gs=(C.c_size_t*2)(W,min(60,H-y0)); r=cl.clEnqueueNDRangeKernel(q,k,2,at,gs,None,0,None,None); assert r==0,r; cl.clFinish(q)
    out=np.zeros((H,W,4),np.float32); cl.clEnqueueReadBuffer(q,buf,1,C.c_size_t(0),C.c_size_t(out.nbytes),out.ctypes.data_as(P),0,None,None); out/=SUB
    if dist(f/60)>6:
        M=48
        for s in range(M): a=np.zeros((H,W,2)); draw((f-.5+(s+.5)/M)/60,a); cc+=a/M
    a=out[...,3:]; rgb=out[...,:3]/np.maximum(a,1e-4); rgb=np.where(rgb>.75,.75+.25*np.tanh((rgb-.75)/.25),rgb)
    # inside it: the snow streaming by (streaks out of where it comes from, over the top of the view)
    w=np.clip((8-dist(f/60))/8,0,1)
    if w>0:
        yy,xx=np.mgrid[0:H,0:W]; vx,vy=xx-W/2,yy-(H/2-.659*W/1.5); rr=np.log(np.hypot(vx,vy)+30); th=np.arctan2(vy,vx); st=0
        for gain,ta,ra,sp in((.10,1.6,.35,2.2),(.07,4.5,.8,3.0),(.045,11.,1.6,4.)):
            st=st+gain*(sum(nd.map_coordinates(n[...,3][20],[(th*ta/6.283*G)%G,((rr*ra-(f-.5+(o+.5)/8)/60*sp)*G/2)%G],order=1,mode='grid-wrap') for o in range(8))/8-.5)
        rgb=rgb*(1+w*st[...,None]*np.array([1.5,1.2,.9]))
    m=cc[...,1:]; crgb=(cc[...,:1]/np.maximum(m,1e-4))*np.array([.94,.97,1.02]); A=m+a*(1-m); rgb=(crgb*m+rgb*a*(1-m))/np.maximum(A,1e-4)
    Image.fromarray((np.clip(np.concatenate([rgb,A],-1),0,1)*255+.5).astype(np.uint8),'RGBA').save(f'{OUT}/f_{f:03d}.png')
