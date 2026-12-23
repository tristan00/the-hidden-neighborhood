import numpy as np


def curve(xs,ys,x):
    xs,ys=np.asarray(xs,float),np.asarray(ys,float)
    h=np.diff(xs)
    d=np.diff(ys)/h
    m=np.zeros_like(xs)
    same=d[1:]*d[:-1]>0
    a,b=2*h[1:]+h[:-1],h[1:]+2*h[:-1]
    m[1:-1][same]=((a+b)[same])/(a[same]/d[:-1][same]+b[same]/d[1:][same])
    m[0],m[-1]=d[0],d[-1]
    x=np.clip(x,xs[0],xs[-1])
    i=np.clip(np.searchsorted(xs,x,side='right')-1,0,len(h)-1)
    t=(x-xs[i])/h[i]
    return ((1+2*t)*(1-t)**2)*ys[i]+t*(1-t)**2*h[i]*m[i]+t*t*(3-2*t)*ys[i+1]+t*t*(t-1)*h[i]*m[i+1]
