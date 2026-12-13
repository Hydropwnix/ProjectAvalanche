# The avalanche: its deep rumble from above swelling fast as it comes into sight, the roar as it covers everything
# (HIT), heavy blocks tumbling in it, then the powder settling. 44.1 kHz stereo. av_sound.py <out wav>
import sys, wave, numpy as np
from scipy import signal
SR=44100; rng=np.random.default_rng(8); SEEN=.45; HIT=.86; D=3.4; n=int(D*SR); t=np.arange(n)/SR
def filt(x,f,k,o=2): return signal.sosfilt(signal.butter(o,f,btype=k,fs=SR,output='sos'),x)
def noise(f,k,o=2):
    x=filt(rng.standard_normal(n),f,k,o); return x/np.sqrt((x**2).mean())
def wob(rate,depth):
    x=filt(rng.standard_normal(n),rate,'low',2); x/=x.std(); return np.clip(1+depth*x,.15,2.6)
def env(pts):
    p=np.array(pts); return 10**(np.interp(t,p[:,0],p[:,1])/20)*(t<p[-1,0])
out=np.zeros((n,2))
for c in(0,1):
    sub=noise([36,80],'band',3)*wob(9,.45)*env([(0,-47),(SEEN-.15,-27),(SEEN,-17),(HIT-.1,-6),(HIT,-4.5),(HIT+.45,-5.5),(HIT+1.2,-18),(D,-57)])
    low=noise([60,210],'band')*wob(17,.5)*env([(0,-54),(SEEN-.15,-32),(SEEN,-21),(HIT-.1,-9),(HIT,-7),(HIT+.4,-8.5),(HIT+1.2,-26),(D,-64)])
    roar=noise([190,1500],'band')*wob(24,.35)*env([(0,-70),(SEEN-.15,-43),(SEEN,-25.5),(HIT-.1,-11.5),(HIT,-9.5),(HIT+.35,-11.5),(HIT+1.1,-31),(D,-70)])
    rush=noise([1400,9000],'band')*wob(6,.25)*env([(0,-80),(SEEN-.1,-50),(SEEN,-34),(HIT-.1,-18),(HIT,-15.5),(HIT+.4,-18),(HIT+1.2,-36),(HIT+2.2,-55),(D,-80)])
    out[:,c]=sub+low+roar+rush
# snow and blocks pounding down in it: many heavy thuds, the thickest as it hits
k=SEEN-.05
while k<HIT+.75:
    x=k; inten=np.exp(-((x-HIT)/.38)**2); k+=rng.exponential(1/(6+34*inten)); L=int(rng.uniform(.08,.25)*SR); u=np.arange(L)/SR; f=rng.uniform(38,75)+rng.uniform(40,90)*np.exp(-u/.02)
    th=np.sin(2*np.pi*np.cumsum(f)/SR)*np.exp(-u/rng.uniform(.04,.1))+.7*filt(rng.standard_normal(L),rng.uniform(300,900),'low')*np.exp(-u/.03)
    i=int(k*SR); a=(rng.uniform(-.8,.8)+1)*np.pi/4; th=th[:n-i]*rng.uniform(.06,.26)*1.35*(.2+inten); out[i:i+len(th)]+=np.stack([th*np.cos(a),th*np.sin(a)],1)
# the splash: a soft-fronted burst of snow against the screen
for c in(0,1):
    a_=np.clip(t-HIT+.10,0,None); b_=np.clip(a_/.07,0,1)*np.exp(-np.clip(a_-.08,0,None)/.16)
    out[:,c]+=noise([500,7500],'band')*b_*.22+noise([45,170],'band')*b_*.30
# the grains hissing and pattering as it settles
pat=np.zeros((n,2)); k=SEEN
while k<HIT+2.0:
    e=np.exp(-max(0,k-HIT)/.55)*np.clip((k-SEEN)/(HIT-SEEN),0,1); k+=rng.exponential(1/(200+2600*e)); i=int(k*SR); L=int(rng.uniform(.0015,.006)*SR)
    if i+L<n: pat[i:i+L]+=(rng.standard_normal(L)*np.exp(-np.arange(L)/(L/3))*rng.uniform(.2,1)*e)[:,None]*rng.uniform(.2,1,2)
out+=np.stack([filt(pat[:,c],[1800,11000],'band') for c in(0,1)],1)*.22
out=np.stack([filt(out[:,c],25,'high') for c in(0,1)],1); out=np.tanh(out*1.9)/np.tanh(1.9); out[-int(.4*SR):]*=np.linspace(1,0,int(.4*SR))[:,None]; out*=.95/np.abs(out).max()
w=wave.open(sys.argv[1],'wb'); w.setnchannels(2); w.setsampwidth(2); w.setframerate(SR); w.writeframes((out*32767).astype('<i2').tobytes()); w.close()
d=lambda i:int(round(20*np.log10(np.sqrt((out[int(i*SR):int((i+.1)*SR)]**2).mean())+1e-5))); print([(round(float(i),1),d(i)) for i in np.arange(0,3.2,.1)])
