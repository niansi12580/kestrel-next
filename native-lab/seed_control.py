"""Optional isolated warm start. No junctions, hardlinks, game writes or shared writable files."""
import argparse
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import json,os,re,shutil
from stage import guard,real,hashfile,STABLE,layout

def seed(lab,daily,keys):
    a,_,_=layout(lab)
    guard(real(a,True) and real(daily,True) and not lab.is_relative_to(daily) and not daily.is_relative_to(lab),"overlapping folders")
    guard(hashfile(a/'bin/kestrel-next.exe')==hashfile(daily/'bin/kestrel-next.exe')==STABLE,'wrong control build')
    guard(not os.path.lexists(lab/'.ready') and not os.path.lexists(lab/'control-seed.json')
          and not list((a/'logs').glob("play-*.log")), "Only seed before opening the lab to the player")
    guard(shutil.disk_usage(lab).free>12*2**30,"free space")
    wanted=set(real(keys).read_text(encoding='ascii').splitlines())
    guard(0<len(wanted)<=150000 and all(re.fullmatch('[a-f0-9]{64}',s)for s in wanted),'bad control key list')
    counts={}
    for part,size,tag in [('shaders',62,b'VSH1'),('pipelines/blobs',30,b'VICBLOB1')]:
        src=real(daily/'cache'/part,True)
        dest=a/'cache'/part
        guard(dest.resolve()==dest,'cache must be local')
        dest.mkdir(parents=True,exist_ok=True)
        real(dest,True)
        def one(sub):
            names=0
            total=0
            skipped=0
            out=dest/sub.name
            guard(out.resolve()==out,'not an isolated cache shard')
            out.mkdir(exist_ok=True)
            real(out,True)
            real(sub,True)
            with os.scandir(sub)as files:
                for info in files:
                    if len(info.name)!=size or not re.fullmatch('[a-f0-9]+',info.name):continue
                    if part=='shaders' and sub.name+info.name not in wanted:continue
                    stat=info.stat(follow_symlinks=False)
                    guard(info.is_file(follow_symlinks=False) and not stat.st_file_attributes&0x400 and stat.st_size<32*2**20,'unexpected cache entry')
                    with open(info.path,'rb')as f:raw=f.read()
                    if not raw.startswith(tag) or (size==30 and int.from_bytes(raw[8:16],'little')!=len(raw)-32):
                        skipped+=1
                        continue
                    output=out/info.name
                    if os.path.lexists(output):
                        guard(real(output).stat().st_nlink==1 and output.read_bytes()==raw,'existing lab cache differs')
                    else:
                        with output.open('xb')as fd:fd.write(raw)
                    names+=1
                    total+=len(raw)
            return names,total,skipped
        shards=[p for p in src.iterdir()if re.fullmatch('[0-9a-f]{2}',p.name)]
        guard(shards, "Empty source cache; skip optional cache seeding")
        with ThreadPoolExecutor(max_workers=3) as pool:
            results=list(pool.map(one,shards))
        n,amount,left=(sum(d)for d in zip(*results))
        counts[part]=dict(copied=n,bytes=amount,invalid_skipped=left)
        print(part,counts[part],flush=True)
    with (lab/'control-seed.json').open('x',encoding='utf8')as f:json.dump(counts,f,indent=2)

if __name__=='__main__':
    p=argparse.ArgumentParser(description=__doc__)
    for key in ['lab','daily','keys']:p.add_argument('--'+key,type=Path,required=True)
    args=p.parse_args()
    seed(args.lab.absolute(),args.daily.absolute(),args.keys.absolute())
