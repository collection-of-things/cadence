// The sheet and the light: a small ray tracer. One sheet with a thickness, one lamp at its side, a lens.
// No colour is chosen anywhere. Every ray keeps count of how much cloth its light went through, and the room's
// dye says what is left of paper-coloured light after that depth: paper, then the lit colour, then the deep one.
// `node silk.mjs` draws the icon's pictures again, in about four minutes (`node silk.mjs small` only the small one).
import {Worker,isMainThread,parentPort,workerData} from 'worker_threads';import os from 'os';
export const TAUS=[0,.5,1,1.5,2,2.6,3.4,4.5];const K=TAUS.length;
const R=Math.PI/180,norm=v=>{const l=Math.hypot(...v);return v.map(x=>x/l)},cross=(a,b)=>[a[1]*b[2]-a[2]*b[1],a[2]*b[0]-a[0]*b[2],a[0]*b[1]-a[1]*b[0]],dot=(a,b)=>a[0]*b[0]+a[1]*b[1]+a[2]*b[2];
export const BASE={A:104,from:.75,to:1.75,L:2.6,turn:0,ang:45,tilt:50,len:2.1,cone:.55,skew:0,scale:.8,at:[0,0],sag:0,
 light:[-2.2,.6,.9],lampR:.35,power:1,tau:.75,refl:.35,trans:.9,through:.35,sheen:.5,rough:.22,edge:1.2,thick:.014,focus:0,lens:.0,pipe:.25,fall:2};
// hem profile: the direction of the cloth turns by 2A and back
export function hem(p,n){let x=0,b=0,o=[[0,0]];for(let i=0;i<n;i++){const f=p.from+(p.to-p.from)*(i+.5)/n,t=(p.turn+p.A+p.A*(z=>z*(z*z+.03)**(((p.plate??1)-1)/2)*1.03**((1-(p.plate??1))/2))(Math.sin(f*2*Math.PI))+(p.sharp??0)*Math.sin(f*4*Math.PI)+(p.lop??0)*Math.cos(f*4*Math.PI))*R;x+=Math.cos(t)*p.L/n;b+=Math.sin(t)*p.L/n;o.push([x,b])}
 const X=o.map(q=>q[0]),B=o.map(q=>q[1]),mx=(Math.min(...X)+Math.max(...X))/2,mb=(Math.min(...B)+Math.max(...B))/2;return o.map(q=>[q[0]-mx,q[1]-mb])}
export function frame(p){const c=Math.cos(p.tilt*R),s=Math.sin(p.tilt*R),a=p.ang*R;const r=[Math.cos(a)*c,Math.sin(a)*c,-s],x=[Math.sin(a),-Math.cos(a),0],b=[Math.cos(a)*s,Math.sin(a)*s,c];return{r,x,b}}
export function mesh(p,nu=360,nv=28){const h=hem(p,nu),{r,x,b}=frame(p),P=[],N=[];const cv=(p.cv??0);
 const at=(i,v)=>{const s=1+(p.cone-1)*v,[X,B]=h[i],l=p.len*v+p.skew*X*(1-v)+cv*X*X*(1-v);return[0,1,2].map(k=>(x[k]*(X*s-(p.bow??0)*v*v)+b[k]*(p.lift??0)*v*v+b[k]*(B*s+(p.fold??0)*(1-Math.exp(-v*v*60))*Math.exp(-((((i/nu)-(p.foldAt??.5))/(p.foldWide??.05))**2)))+r[k]*(l-p.len*.5))*p.scale+(k<2?p.at[k]:0))};
 for(let i=0;i<=nu;i++)for(let j=0;j<=nv;j++){const v=j/nv;P.push(at(i,v));const i0=Math.max(0,i-1),i1=Math.min(nu,i+1),q=at(i1,v),w=at(i0,v),e=at(i,Math.min(1,v+.01)),g=at(i,Math.max(0,v-.01));N.push(norm(cross(q.map((z,k)=>z-w[k]),e.map((z,k)=>z-g[k]))))}
 return{P,N,nu,nv}}
function rng(s){return()=>{s|=0;s=s+0x6D2B79F5|0;let t=Math.imul(s^s>>>15,1|s);t=t+Math.imul(t^t>>>7,61|t)^t;return((t^t>>>14)>>>0)/4294967296}}
function build(p){const M=mesh(p),W=M.nv+1,T=[],id=(i,j)=>i*W+j;for(let i=0;i<M.nu;i++)for(let j=0;j<M.nv;j++){T.push([id(i,j),id(i+1,j),id(i+1,j+1),0],[id(i,j),id(i+1,j+1),id(i,j+1),0])}
 const P=M.P.slice(),N=M.N.slice(),UV=P.map((_,k)=>[(k/W|0)/M.nu,(k%W)/M.nv]);
 // the cut edge: a strip as wide as the sheet is thick
 const strip=(ids,inw)=>{const base=P.length;ids.forEach((k,i)=>{const n=M.N[k],q=M.P[k],a=M.P[ids[Math.min(ids.length-1,i+1)]],c=M.P[ids[Math.max(0,i-1)]];let o=cross(norm(a.map((z,h)=>z-c[h])),n);const inn=inw(k);if(dot(o,inn.map((z,h)=>z-q[h]))>0)o=o.map(z=>-z);
   const v=UV[k][1],t=p.thick/2*Math.exp(-v*v*400);for(const s of[-1,1]){P.push(q.map((z,h)=>z+n[h]*s*t+o[h]*.0008));N.push(norm(o.map((z,h)=>z+n[h]*s*.55)));UV.push(UV[k])}});
  for(let i=0;i<ids.length-1;i++){const a=base+2*i;T.push([a,a+1,a+3,1],[a,a+3,a+2,1])}};
 const ii=[...Array(M.nu+1).keys()],jj=[...Array(W).keys()];strip(ii.map(i=>id(i,0)),k=>M.P[k+1]);strip(jj.map(j=>id(0,j)),k=>M.P[k+W]);strip(jj.map(j=>id(M.nu,j)),k=>M.P[k-W]);if(p.farEdge)strip(ii.map(i=>id(i,M.nv)),k=>M.P[k-1]);
 // bvh
 const n=T.length,cen=T.map(t=>[0,1,2].map(k=>(P[t[0]][k]+P[t[1]][k]+P[t[2]][k])/3)),ord=[...Array(n).keys()],nodes=[];
 const mk=(a,b)=>{const me=nodes.length,lo=[9e9,9e9,9e9],hi=[-9e9,-9e9,-9e9],cl=[9e9,9e9,9e9],ch=[-9e9,-9e9,-9e9];nodes.push(null);for(let i=a;i<b;i++){for(let v=0;v<3;v++)for(let k=0;k<3;k++){const z=P[T[ord[i]][v]][k];lo[k]=Math.min(lo[k],z);hi[k]=Math.max(hi[k],z)}for(let k=0;k<3;k++){const z=cen[ord[i]][k];cl[k]=Math.min(cl[k],z);ch[k]=Math.max(ch[k],z)}}
  if(b-a<=4){nodes[me]=[...lo,...hi,a,b,0];return me}const e=ch.map((z,k)=>z-cl[k]),ax=e.indexOf(Math.max(...e));const s=ord.slice(a,b).sort((i,j)=>cen[i][ax]-cen[j][ax]);for(let i=a;i<b;i++)ord[i]=s[i-a];const m=(a+b)>>1;mk(a,m);const r=mk(m,b);nodes[me]=[...lo,...hi,-1,r,0];return me};mk(0,n);
 const F=new Float64Array(n*9),Tq=new Int32Array(n*4);ord.forEach((t,i)=>{const[a,b,c,m]=T[t];for(let k=0;k<3;k++){F[i*9+k]=P[a][k];F[i*9+3+k]=P[b][k]-P[a][k];F[i*9+6+k]=P[c][k]-P[a][k]}Tq.set([a,b,c,m],i*4)});
 return{F,Tq,B:Float64Array.from(nodes.flat()),P,N,UV,W,M}}
function run({p,S,spp,w,n}){const G=build(p),{F,Tq,B,N,UV}=G,rnd=rng(77+w*1013+(p.seed??0)*7919),st=new Int32Array(64);
 // nearest hit after tmin -> writes H
 let Ht=0,Hi=-1,Hu=0,Hv=0;
 function hit(ox,oy,oz,dx,dy,dz,t0,t1,all){Hi=-1;Ht=t1;let sp=0;st[sp++]=0;const ix=1/dx,iy=1/dy,iz=1/dz;let cnt=0;
  while(sp){const o=st[--sp]*9;let a=(B[o]-ox)*ix,b=(B[o+3]-ox)*ix,lo=a<b?a:b,hi=a<b?b:a;a=(B[o+1]-oy)*iy;b=(B[o+4]-oy)*iy;if(a>b){const q=a;a=b;b=q}if(a>lo)lo=a;if(b<hi)hi=b;a=(B[o+2]-oz)*iz;b=(B[o+5]-oz)*iz;if(a>b){const q=a;a=b;b=q}if(a>lo)lo=a;if(b<hi)hi=b;if(lo>hi||hi<t0||lo>Ht)continue;
   if(B[o+6]<0){st[sp++]=B[o+7];st[sp++]=o/9+1;continue}
   for(let i=B[o+6];i<B[o+7];i++){const f=i*9,e1=F[f+3],e2=F[f+4],e3=F[f+5],g1=F[f+6],g2=F[f+7],g3=F[f+8],px=dy*g3-dz*g2,py=dz*g1-dx*g3,pz=dx*g2-dy*g1,det=e1*px+e2*py+e3*pz;if(det>-1e-14&&det<1e-14)continue;const q=1/det,tx=ox-F[f],ty=oy-F[f+1],tz=oz-F[f+2],u=(tx*px+ty*py+tz*pz)*q;if(u<0||u>1)continue;const qx=ty*e3-tz*e2,qy=tz*e1-tx*e3,qz=tx*e2-ty*e1,v=(dx*qx+dy*qy+dz*qz)*q;if(v<0||u+v>1)continue;const t=(g1*qx+g2*qy+g3*qz)*q;if(t<=t0||t>=Ht)continue;Ht=t;Hi=i;Hu=u;Hv=v}}
  return Hi>=0}
 const nrm=[0,0,0],uv=[0,0];function geo(){const a=Tq[Hi*4],b=Tq[Hi*4+1],c=Tq[Hi*4+2],w0=1-Hu-Hv;for(let k=0;k<3;k++)nrm[k]=N[a][k]*w0+N[b][k]*Hu+N[c][k]*Hv;const l=Math.hypot(nrm[0],nrm[1],nrm[2]);nrm[0]/=l;nrm[1]/=l;nrm[2]/=l;uv[0]=UV[a][0]*w0+UV[b][0]*Hu+UV[c][0]*Hv;uv[1]=UV[a][1]*w0+UV[b][1]*Hu+UV[c][1]*Hv;return Tq[Hi*4+3]}
 const q6=[.8566749,.7338918,.6287067,.5385973,.4614028,.3952737],sh=new Float64Array(6);let si=0,first=false;const ev=d=>{const v=sh[d]+si*q6[d];return v-Math.floor(v)};
 const L=p.light,Ld=norm(L),lx=norm(cross(Ld,[0.1,.2,1])),ly=cross(Ld,lx),dist0=Math.hypot(...L);
 const out=new Float32Array(S*Math.ceil((S-w)/n)*K);let acc;
 const add=(e,t)=>{if(e<=0)return;if(t>=TAUS[K-1]){acc[K-1]+=e;return}let i=0;while(t>TAUS[i+1])i++;const f=(t-TAUS[i])/(TAUS[i+1]-TAUS[i]);acc[i]+=e*(1-f);acc[i+1]+=e*f};
 let wx,wy,wz,E,LT; // sample the lamp from a point: direction, strength and what the cloth in between took
 function lamp(x,y,z){const r=Math.sqrt(first?ev(4):rnd())*p.lampR,a=(first?ev(5):rnd())*6.2832;first=false;const c=Math.cos(a)*r,s=Math.sin(a)*r*(p.lampLong??1);let X=L[0]+lx[0]*c+ly[0]*s-x,Y=L[1]+lx[1]*c+ly[1]*s-y,Z=L[2]+lx[2]*c+ly[2]*s-z;const d=Math.hypot(X,Y,Z);wx=X/d;wy=Y/d;wz=Z/d;E=p.power*Math.pow(dist0/d,p.fall);LT=0;let t=2e-3,g=0;const n0=nrm[0],n1=nrm[1],n2=nrm[2],u0=uv[0],u1=uv[1];
  while(g++<6&&hit(x,y,z,wx,wy,wz,t,d)){const m=geo(),c=Math.abs(nrm[0]*wx+nrm[1]*wy+nrm[2]*wz);if(m){t=Ht+1e-3;continue}LT+=p.tau/Math.max(c,.2);E*=p.shade??.4;t=Ht+2e-3}
  nrm[0]=n0;nrm[1]=n1;nrm[2]=n2;uv[0]=u0;uv[1]=u1}
 const tr=G.P,rl=norm(tr[G.W-1].map((z,k)=>z-tr[0][k]));
 function shade(dx,dy,dz,x,y,z,wgt,t0,m){let n0=nrm[0],n1=nrm[1],n2=nrm[2];
  if(m){ // the cut edge gathers what fell on the sheet behind it
   wgt*=Math.exp(-uv[1]*30);lamp(x,y,z);const c=n0*wx+n1*wy+n2*wz;if(c>0)add(wgt*E*c*p.edge,t0+LT+(p.skin??.4));
   const U=uv[0],V=uv[1],q=-Math.log(1-rnd())*.12,W=G.W,M=G.M,i=Math.min(M.nu,Math.round((U<.001?q*.5:U>.999?1-q*.5:U)*M.nu)),j=Math.min(M.nv,Math.round((V<.001?q:V>.999?1-q:V)*M.nv)),Q=G.P[i*W+j],nn=N[i*W+j];nrm[0]=nn[0];nrm[1]=nn[1];nrm[2]=nn[2];lamp(Q[0],Q[1],Q[2]);const q2=Math.abs(nn[0]*wx+nn[1]*wy+nn[2]*wz);add(wgt*E*q2*p.pipe,t0+LT+Math.min(1.6,.12/Math.max(q2,.05)));return}
  const vd=n0*dx+n1*dy+n2*dz;if(vd>0){n0=-n0;n1=-n1;n2=-n2}lamp(x,y,z);const c=n0*wx+n1*wy+n2*wz,av=Math.abs(vd);
  if(c>0){add(wgt*E*c*p.refl,t0+LT+(p.reflTau??.9));
   // silk: threads along the ruling spread the light across them
   let hx=wx-dx,hy=wy-dy,hz=wz-dz;const h=Math.hypot(hx,hy,hz);hx/=h;hy/=h;hz/=h;const nh=Math.max(1e-3,n0*hx+n1*hy+n2*hz),b=[n1*rl[2]-n2*rl[1],n2*rl[0]-n0*rl[2],n0*rl[1]-n1*rl[0]],hr=rl[0]*hx+rl[1]*hy+rl[2]*hz,hb=b[0]*hx+b[1]*hy+b[2]*hz,ar=p.roughAlong??.6,ab=p.rough;const ex=(hr*hr/ar/ar+hb*hb/ab/ab)/(nh*nh),vh=Math.max(.05,-(dx*hx+dy*hy+dz*hz)),fr=.06+.94*Math.pow(1-vh,5);
   add(wgt*E*p.sheen*fr*Math.exp(-ex)/(4*Math.PI*ar*ab)*Math.sqrt(c/Math.max(av,.08)),t0+LT+.05)}
  else add(wgt*E*-c*p.trans,t0+LT+p.tau/Math.max(-c,.25))}
 let row=0;for(let y=w;y<S;y+=n,row++)for(let x=0;x<S;x++){acc=out.subarray((row*S+x)*K,(row*S+x)*K+K);for(let d=0;d<6;d++)sh[d]=rnd();
  for(let s=0;s<spp;s++){si=s+(p.seed??0)*spp;first=true;const X=(x+ev(0))/S*2-1,Y=1-(y+ev(1))/S*2,r=Math.sqrt(ev(2))*p.lens,a=ev(3)*6.2832;let dx=Math.cos(a)*r,dy=Math.sin(a)*r,dz=-1;const f=5-p.focus;let ox=X-dx*f,oy=Y-dy*f,oz=5;const l=Math.hypot(dx,dy,dz);dx/=l;dy/=l;dz/=l;let t=0,wg=1,ta=0,k=0;
   while(k++<4&&wg>.02&&hit(ox,oy,oz,dx,dy,dz,t,20)){const T=Ht,m=geo(),av=Math.abs(nrm[0]*dx+nrm[1]*dy+nrm[2]*dz);shade(dx,dy,dz,ox+dx*T,oy+dy*T,oz+dz*T,m&&k>1?0:wg,ta,m);if(m)break;wg*=p.through*Math.pow(av,.5);ta+=p.tau/Math.max(av,.25);t=T+2e-3}}
  for(let q=0;q<K;q++)acc[q]/=spp}
 return out}
if(!isMainThread&&workerData?.silk){parentPort.on('message',j=>parentPort.postMessage(run(j)))}
process.setMaxListeners(0);import {EventEmitter} from 'events';EventEmitter.defaultMaxListeners=0;let pool;
export async function render(q,S,spp){const p={...BASE,...q},n=Math.max(4,os.cpus().length-3);pool??=[...Array(n)].map(()=>new Worker(new URL(import.meta.url),{workerData:{silk:1}}));
 const o=new Float32Array(S*S*K);await Promise.all(pool.map((k,w)=>new Promise((ok,no)=>{k.once('error',no);k.once('message',r=>{for(let y=w,i=0;y<S;y+=n,i++)o.set(r.subarray(i*S*K,(i+1)*S*K),y*S*K);ok()});k.postMessage({p,S,spp,w,n})})));return o}
export const done=()=>pool?.forEach(w=>w.terminate());
const lin=v=>v<=.04045?v/12.92:((v+.055)/1.055)**2.4,enc=v=>v<=.0031308?12.92*v:1.055*v**(1/2.4)-.055;
export const hex=h=>[1,3,5].map(i=>lin(parseInt(h.slice(i,i+2),16)/255));
// the dye: what is left of paper light after a depth of cloth. 0 is paper, 1 the lit colour, 2 the deep one.
export function dye(room,t){const[d,m,l]=room.map(hex);return[0,1,2].map(k=>{const a=Math.log(l[k]+.002),b=Math.log(m[k]+.002),c=Math.log(d[k]+.002);const mx=Math.max(...d);return t<1?Math.exp(a+(b-a)*t):t<2?Math.exp(b+(c-b)*(t-1)):Math.exp(c-(t-2)*(.55+1.1*(1-d[k]/mx)))})}
export function develop(f,S,room,{ev=1,grain=.012,seed=5,toe=.8,over=.16,full=3}={}){const c=TAUS.map(t=>dye(room,t)),pap=hex(room[2]),mid=hex(room[1]),pm=Math.max(...pap),mm=Math.max(...mid),mix=(a,b,t)=>a+(b-a)*t,out=new Uint8ClampedArray(S*S*4),rnd=rng(seed),gr=[.00152,.00152,.00182];
 for(let i=0;i<S*S;i++){const a=[0,0,0];for(let q=0;q<K;q++){const e=f[i*K+q]*ev;if(e)for(let k=0;k<3;k++)a[k]+=e*c[q][k]}
  // Less light takes the weak channels first, so that orange ends in red. More than full light goes through the lit colour to paper.
  const m=Math.max(a[0],a[1],a[2],1e-9),h=1-Math.exp(-1.7*m),o=1-Math.exp(-over*Math.max(0,m-full)),g=(rnd()+rnd()-1)*grain;
  for(let k=0;k<3;k++){const w=a[k]/m,q=o<.4?mix(w,Math.max(w,mid[k]/mm),o/.4):mix(Math.max(w,mid[k]/mm),pap[k]/pm,(o-.4)/.6),v=q*h*Math.pow(Math.min(1,h*1.25),toe*(1-q)),e=enc(v+gr[k]);out[i*4+k]=(e+g*Math.sqrt(e)*(h>.0005?1:.3))*255+(rnd()-.5)}out[i*4+3]=255}return out}
// The two pictures. The small one is the same sheet with a thicker edge, more light and a sharper lens.
export const ICON={cone:1.15,bow:.8,ang:36,len:3.6,scale:.88,at:[.34,.26],shade:.05,through:.1,power:6.5,lens:.028,focus:1.75,sheen:1.2,light:[-1.7,-.2,.85],lampR:.12,refl:.35,reflTau:1.7,edge:2.6,pipe:6,skin:.24,thick:.016,tau:.75,fold:.05,foldAt:.6,foldWide:.06,turn:26,plate:.75,skew:-.25,L:3.1,from:.72,to:1.74};
export const ICON32={...ICON,turn:20,thick:.036,scale:.97,at:[.38,.33],power:7.5,lens:.005};
if(isMainThread&&process.argv[1]&&import.meta.url.endsWith(process.argv[1].split('/').pop())){
 const{createCanvas}=await import('../kit/canvas.mjs'),fs=await import('fs');
 const ROOMS={ember:['#ff2859','#ff862c','#fff2ce'],stereo:['#5e4aff','#5fa1ff','#cdf6ff'],grove:['#00957e','#6dde93','#f9fcac']};
 const jobs=[['fold-32',ICON32,256,64,1],['fold',ICON,2048,24,4]].filter(j=>process.argv[2]!=='small'||j[0]!=='fold');
 for(const[file,p,S,spp,passes]of jobs){let sum;for(let i=0;i<passes;i++){const f=await render({...p,seed:i},S,spp);if(sum)for(let k=0;k<f.length;k++)sum[k]+=f[k];else sum=f}
  for(let k=0;k<sum.length;k++)sum[k]/=passes;if(process.env.KEEP)fs.writeFileSync(`${process.env.KEEP}/${file}.f32`,Buffer.from(sum.buffer));
  for(const[room,c]of Object.entries(ROOMS)){const t=createCanvas(S,S),g=t.getContext('2d'),im=g.createImageData(S,S);im.data.set(develop(sum,S,c,{grain:S>256?.01:0}));g.putImageData(im,0,0);fs.writeFileSync(new URL(`${file}-${room}.webp`,import.meta.url),t.toBuffer('image/webp',95))}}
 done()}
