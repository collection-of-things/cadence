import glob,numpy as np,os
from nod import nod
STEP=20.; LATE=60.   # grid, and how much later than the beat the answer is asked for
FORCE={}
FREE=set()
def grid(at,lv,start=None):
    g=np.arange(at[0] if start is None else start,at[-1],STEP); i=np.clip(np.searchsorted(at,g),1,len(at)-1); w=np.clip((g-at[i-1])/(at[i]-at[i-1]),0,1)[:,None]
    return g,(lv[i-1]*(1-w)+lv[i]*w)
def shape(lv):
    # Everything is judged from the loudest of late, so volume does not matter.
    k=np.arange(len(lv))*1.2*STEP/1000; ref=np.maximum(np.maximum.accumulate(lv.max(1)+k)-k,-78.)
    v=np.clip((lv-ref[:,None])/20+1.5,-1.5,1.5).astype(np.float32); d=np.diff(v,axis=0,prepend=v[:1])
    return np.concatenate([v,np.clip(4*d,-3,3)],1)
def load(p,kinds='al'):
    z=np.load(p); L=z['l'].astype(np.float32)/2; name=os.path.basename(p)[:-4]
    b,d=z['beats'],z['down']

    o,e,note=nod(b,d,z['at_l'],L,FORCE.get(name))
    if name in FREE: o,e=np.zeros(0),0.
    out=[]
    for k in kinds: out.append((z['at_'+k].astype(float),z[k].astype(np.float32)/2-100))
    return dict(name=name,nod=o,beats=np.array(b,float),down=np.array(d,float),even=e,note=note,lv=out)

