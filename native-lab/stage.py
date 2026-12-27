"""Local, offline lab for a user's existing Kestrel installation. Never publish the resulting folder."""
import hashlib
import json
import os
from pathlib import Path, PurePosixPath
import re
import struct
import zipfile
import argparse

TAG="0.40.0-native.1"
VERSION="Kestrel-Next " + TAG
PIN="a6a4b33f99ba58eda7467aaa622dd51d660b4d271d8fcb090e0cf58507cca9d8"
STABLE="f310af87ad01c526f41eb014834efc8b2c2a8ca5362342987901c48473303cfe"
TID="7952987A"
HERE=Path(__file__).resolve().parent
def guard(ok, why):
    if not ok:raise RuntimeError(why)


def real(f, folder=False):
    guard(f.resolve()==f and (f.is_dir() if folder else f.is_file()) and not f.lstat().st_file_attributes & 0x400, f"Unexpected path: {f.name}")
    return f


def hashfile(p):
    real(p)
    with p.open('rb') as data:return hashlib.file_digest(data,'sha256').hexdigest()


def text(f):return real(f).read_text(encoding="utf-8-sig")


def name(n):
    p=PurePosixPath(n)
    guard(not p.is_absolute() and ".." not in p.parts and str(p)==n and "\\" not in n and ":" not in n,'unsafe file name')
    return n


def install(root,rel,raw):
    path=root/name(rel)
    guard(path.resolve()==path and path.is_relative_to(root),'unexpected link')
    path.parent.mkdir(parents=True,exist_ok=True)
    if os.path.lexists(path):
        real(path)
        guard(path.stat().st_nlink==1 and path.read_bytes()==raw,f"Existing file differs: {rel}")
    else:
        with path.open("xb")as f:f.write(raw)
    return path


def snapshot(daily):
    files=["game_dir.txt","controls.ini","bindings.ini",f"data/{TID}/settings.ini"]
    for group in ("saves","storage"):
        top=real(daily/f"data/{TID}"/group,True)
        for q,dirs,items in os.walk(top):
            for d in dirs:real(Path(q)/d,True)
            files.extend((Path(q)/t).relative_to(daily).as_posix()for t in items)
    files=sorted(files)
    return {n:hashfile(daily/name(n)) for n in files}


def layout(root):
    # We seed progress only once. A newer run may have changed the lab's copy.
    a=root/"A-Control"
    b=root/"B-Native"
    return a,b,b/"native"


def inventory(pack,listing):
    # Count shader-stage pairs, not just program IDs. A truncated final record is
    # not a successful read, even if it belonged to an interrupted cache update.
    length=real(pack).stat().st_size
    with pack.open("rb") as f:
        magic,n,pad=struct.unpack("<8sII",f.read(16))
        guard(magic==b"HUSTLER2" and 0<n<=200_000 and pad==0,"bad pack header")
        table=f.read(n*56);guard(len(table)==n*56,"short pack")
        programs=set()
        last=None
        for h,stage,form,unused,size,offset,_,bindings,reserved in struct.iter_unpack("<QBBHIQ24sII",table):
            key=(h,stage,form)
            guard(last is None or last<key,"duplicate or unordered shader variant")
            last=key
            guard(not unused and not reserved and stage<=4 and size>0 and 16+56*n<=offset<=length-size-bindings,"bad program range")
            if form==0:programs.add((h,stage))
    seen=set()
    table=real(listing).read_bytes()
    guard(table[:8]==b"VICPSOS1","unsupported pipeline inventory")
    pos,rows=8,0
    while pos<len(table):
        guard(pos+4<=len(table),"short length")
        count=struct.unpack_from("<I",table,pos)[0];pos+=4
        guard(1<count<=len(table)-pos and table[pos]*9+2<=count,"truncated or invalid pipeline")
        for i in range(table[pos]):
            stage,h=struct.unpack_from("<BQ",table,pos+1+9*i)
            seen.add((h,{0:1,1:2,5:3,7:4}.get(stage,-1)))
        rows+=1;pos+=count
    guard(rows>0 and len(seen)>0 and not seen-programs,f"Missing {len(seen-programs)} shader-stage pairs")
    return dict(pack_bytes=length,entries=n,standard=len(programs),additional=n-len(programs),pipeline_rows=rows,
                pairs_used=len(seen),missing=0,pack_sha256=hashfile(pack),list_sha256=hashfile(listing))


def seed(lab,daily,stable,profile,adapter):
    a,b,native=layout(lab)
    real(daily,True);real(native,True)
    guard(lab.resolve()==lab and daily.resolve()==daily and not lab.is_relative_to(daily) and not daily.is_relative_to(lab),"profiles overlap")
    guard(hashfile(stable)==PIN and hashfile(daily/"bin/kestrel-next.exe")==STABLE,"Kestrel-Next v0.30.2 required")
    guard(not os.path.lexists(daily/"bin/kestrel-next.update.exe"),"Finish the pending local update first")
    guard(not os.path.lexists(lab/".ready") and not os.path.lexists(lab/"profiles.json"),
          "Profiles already seeded; don't overwrite later progress.")
    game=real(Path(text(daily/'game_dir.txt').strip()),True)
    guard(not lab.is_relative_to(game) and not game.is_relative_to(lab),"game must be outside the lab")
    title=real(game/"game_scarlett_master.exe")
    snap=snapshot(daily)
    for which in (a,b):
        for item in ("data","cache","logs","temp"):
            child=which/item
            child.mkdir(parents=True,exist_ok=True);real(child,True)
        for k,h in snap.items():
            if k.endswith("/settings.ini"):continue
            written=install(which,k,(daily/k).read_bytes())
            guard(hashfile(written)==h and not written.samefile(daily/k),"independent profile copy failed")
    with zipfile.ZipFile(stable) as z:
        guard(len(z.infolist())==len(set(n.casefold()for n in z.namelist()))==288 and z.testzip() is None,"bad control")
        for it in z.infolist():
            name(it.filename)
            if it.filename!="controls.ini":install(a,it.filename,z.read(it))
            if it.filename.startswith(("bin/D3D12/","bin/fsr/","bin/dlss/","bin/streamline/")):
                install(native,it.filename[4:],z.read(it))
            if it.filename=="THIRD-PARTY-NOTICES.md":install(b,"SDK-NOTICES.md",z.read(it))
    guard(hashfile(a/"bin/kestrel-next.exe")==STABLE,"not the control binary")
    # Isolated control runs do not attempt a system-wide NVIDIA profile change.
    original=text(a/"start-kestrel-next.ps1")
    needle="if ($GpuVendor -eq 'nvidia' -and -not $DryRun) {"
    guard(original.count(needle)==1,"launcher changed")
    helper=original.replace(needle, "if ($false) { # Lab: don't modify the machine's driver profile.")
    # Explicit launch-only settings instead of rewriting a user's edited F10 INI.
    needle="foreach ($k in $envVars.Keys)"
    if needle not in helper:
        raise RuntimeError("cannot locate launcher environment block")
    overrides="""if ($env:KLAB_FG -notin @('off', '2x')) {throw 'Use a Kestrel Lab entry.'}
$envVars['KN_FRAME_GENERATION']=$env:KLAB_FG
$envVars['KN_FRAME_GENERATOR']='fsr'
$envVars['KN_UPSCALER']='fsr'
$envVars['KN_UPSCALER_SCALE']='0.58'
$envVars['KN_ADAPTIVE_LOD']='off'
$envVars['KN_ADAPTIVE_LOD_DISTANCE']='off'
$envVars['KN_ANTILAG2']='off'
$envVars['KN_FRAME_RATE']='uncap'
"""
    install(a,"lab-control.ps1",("\ufeff"+helper.replace(needle,overrides+needle)).encode("utf8"))
    # Pipeline descriptions are portable between the two renderers. Compiled
    # blobs, translated shaders and driver cache entries are NOT shared.
    pipeline_dir=daily/"cache/pipelines"
    listing=install(native,"render.pipelines",real(pipeline_dir/"created-pipelines.bin").read_bytes())
    inv=inventory(native/'render.pack',listing)
    for fn in ["created-shaders.bin","created-pipelines.bin","drawn-pipelines.txt","dispatched-pipelines.txt","quad-pipelines.txt"]:
        src=pipeline_dir/fn
        if src.exists():
            install(a,"cache/pipelines/"+fn,real(src).read_bytes())
    safer=daily/"cache/shaders/no-live-quads-learned.txt"
    if safer.is_file():install(a,"cache/shaders/"+safer.name,real(safer).read_bytes())
    profile_path=f"data/{TID}/settings.ini"
    config=text(daily/profile_path)
    t=dict(re.findall(r"^([a-z0-9_]+)\s*=\s*([^;\n]*?)\s*$",config,re.M))
    guard(all(t.get(k)==v for k,v in {"resolution":"3840x2160","upscaler":"fsr","upscaler_mode":"balanced","ray_tracing":"on"}.items()),
          "This preset needs the 2160p balanced RT-on source profile.")
    for key,v in [('adaptive_lod','off'),('frame_generation','off')]:
        config,qty=re.subn('(?m)^'+key+r'\s*=[^\n]*$',key+' = '+v,config)
        guard(qty==1,"unexpected settings: "+key)
    install(a,profile_path,config.encode("utf8"))
    lang=t.get("language","en")
    guard(lang in ("en","zh-CN","zh-TW","de","fr","pl","tr"),"language")
    native_ini="""; Kestrel Native Lab. Never points at the live profile.
[picture]
resolution = 3840x2160
frame_rate = unlimited
upscaler = fsr
upscaler_mode = balanced
motion_blur = off
frame_generation = off
frame_generator = fsr
reflex = off
first_person = off
"""
    install(b,profile_path,native_ini.encode("ascii"))
    install(b,'.kn-native-lab',(TAG+'\n').encode("ascii"))
    install(b,'input-profile.json',(json.dumps({"language":lang,"pack":profile,"adapter":adapter},ensure_ascii=False,indent=2)+'\n').encode('utf8'))
    guard(snap==snapshot(daily),"Source changed while seeding; discard lab snapshot")
    obj=dict(version=TAG,source="Kestrel-Next v0.30.2",control=STABLE,stable_zip=PIN,profile=profile,adapter=adapter,language=lang,
             game_sha=hashfile(title),game_bytes=title.stat().st_size,progress_count=sum('/saves/'in k or '/storage/'in k for k in snap),
             private_local_only=True,inventory=inv,initial=snap)
    install(lab,'profiles.json',(json.dumps(obj,indent=2)+'\n').encode('utf8'))
    print("Two isolated profiles;",obj["progress_count"],"progress files per profile.",inv)


if __name__=="__main__":
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("--lab",type=Path,required=True)
    p.add_argument("--daily",type=Path,required=True)
    p.add_argument("--stable",type=Path,required=True)
    p.add_argument("--profile",choices=["amd","amd-rdna2","nvidia"],required=True)
    p.add_argument("--adapter",required=True)
    args=p.parse_args()
    seed(args.lab.absolute(),args.daily.absolute(),args.stable.absolute(),args.profile,args.adapter)
