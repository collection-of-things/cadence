import sys,time,glob,numpy as np,torch,torch.nn as nn,torch.nn.functional as F
from concurrent.futures import ProcessPoolExecutor
from data import *
class Net(nn.Module):
    def __init__(s,a=48,h=64): super().__init__(); s.i=nn.Linear(96,a); s.g=nn.GRU(a,h,2,batch_first=True); s.o=nn.Linear(h,3)
    def forward(s,x,h=None): y,h=s.g(torch.tanh(s.i(x)),h); return s.o(y),h
def target(g,b):
    y=np.zeros(len(g),np.float32); i=(np.asarray(b)+LATE-g[0])/STEP
    for x in i:
        k=int(round(x))
        for j,w in((-1,.5),(0,1.),(1,.5)):
            if 0<=k+j<len(y): y[k+j]=max(y[k+j],w)
    return y
if __name__=='__main__':
    import os,torch.distributed as dist; RK=int(os.environ.get('RANK',0)); WS=int(os.environ.get('WORLD_SIZE',1)); torch.set_num_threads(1); dist.init_process_group('gloo') if WS>1 else None
    mins=float(sys.argv[1]); out=sys.argv[2]; H=int(sys.argv[3]) if len(sys.argv)>3 else 64; dev=sys.argv[4] if len(sys.argv)>4 else 'mps'
    files=sorted(glob.glob('train/*.npz')); 
    with ProcessPoolExecutor(2) as ex: D=list(ex.map(load,files,chunksize=8))
    G=[]
    for d in D:
        for at,lv in d['lv']: 
            g,v=grid(at,lv); v=np.round((v+100)*2).astype(np.uint8); wn=1. if d['even']>=.8 or d['even']<.5 else 0.; nb=d['nod'] if d['even']>=.5 else []
            G.append((g,v,target(g,nb),target(g,d['beats']),target(g,d['down'] if d['even']>=.8 else []),wn))
    print(len(files),'clips',sum(1 for x in G if x[5]==0)//2,'nod-masked',sum(1 for d in D if d['even']<.5),'free',flush=True)
    torch.manual_seed(1); net=Net(h=H).to(dev); opt=torch.optim.AdamW(net.parameters(),2e-3,weight_decay=1e-3); print(sum(p.numel() for p in net.parameters()),'weights'); T=900; t0=time.time(); it=0; L=[]
    if len(sys.argv)>5: net.load_state_dict(torch.load(sys.argv[5]))
    import threading,queue; Q=queue.Queue(4); stop=False
    def widen(k,n):
        r=np.zeros(n,np.float32)
        for jj,ww in((-1,.5),(1,.5),(0,1.)):
            q=k+jj; q=q[(q>=0)&(q<n)]; r[q]=np.maximum(r[q],ww)
        return r
    def batch(rng):
        X=[];Y=[];W=[]
        for j in rng.integers(0,len(G),16):
            g,v,*ys,w=G[j]; s=rng.integers(0,max(1,len(g)-T)); v=v[s:s+T].astype(np.float32)/2-100; ks=[np.flatnonzero(y[s:s+T]==1) for y in ys]; n=len(v)
            sp=rng.choice([1,1,1,.94,.97,1.03,1.07])
            if sp!=1:
                q=np.arange(0,n-1,sp); i=q.astype(int); f=(q-i)[:,None].astype(np.float32); v=v[i]*(1-f)+v[i+1]*f; n=len(v); ks=[np.round((k-LATE/STEP)/sp+LATE/STEP).astype(int) for k in ks]
            c=np.arange(48)/47; v=v+(rng.normal(0,3)*(c-.5)*2+rng.normal(0,3)*np.sin(c*np.pi*rng.integers(1,4)+rng.uniform(0,6))+rng.uniform(-14,4)).astype(np.float32); v=np.clip(v,-100,0)
            if rng.random()<.3: v=v+rng.normal(0,.8,v.shape).astype(np.float32)
            n=min(n,T); x=np.zeros((T,96),np.float32); x[:n]=shape(v)[:n]; y=np.zeros((T,3),np.float32); y[:n]=np.stack([widen(k[k<n],n) for k in ks],1); m=np.zeros((T,3),np.float32); m[:n]=(w,1,w)
            X.append(x);Y.append(y);W.append(m)
        return [torch.from_numpy(np.stack(a)) for a in(X,Y,W)]
    def feed(seed):
        rng=np.random.default_rng(seed)
        while not stop: Q.put(batch(rng))
    for k in range(1): threading.Thread(target=feed,args=(k+10*RK+100,),daemon=True).start()
    pw=torch.tensor([6.,4.,10.])
    STEPS=int(mins)
    while it<STEPS:
        fr=it/STEPS
        for q in opt.param_groups: q['lr']=3e-3*min(1,it/100)*(.5+.5*np.cos(np.pi*fr))+2e-5
        X,Y,W=Q.get(); W[:,:60]*=.2; o,_=net(X); l=(F.binary_cross_entropy_with_logits(o,Y,reduction='none',pos_weight=pw)*W).sum((0,1))/W.sum((0,1)); loss=(l*torch.tensor([1.,.5,.5])).sum()
        opt.zero_grad(); loss.backward()
        if WS>1:
            f=torch.cat([p.grad.flatten() for p in net.parameters()]); dist.all_reduce(f); f/=WS; k=0
            for p in net.parameters(): p.grad.copy_(f[k:k+p.numel()].view_as(p)); k+=p.numel()
        nn.utils.clip_grad_norm_(net.parameters(),1.); opt.step(); it+=1; L.append(l.detach().numpy())
        if it%100==0 and RK==0: print(it,'%.0fs'%(time.time()-t0),np.mean(L[-100:],0).round(4),flush=True)
        if it%500==0 and RK==0: torch.save(net.state_dict(),out)
    if RK==0: torch.save(net.state_dict(),out)
    if WS>1: dist.barrier()
    os._exit(0)
