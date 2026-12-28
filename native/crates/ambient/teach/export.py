import sys,torch,numpy as np
s=torch.load(sys.argv[1],map_location='cpu'); o=open(sys.argv[2],'wb')
def w(x):
    x=x.numpy(); k=np.float32(abs(x).max()/32767); o.write(k.tobytes()); o.write(np.round(x/k).astype('<i2').tobytes())
w(s['i.weight']);w(s['i.bias'])
for l in(0,1):
    for n in('weight_ih','weight_hh','bias_ih','bias_hh'): w(s['g.%s_l%d'%(n,l)])
w(s['o.weight'][:3]);w(s['o.bias'][:3])
