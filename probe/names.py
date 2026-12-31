import mmap,re,glob,sys,multiprocessing as mp
def f(p):
    s=set()
    try:
        with open(p,'rb') as h:
            m=mmap.mmap(h.fileno(),0,access=mmap.ACCESS_READ)
            for lit in (b'GlassDiffusion',b'NSGlass',b'LiquidGlass',b'lassTint',b'lassOpac',b'lassTransp',b'glassDiffusion',b'GlassPref',b'GlassSett',b'GlassAppear'):
                i=m.find(lit)
                while i>=0:
                    a=i
                    while a>0 and 32<=m[a-1]<127 and i-a<120: a-=1
                    e=i
                    while e<len(m) and 32<=m[e]<127 and e-i<160: e+=1
                    s.add(m[a:e].decode()); i=m.find(lit,e)
    except Exception as x: s.add(p+' '+repr(x))
    return s
if __name__=='__main__':
    ps=[p for p in glob.glob('/System/Volumes/Preboot/Cryptexes/OS/System/Library/dyld/dyld_shared_cache_arm64e*') if not p.endswith(('.map','.atlas','.symbols'))]
    with mp.Pool(4) as pool: r=set().union(*pool.map(f,ps))
    open(sys.argv[1],'w').write('\n'.join(sorted(r)))
