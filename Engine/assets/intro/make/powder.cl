// A powder avalanche as a lit volume: a tongue of boiling snow rushing down along U at the viewer (at the origin,
// looking along +z), its back thinning into dust.
__constant sampler_t S=CLK_NORMALIZED_COORDS_TRUE|CLK_ADDRESS_REPEAT|CLK_FILTER_LINEAR;
#define U (float2)(.55f,.835f)      // (y,z) up the slope, where it comes from
#define WHITE 36.f                 // how much longer its solid white middle is (powder_snow.py has the same)
#define Wp (float2)(.835f,-.55f)
static float dens(__read_only image3d_t N,float3 p,float dist,float time,int lod){
  float4 big=read_imagef(N,S,(float4)(p.x/60.f,.3f,.7f,0));
  float2 q=p.yz-U*dist; float al=dot(q,U)+(big.w-.5f)*9.f, pe=dot(q,Wp);
  float R=7.1f+clamp(al,0.f,30.f)*.06f;
  float d=(al<0? length((float2)(al*.8f,pe)) : fabs(pe))-R;
  if(d>5.2f) return -(d-5.f);          // clear air: how far it is to the snow
  // the billows ride with it, rolling back over its face
  float3 n=(float3)(p.x,q.x+time*5.f,q.y-time*6.f);
  float4 a=read_imagef(N,S,(float4)(n/34.f,0)), b=read_imagef(N,S,(float4)(n/13.f+.37f,0));
  float puff=(.5f-a.x)*4.2f+(.5f-a.y)*2.6f+(.5f-b.y)*1.5f; 
  float4 f=(float4)(.5f);
  if(lod==0){ f=read_imagef(N,S,(float4)(n/4.6f+.11f,0)); puff+=(.5f-b.z)*.8f+(.5f-f.y)*.75f+(.5f-f.z)*.35f; float4 c=read_imagef(N,S,(float4)(n/1.7f+.23f,0)); puff+=(.5f-c.y)*.55f+(.5f-c.z)*.45f; }
  float k=smoothstep(8.8f,20.8f,al-WHITE);     // toward its back
  float m=smoothstep(0.f,.32f+k*5.f,puff-d);
  // the dust off the back: torn wisps, drawn out along its way, breaking up into fewer and smaller ones to its very
  // end, so it's gone when the last of them has flown past (it never fades where it is)
  float3 e=(float3)(p.x,(al-WHITE)*.38f,pe); float4 w=read_imagef(N,S,(float4)(e/17.f+.2f,0)), v=read_imagef(N,S,(float4)(e/5.5f+w.xyz*.16f,0));
  float far=smoothstep(19.f,46.f,al-WHITE);
  float dust=smoothstep(.50f+far*.30f,.92f-far*.02f,w.w*.50f+v.w*.55f+(f.w-.5f)*.50f);
  return m*(1-k)*3.1f+(al-WHITE<48.f? m*k*dust*(.36f+far*.9f) : 0.f);
}
__kernel void render(__read_only image3d_t N,__global float4*o,int W,int H,float dist,float time,float ddist,float dtime,int seed){
  int x=get_global_id(0),y=get_global_id(1);
  uint h=x*1973u+y*9277u+seed*26699u; h=(h^(h>>13))*1274126177u; h^=h>>16; float rnd=(h&0xffff)/65536.f;
  // (each pixel at its own moment of this slice of the shutter, so the slices run into one smooth blur, never steps)
  h=h*2654435769u; h^=h>>15; h*=2246822519u; h^=h>>13; float when=(h&0xffff)/65536.f-.5f; dist+=when*ddist; time+=when*dtime;
  float3 r=normalize((float3)(((x+.5f)/W-.5f)*1.5f,(.5f-(y+.5f)/H)*1.5f*H/W,1.f)), sun=normalize((float3)(-.50f,.50f,-.71f));
  float t=.5f+rnd*.35f, T=1.f; float3 C=0;
  for(int i=0;i<230&&t<62.f&&T>.004f;i++){
    float3 p=r*t; float d=dens(N,p,dist,time,0);
    if(d<0){t+=max(-d,.3f);continue;}
    float st=.13f+t*.010f; if(T<.3f) st*=1.6f;
    if(d>.002f){
      float tau=0,s=.25f; float3 l=p;
      for(int j=0;j<6;j++){l+=sun*s; tau+=max(dens(N,l,dist,time,j<3?0:1),0.f)*s; s*=1.55f;}
      float up=max(dens(N,p+(float3)(0,.9f,-.5f),dist,time,1),0.f)*.9f+max(dens(N,p+(float3)(0,2.2f,-1.f),dist,time,1),0.f)*1.2f;
      float sunl=.46f*exp(-tau*.75f)+.34f*exp(-tau*.20f)+.20f*exp(-tau*.05f);
      float3 c=(float3)(1.f,.98f,.955f)*sunl*.54f+(float3)(.82f,.89f,.97f)*(.63f+.20f*exp(-up*.4f));
      float4 g=read_imagef(N,S,(float4)(p.x/17.f,(p.y-dist*.55f)/17.f,(p.z-dist*.835f)/17.f,0));
      c=mix(c,(float3)(.955f,.975f,1.f)*(.93f+.24f*(g.w-.25f)),clamp(1.15f-t*.12f,0.f,1.f)*.9f*(1.f-smoothstep(3.f,12.f,dist)));   // in it, daylight from all round
      if(d<.2f) c=mix((float3)(.93f,.96f,1.f),c,d*5.f);
      float a=1-exp(-d*st); C+=T*a*c; T*=1-a;
    }
    t+=st;
  }
  o[y*W+x]+=(float4)(C,1-T);
}
