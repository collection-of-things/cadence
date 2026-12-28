# collect.py <part> <parts>: previews -> band levels as both players hear them + the tracker's beats. No sound is kept.
import json,urllib.request,urllib.parse,sys,os,time,re,subprocess,numpy as np,torch,threading,queue
def ranges(rate,page):
    # Which bins of the spectrum go into each of the 48 bands: as the page's analyser and as the engine count them.
    e=[20*1000**(i/48)*2048/rate for i in range(49)]; out=[]
    for i in range(48):
        lo=int(np.floor(e[i])); hi=min(1024,int(np.ceil(e[i+1])))
        if not page: lo=min(lo,1023); hi=min(max(hi,lo+1),1024)
        out.append((lo,hi))
    return out
part,parts=(int(sys.argv[1]),int(sys.argv[2])) if __name__=="__main__" else (0,1); os.makedirs("train",exist_ok=True)
N=2048; bl=(0.42-0.5*np.cos(2*np.pi*np.arange(N)/N)+0.08*np.cos(4*np.pi*np.arange(N)/N)).astype(np.float32); hn=(0.5-0.5*np.cos(2*np.pi*np.arange(N)/N)).astype(np.float32)
def spec(x,ends,w,scale,R):
    F=np.lib.stride_tricks.sliding_window_view(x,N)[ends-N]*w; m=abs(np.fft.rfft(F,axis=1))[:,:N//2]*scale; db=20*np.log10(np.maximum(m,1e-6))
    return np.clip(np.stack([db[:,lo:hi].max(1) for lo,hi in R],1),-100,0)
def feats(x):
    a=np.arange(3,len(x)//1024)*1024; l=np.arange(N,len(x),int(.0165*44100))
    q=lambda d:np.round((d+100)*2).astype(np.uint8)
    return dict(at_a=(a/44.1+2.5).astype(np.float32),a=q(spec(x*.8,a,bl,1/N,ranges(44100,True))),at_l=(l/44.1).astype(np.float32),l=q(spec(x,l,hn,4/N,ranges(44100,False))))
def get(u):
    for i in range(5):
        try: return urllib.request.urlopen(urllib.request.Request(u,headers={'User-Agent':'curl/8'}),timeout=20).read()
        except Exception as e: err=e; time.sleep(6*(i+1))
    raise err
def dec(raw,p):
    open(p,'wb').write(raw)
    r=lambda s:np.frombuffer(subprocess.run(['ffmpeg','-v','quiet','-i',p,'-ac','1','-ar',str(s),'-f','f32le','-'],capture_output=True).stdout,np.float32)
    return r(44100),r(22050)
if __name__=='__main__':
    from beat_this.inference import Audio2Beats
    A=Audio2Beats(checkpoint_path="final0",device="mps",dbn=False); names=open('artists.txt').read().strip().split(';')[part::parts]
    norm=lambda s:re.sub(r'[^a-z0-9]','',re.sub(r'\(.*|- .*|feat.*','',s.lower()))
    held={norm(l) for l in open('held-out.txt')} # songs that are kept for judging
    for nm in names:
        try: r=json.loads(get('https://itunes.apple.com/search?'+urllib.parse.urlencode({'term':nm,'entity':'song','limit':8,'country':'US'})))['results']
        except Exception as e: print(nm,'ERR',e,flush=True); continue
        k=0; seen=set()
        for x in r:
            t=norm(x.get('trackName','')); u=x.get('previewUrl')
            if k>=5 or not u or t in seen or any(t and (t in h or h.startswith(t) or (len(h)>4 and h.startswith(t[:12]))) for h in held if h): continue
            seen.add(t); p='train/%d'%x['trackId']
            if os.path.exists(p+'.npz'): k+=1; continue
            try:
                hi,lo=dec(get(u),'/private/tmp/col%d.m4a'%part); b,d=A(lo,22050); np.savez_compressed(p,beats=np.array(b)*1000,down=np.array(d)*1000,**feats(hi)); k+=1
            except Exception as e: print('  ',t,e,flush=True)
        print(nm,k,flush=True); time.sleep(2)
