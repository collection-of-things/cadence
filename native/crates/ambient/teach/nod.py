# From a tracker's beats and bar starts to the beats people nod on.
import numpy as np
def even(b):
    i=np.diff(b)
    if len(i)<6: return np.zeros(len(b))
    m=np.array([np.median(i[max(0,k-4):k+5]) for k in range(len(i))]); g=abs(i/m-1)<.08
    return np.array([g[max(0,k-4):k+4].mean() for k in range(len(b))])
def snare(b,at,lv):  # rise of the snare range within 60 ms of each beat
    d=np.maximum(np.diff(lv[:,22:42].astype(np.float32),axis=0,prepend=lv[:1,22:42]),0).mean(1); d=np.minimum(d,np.percentile(d,99))
    return np.array([d[(at>t-45)&(at<t+75)].max(initial=0) for t in b])
def kick(b,at,lv):
    d=np.maximum(np.diff(lv[:,2:12].astype(np.float32),axis=0,prepend=lv[:1,2:12]),0).mean(1); d=np.minimum(d,np.percentile(d,99))
    return np.array([d[(at>t-45)&(at<t+75)].max(initial=0) for t in b])
def nod(b,d,at,lv,force=None):
    """beats ms, downbeats ms, frame times, levels -> (nod beats, how even, note)"""
    b=np.asarray(b,float); d=np.asarray(d,float)
    if len(b)<8: return np.zeros(0),0.,'none'
    e=even(b); per=np.median(np.diff(b)); T=6e4/per; note=''
    di=np.unique([int(abs(b-x).argmin()) for x in d]) if len(d) else np.array([0])
    bars=np.bincount(np.diff(di)) if len(di)>1 else np.zeros(1); B=int(bars.argmax()) if bars.sum() else 4
    def every(n):
        r=np.bincount(di%n,minlength=n) if len(np.unique(np.diff(di)))<=2 else None
        # by what is counted from the last bar start, so an odd bar moves it along
        out=[]; last=None
        for k in range(len(b)):
            p=di[di<=k]; base=p[-1] if len(p) else di[0]-n*((di[0]-k)//n+1)
            if (k-base)%n==0: 
                if out and k-out[-1]<n: continue
                out.append(k)
            elif out and k-out[-1]>=n+ (n>2): out.append(k)
        return b[out]
    div=1
    if B in(3,6) and T>=150: div=3
    elif T>=142: div=2
    elif T>=104 and B==4:
        s=snare(b,at,lv); pos=np.full(len(b),-1)
        for k in di: 
            for j in range(4):
                if k+j<len(b): pos[k+j]=j
        m=[np.mean(s[pos==j]) if (pos==j).any() else 0 for j in range(4)]; note='sn '+'/'.join('%.1f'%x for x in m)
        if m[2]>1.45*max(m[1],m[3],1e-3): div=2
    if force is not None: div=force
    if div>1: o=every(div)
    elif div<1 or T<56: o=np.sort(np.r_[b,(b[1:]+b[:-1])/2])
    else: o=b
    return o,float(e.mean()),'%d/%d %s'%(div,B,note)
