"""Create an isolated, one-program candidate from two locally built packs."""
from pathlib import Path
import argparse, hashlib, json, mmap, os, shutil, struct
from stage import guard,real,name,text,layout,TAG,TID,hashfile,inventory
from hotfix import dump,exclusive
from kn_shade import RESOLVE

ENTRY=struct.Struct("<QBBHIQ24sII")
KEY=int(RESOLVE,16),3,0


def entries(m):
    sig,n,pad=struct.unpack_from("<8sII",m)
    guard(sig==b'HUSTLER2' and not pad and 0<n<=200000,"invalid pack")
    head=16+n*ENTRY.size
    rows=list(ENTRY.iter_unpack(m[16:head]))
    result={r[:3]:r for r in rows}
    guard(len(result)==n and list(result)==sorted(result) and KEY in result,"invalid index")
    end=head
    for r in sorted(rows,key=lambda e:e[5]):
        guard(not r[3] and not r[8] and r[4]>0 and end<=r[5]<=len(m)-r[4]-r[7],"invalid range")
        end=r[5]+r[7]+r[4]
    return result


def data(m,r):
    start=r[5]+r[7]
    return m[r[5]:start],m[start:start+r[4]]


def compare(old,new,output=None):
    with real(old).open("rb") as f,real(new).open("rb") as g, \
         mmap.mmap(f.fileno(),0,access=mmap.ACCESS_READ) as a, \
         mmap.mmap(g.fileno(),0,access=mmap.ACCESS_READ) as b:
        before,after=entries(a),entries(b)
        guard(before.keys()==after.keys(),"identity drift")
        diff=[]
        for k,r in before.items():
            t=after[k]
            bind,bytecode=data(a,r)
            other,fresh=data(b,t)
            guard(bind==other,"binding drift")
            if bytecode!=fresh or r[6]!=t[6]:
                guard(k==KEY or (output and k[1:]==(4,2)),"unexpected change")
                diff.append(k)
        prior,chosen=before[KEY],after[KEY]
        original=data(a,prior)[1]
        bind,dx=data(b,chosen)
        guard(KEY in diff and prior[6]!=chosen[6] and dx[:4]==b"DXBC" and dx[4:20]!=original[4:20],"PSO key not refreshed")
        if output:
            # Joined mesh keys can be assigned to different pairs across builds.
            # Copy just the newly validated compute record including its own digest.
            # All other program data and metadata stay as in the installed build.
            delta=chosen[4]-prior[4]
            def span(out,start,end):
                for at in range(start,end,4<<20):
                    out.write(a[at:min(at+(4<<20),end)])
            guard(output.resolve()==output,"bad destination")
            with output.open("xb") as out:
                out.write(a[:16])
                for k,r in before.items():
                    record=list(chosen if k==KEY else r)
                    record[5]=r[5]+(delta if r[5]>prior[5] else 0)
                    out.write(ENTRY.pack(*record))
                span(out,16+len(before)*ENTRY.size,prior[5])
                out.write(bind+dx)
                span(out,prior[5]+prior[7]+prior[4],len(a))
                out.flush()
                os.fsync(out.fileno())
        return dict(checked=len(after),program=RESOLVE,binding_changes=0,
                    unrelated_joined_changes=len(diff)-1,previous_size=len(original),size=len(dx),
                    code_sha256=hashlib.sha256(dx).hexdigest())


def copy(src,dst):
    guard(not os.path.lexists(dst) and dst.resolve()==dst,"bad destination")
    dst.parent.mkdir(parents=True,exist_ok=True)
    shutil.copy2(real(src),dst)
    guard(real(dst).stat().st_nlink==1 and hashfile(src)==hashfile(dst),"copy mismatch")


def stage(lab,build,temp):
    _,b,n=layout(lab)
    root=temp/"test"
    control,p,q=layout(root)
    guard(not os.path.lexists(root) and root.resolve()==root and temp.parent==build/"tmp"
          and not lab.is_relative_to(temp) and not temp.is_relative_to(lab),"use a fresh build subfolder")
    profile=json.loads(real(lab/"profiles.json").read_bytes())
    stamp=json.loads(real(b/"built-here.json").read_bytes())
    guard(profile["version"]==TAG and profile["private_local_only"] and profile["profile"]=="amd"
          and stamp["local_only"] and stamp["backend_patch"]=="rear2","unexpected base")
    guard(hashfile(lab/"lab-files.json")==text(lab/".ready").strip(),"lab seal changed")
    pins=json.loads(real(lab/"lab-files.json").read_bytes())["hashes"]
    for f,k in pins.items():
        guard(hashfile(lab/name(f))==k,"file drift: "+f)
    old=n/"render.pack"
    raw=layout(temp)[2]/"render.pack"
    guard(stamp["pack"]==profile["inventory"]["pack_sha256"]==hashfile(old),"base pack mismatch")
    guard(shutil.disk_usage(build).free>12*2**30,"insufficient build space")
    for folder in [control,q,p/"cache"/"pipelines"/"pc",p/"temp",p/"logs",
                   p/"data"/TID/"saves",p/"data"/TID/"storage"]:
        folder.mkdir(parents=True)
    base=compare(old,raw,q/"render.pack")
    bins=list(build.glob("pack-build/x86_64-pc-windows-msvc/release/build/darner-pack-*/out/"+RESOLVE+".compute.dxil"))
    guard(any(hashfile(x)==base["code_sha256"] for x in bins),"unexpected compute binary")
    focused=compare(old,q/"render.pack")
    guard(focused["code_sha256"]==base["code_sha256"],"wrong program")
    for f in pins:
        if f.startswith("B-Native/native/") and f!="B-Native/native/render.pack":
            copy(lab/f,root/f)
    for f in [".kn-native-lab","controls.ini","bindings.ini","game_dir.txt",f"data/{TID}/settings.ini"]:
        copy(b/f,p/f)
    # No saves or ready receipts. Bytecode-sensitive keys will select the changed PSO.
    pc=b/"cache"/"pipelines"/"pc"
    for f in [pc/"pipelines.bin",pc/"pipelines.list",pc/"created.bin",pc/"drawn.bin",*pc.glob("finished-*.bin")]:
        copy(f,p/"cache"/"pipelines"/"pc"/f.name)
    inv=inventory(q/"render.pack",q/"render.pipelines")
    guard(all(inv[k]==v for k,v in profile["inventory"].items() if k not in ("pack_sha256","pack_bytes")),"package scope changed")
    stamp["pack"]=inv["pack_sha256"]
    profile["inventory"]=inv
    (p/"built-here.json").write_bytes(dump(stamp))
    (root/"profiles.json").write_bytes(dump(profile))
    (temp/"pack-selection.json").write_bytes(dump(dict(raw=base,final=focused,inventory=inv,old=hashfile(old))))
    print("Verified",base,focused,inv["pack_sha256"])


if __name__=="__main__":
    parser=argparse.ArgumentParser(description=__doc__)
    for k in ("lab","build","temp"):parser.add_argument("--"+k,type=Path,required=True)
    args=parser.parse_args()
    paths=[real(p.absolute(),True) for p in (args.lab,args.build,args.temp)]
    with exclusive(paths[0]):stage(*paths)
