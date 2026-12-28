import torch,sys
a,b=torch.load(sys.argv[1]),torch.load(sys.argv[2]); w=float(sys.argv[3]); torch.save({k:a[k]*(1-w)+b[k]*w for k in a},sys.argv[4])
