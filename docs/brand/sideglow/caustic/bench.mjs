// The optical bench: lamp -> front of glass -> back of glass -> paper. Counts rays.
export function rng(a){return()=>{a|=0;a=a+0x6D2B79F5|0;let t=Math.imul(a^a>>>15,1|a);t=t+Math.imul(t^t>>>7,61|t)^t;return((t^t>>>14)>>>0)/4294967296}}
// surface: z = Σ c·x^i·y^j + Σ gaussian dents. Leaves z and slopes in H.
const H=[0,0,0];
function surf(s,x,y){
  const c=s.c,x2=x*x,y2=y*y;
  let z=c[0]*x+c[1]*y+c[2]*x2+c[3]*x*y+c[4]*y2+c[5]*x2*x+c[6]*x2*y+c[7]*x*y2+c[8]*y2*y+c[9]*x2*x2+c[10]*x2*y2+c[11]*y2*y2;if(c.length>12)z+=c[12]*x2*x*y+c[13]*x*y2*y;
  let a=c[0]+2*c[2]*x+c[3]*y+3*c[5]*x2+2*c[6]*x*y+c[7]*y2+4*c[9]*x2*x+2*c[10]*x*y2;if(c.length>12)a+=3*c[12]*x2*y+c[13]*y2*y;
  let b=c[1]+c[3]*x+2*c[4]*y+c[6]*x2+2*c[7]*x*y+3*c[8]*y2+2*c[10]*x2*y+4*c[11]*y2*y;if(c.length>12)b+=c[12]*x2*x+3*c[13]*x*y2;
  if(s.g)for(const g of s.g){const dx=x-g[1],dy=y-g[2],C=Math.cos(g[5]),S=Math.sin(g[5]);const u=(dx*C+dy*S)/g[3],v=(-dx*S+dy*C)/g[4];const e=g[0]*Math.exp(-.5*(u*u+v*v));z+=e;const eu=-e*u/g[3],ev=-e*v/g[4];a+=eu*C-ev*S;b+=eu*S+ev*C}
  H[0]=z;H[1]=a;H[2]=b}
// P: front, back (thickness P.th), P.lamp {ax, ay, w}, P.paper {d, tx, ty}, P.n, P.disp, P.ap {rx, ry, soft}
// calls land(u, v, weight, band t 0 red..1 pale)
export function shoot(P,N,seed,land){
  const R=rng(seed),{front,back,th,lamp,paper,ap}=P;const m=Math.floor(Math.sqrt(N));
  const ctx=Math.cos(paper.tx),stx=Math.sin(paper.tx),cty=Math.cos(paper.ty),sty=Math.sin(paper.ty);
  // paper axes
  const U=[ctx,0,-stx],V=[-stx*sty,cty,-ctx*sty],Nn=[stx*cty,sty,ctx*cty];
  for(let i=0;i<m;i++)for(let j=0;j<m;j++){
    let x=((i+R())/m*2-1)*ap.rx,y=((j+R())/m*2-1)*ap.ry;
    const r=Math.hypot(x/ap.rx,y/ap.ry);if(r>=1)continue;
    let w=1;if(ap.soft){const q=Math.min(1,(1-r)/ap.soft);w=q*q*(3-2*q)}
    if(ap.side)w*=Math.exp(-ap.side*(x*Math.cos(ap.sa||0)+y*Math.sin(ap.sa||0)+1));
    // the lamp is a disc of angular radius w
    const la=6.2831853*R(),lr=lamp.w*Math.sqrt(R());
    let dx=Math.tan(lamp.ax)+lr*Math.cos(la),dy=Math.tan(lamp.ay)+lr*Math.sin(la),dz=1;
    let l=1/Math.hypot(dx,dy,1);dx*=l;dy*=l;dz*=l;
    surf(front,x,y);let z=H[0];
    const t=R(),n=P.n+P.disp*(t-.5)*2;
    // refract in
    let nl=1/Math.hypot(H[1],H[2],1),nx=-H[1]*nl,ny=-H[2]*nl,nz=nl;
    let ci=dx*nx+dy*ny+dz*nz;if(ci<=0)continue;let e=1/n,k=1-e*e*(1-ci*ci);let ct=Math.sqrt(k);
    let F=((ci-n*ct)/(ci+n*ct))**2,F2=((n*ci-ct)/(n*ci+ct))**2;w*=1-(F+F2)/2;
    let q=ct-e*ci;dx=e*dx+q*nx;dy=e*dy+q*ny;dz=e*dz+q*nz;
    // to the back
    let s=th/dz,X,Y;let ok=0;
    for(let it=0;it<8;it++){X=x+s*dx;Y=y+s*dy;surf(back,X,Y);const f=z+s*dz-th-H[0],df=dz-H[1]*dx-H[2]*dy;const ds=f/df;s-=ds;if(Math.abs(ds)<1e-6){ok=1;break}}
    if(!ok||s<0)continue;X=x+s*dx;Y=y+s*dy;surf(back,X,Y);z=th+H[0];
    nl=1/Math.hypot(H[1],H[2],1);nx=-H[1]*nl;ny=-H[2]*nl;nz=nl;ci=dx*nx+dy*ny+dz*nz;if(ci<=0)continue;
    k=1-n*n*(1-ci*ci);if(k<=0)continue;ct=Math.sqrt(k);
    F=((n*ci-ct)/(n*ci+ct))**2;F2=((ci-n*ct)/(ci+n*ct))**2;w*=1-(F+F2)/2;
    q=ct-n*ci;dx=n*dx+q*nx;dy=n*dy+q*ny;dz=n*dz+q*nz;
    // to the paper
    const den=dx*Nn[0]+dy*Nn[1]+dz*Nn[2];if(den<=1e-3)continue;
    const tt=((-X)*Nn[0]+(-Y)*Nn[1]+(th+paper.d-z)*Nn[2])/den;if(tt<0)continue;
    const px=X+tt*dx,py=Y+tt*dy,pz=z+tt*dz-th-paper.d;
    land(px*U[0]+pz*U[2],px*V[0]+py*V[1]+pz*V[2],w,t);
  }}
// camera: finds the frame (centre, half-width, roll)
export function meter(P,pad=1.15,roll=0){const A=[],B=[],C=Math.cos(roll),S=Math.sin(roll);shoot(P,20000,7,(u,v)=>{A.push(u*C+v*S);B.push(-u*S+v*C)});if(A.length<500)return null;
  const q=(a,p)=>a[Math.floor(a.length*p)];A.sort((a,b)=>a-b);B.sort((a,b)=>a-b);
  const x0=q(A,.01),x1=q(A,.99),y0=q(B,.01),y1=q(B,.99);return{cx:(x0+x1)/2,cy:(y0+y1)/2,h:Math.max(x1-x0,y1-y0)/2*pad,roll}}
export function expose(P,cam,S,N,seed,buf=new Float32Array(S*S*3)){
  const C=Math.cos(cam.roll),D=Math.sin(cam.roll),k=S/2/cam.h;
  shoot(P,N,seed,(u,v,w,t)=>{const a=((u*C+v*D)-cam.cx)*k+S/2-.5,b=((-u*D+v*C)-cam.cy)*k+S/2-.5;const i=Math.floor(a),j=Math.floor(b);if(i<0||j<0||i>=S-1||j>=S-1)return;
    // three layers of film with overlapping sensitivity
    const L=Math.max(0,1-t*1.6)*w,M=Math.max(0,1-Math.abs(t-.5)*2.2)*w,Q=Math.max(0,1-(1-t)*1.6)*w;
    const fx=a-i,fy=b-j;
    for(let o=0;o<4;o++){const ww=(o&1?fx:1-fx)*(o>1?fy:1-fy),p=((j+(o>>1))*S+i+(o&1))*3;buf[p]+=L*ww;buf[p+1]+=M*ww;buf[p+2]+=Q*ww}});
  return buf}
const lin=h=>[1,3,5].map(i=>{const v=parseInt(h.slice(i,i+2),16)/255;return v<=.04045?v/12.92:((v+.055)/1.055)**2.4});
const enc=v=>v<=.0031308?v*12.92:1.055*v**(1/2.4)-.055;
export const ROOMS={ember:['#ff2859','#ff862c','#fff2ce'],stereo:['#5e4aff','#5fa1ff','#cdf6ff'],grove:['#00957e','#6dde93','#f9fcac']};
const lab=c=>{const l=Math.cbrt(.4122214708*c[0]+.5363325363*c[1]+.0514459945*c[2]),m=Math.cbrt(.2119034982*c[0]+.6806995451*c[1]+.1073969566*c[2]),s=Math.cbrt(.0883024619*c[0]+.2817188376*c[1]+.6299787005*c[2]);return[.2104542553*l+.793617785*m-.0040720468*s,1.9779984951*l-2.428592205*m+.4505937099*s,.0259040371*l+.7827717662*m-.808675766*s]};
const unlab=([L,a,b])=>{const l=(L+.3963377774*a+.2158037573*b)**3,m=(L-.1055613458*a-.0638541728*b)**3,s=(L-.0894841775*a-1.291485548*b)**3;return[4.0767416621*l-3.3077115913*m+.2309699292*s,-1.2684380046*l+2.6097574011*m-.3413193965*s,-.0041960863*l-.7034186147*m+1.707614701*s]};
// development: density of the negative -> room light. deep room red -> red -> orange -> paper
export function develop(buf,S,{room='ember',ev=1,grain=.02,toe=1.15,split=.55,ref}={},px){
  const [a,b,c]=ROOMS[room].map(h=>lab(lin(h)));const g=lab(lin('#050506'));
  const deep=[a[0]*.52,a[1]*.62,a[2]*.62+(room==='ember'?.02:0)];
  const stops=[[0,g],[.16,[a[0]*.3,a[1]*.36,a[2]*.36+(room==='ember'?.008:0)]],[.34,deep],[.54,[a[0]*.97,a[1]*.95,a[2]+(room==='ember'?.022:0)]],[.74,b],[.97,c],[1,c]];
  const lut=new Float32Array(1025*3);for(let i=0;i<=1024;i++){const x=i/1024;let k=0;while(k<stops.length-2&&x>stops[k+1][0])k++;const[p,A]=stops[k],[q,B]=stops[k+1];let f=Math.min(1,(x-p)/(q-p));for(let n=0;n<3;n++)lut[i*3+n]=A[n]+(B[n]-A[n])*f}
  {const q=lut.slice(),r=70;for(let n=0;n<3;n++)for(let i=0;i<=1024;i++){let s=0,w=0;for(let k=-r;k<=r;k++){const j=i+k;if(j<0||j>1024)continue;const g=Math.exp(-k*k/1800)*(i<r?Math.max(0,1-Math.abs(k)/(i+1)):1);s+=q[j*3+n]*g;w+=g}lut[i*3+n]=s/w}}
  if(!ref){const s=[];for(let i=0;i<S*S;i+=3)s.push(buf[i*3]+buf[i*3+1]+buf[i*3+2]);s.sort((x,y)=>x-y);ref=s[Math.floor(s.length*.97)]||1}
  const R=rng(4);
  for(let i=0;i<S*S;i++){const L=buf[i*3],M=buf[i*3+1],Q=buf[i*3+2],E=(L+M+Q)/ref*ev;
    let d=1-Math.exp(-(E**toe)*1.9);
    // where the glass left mostly long light it prints redder, mostly short: paler
    const tint=(Q-L)/(L+M+Q+1e-6);d+=split*tint*d*(1-d);
    const gr=1+grain*(R()+R()+R()-1.5)*(1.25-d);
    const j=Math.max(0,Math.min(1023.99,d*1024)),k=Math.floor(j),f=j-k;const o=[0,0,0];for(let n=0;n<3;n++)o[n]=lut[k*3+n]*(1-f)+lut[k*3+3+n]*f;
    for(let n=0;n<3;n++)o[n]*=gr;const r=unlab(o);for(let n=0;n<3;n++)px[i*4+n]=Math.max(0,Math.min(255,enc(Math.max(0,Math.min(1,r[n])))*255+R()-.5));px[i*4+3]=255}
  return ref}
