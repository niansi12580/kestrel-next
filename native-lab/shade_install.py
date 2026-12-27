"""Local Native Lab: install an isolated, preheated pack + renderer pair, or restore the previous pair."""
import argparse
from datetime import datetime
import json
import os
from pathlib import Path
import re
import shutil

from hotfix import digest, dump, exclusive, replace, stopped
from prepare_local import environment, run, platform
from shade_pack import compare, copy
from stage import TAG, STABLE, guard, hashfile, real, layout, text, name, snapshot, inventory

IMAGE="B-Native/native/Kestrel-Native.exe"
DLL="B-Native/native/darner_native.dll"
PACK="B-Native/native/render.pack"
STAMP="B-Native/built-here.json"
PROFILE="profiles.json"
SEAL="lab-files.json"
SIDE="Run-A4.ps1"
FILES=[PACK,DLL,STAMP,PROFILE,SEAL,SIDE,".ready"]


def read(p):
    return json.loads(real(p).read_bytes())


def run_no_play(lab,build,tag,kind,fg,new,require=True):
    a,b,n=layout(lab)
    profile=read(lab/PROFILE)
    source=real(Path(text(b/"game_dir.txt").strip()),True)
    guard(kind in ("check","prepare") and fg in ("2x","off"),"non-play only")
    guard(hashfile(source/"game_scarlett_master.exe")==profile["game_sha"],"title mismatch")
    stopped()
    log=build/"checks"/(tag+f"-{kind}-{fg}-{datetime.now():%Y%m%d-%H%M%S%f}.log")
    env=environment(b,source,profile,kind)
    env.update(DARNER_CONSOLE="series-x",DARNER_FRAME_GENERATOR="fsr",DARNER_FRAME_GENERATION=fg,
               DARNER_RESOLUTION="3840x2160",DARNER_UPSCALER="fsr",DARNER_UPSCALER_SCALE="balanced",
               DARNER_MENU_RT="hardware",DARNER_PC_RENDER_RAYS="1",DARNER_FRAME_RATE="1000",
               DARNER_DISPLAY_MODE="borderless",DARNER_PERF_OVERLAY="off",DARNER_REFLEX="off")
    guard(env["KN_NATIVE_LAB"]==kind,"mode drift")
    result=run(n/"Kestrel-Native.exe",[],env,log,timeout=5400 if kind=="prepare" else 120)
    checks=[line for line in result.splitlines() if "KN_NATIVE_CHECK " in line]
    guard("the game begins" not in result and "title_started=true" not in result
          and len(checks)==1 and "mode=preflight title_started=false" in checks[0]
          and "vendor=1002 device=744c pack=amd programs=37773 pipelines=99254" in checks[0]
          and "adapter="+profile["adapter"] in checks[0],
          "Non-play check failed")
    if kind=="prepare":
        guard("KN_NATIVE_PREPARED ready=true" in result and "every pipeline is compiled" in result,
              "pipeline compilation not confirmed")
    else:
        yes="true" if fg=="2x" else "false"
        guard("KN_NATIVE_HUD policy=split-uhd-v1 enabled="+yes in result,"HUD mismatch")
        guard("KN_NATIVE_CAR build=chase-v2" in result and "KN_NATIVE_I18N build=runtime-zh-v1" in result,
              "native regression")
        if new:
            guard("KN_NATIVE_SHADE build=leaf-road-v1 shader=34fb51b8a0312e82 title_started=false" in result,
                  "wrong shader revision")
            guard(f"KN_NATIVE_EDGE build=warp-v1 enabled={yes} title_started=false" in result,"edge mismatch")
        else:
            guard("KN_NATIVE_SHADE build=leaf-road-v1" not in result,"unexpected lighting revision")
        ready=" ready=true " in checks[0]
        guard(not require or ready,"driver cache not primed")
        return ready


def warm(lab,build,tag,new):
    if not run_no_play(lab,build,tag,"check","off",new,False):
        run_no_play(lab,build,tag,"prepare","off",new)
    for fg in ("2x","off"):
        run_no_play(lab,build,tag,"check",fg,new)


def verified(lab):
    a,b,n=layout(lab)
    for side in (a,b):
        for sub in ("data","logs","cache","temp"):real(side/sub,True)
    guard(hashfile(a/"bin/kestrel-next.exe")==STABLE,"control changed")
    guard(not os.path.lexists(a/"bin/kestrel-next.update.exe"),"control update pending")
    seal=hashfile(lab/SEAL)
    guard(text(lab/".ready").strip()==seal and (lab/SIDE).read_bytes().count(seal.encode())==1,"missing or invalid kit seal")
    data=read(lab/SEAL)
    for key,h in data["hashes"].items():
        guard(hashfile(lab/name(key))==h,"pinned file changed: "+key)
    cfg,st=read(lab/PROFILE),read(lab/STAMP)
    guard(cfg["version"]==TAG and cfg["private_local_only"] and st["local_only"] and cfg["profile"]=="amd",
          "not the AMD lab")
    guard(cfg["inventory"]["pack_sha256"]==st["pack"]==hashfile(lab/PACK)
          and st["module"]==hashfile(lab/DLL) and st["image"]==hashfile(lab/IMAGE),"invalid build receipt")
    return data,cfg,st


def guards(lab,build,temp,label):
    guard(re.fullmatch('[a-zA-Z0-9_-]{1,36}',label),"bad label")
    guard(not lab.is_relative_to(build) and not build.is_relative_to(lab)
          and temp.parent==build/"tmp" and temp.resolve()==temp,"bad roots")
    candidate=real(temp/"test",True)
    guard(shutil.disk_usage(lab).free>12*2**30,"low build space")
    guard(not os.path.lexists(candidate/".ready"),"unexpected ready marker in test copy")
    return candidate


def stage_check(lab,build,temp,label):
    candidate=guards(lab,build,temp,label)
    data,cfg,st=verified(lab)
    picked=read(temp/"pack-selection.json")
    guard(st["backend_patch"]=="rear2" and st["pack"]==picked["old"],"unexpected kit generation")
    guard(hashfile(candidate/IMAGE)==st["image"],"wrong candidate executable")
    guard(read(candidate/PROFILE)==dict(cfg,inventory=picked["inventory"]),"candidate profile drift")
    guard(compare(lab/PACK,candidate/PACK)==picked["final"],"not the focused pack")
    guard(inventory(candidate/PACK,candidate/"B-Native/native/render.pipelines")==picked["inventory"],"trial inventory drift")
    release=real(build/"native-build"/platform/"release"/"darner_native.dll")
    old=read(candidate/STAMP)
    raw=release.read_bytes()
    guard(b'KN_NATIVE_SHADE' in raw and b'KN_NATIVE_EDGE' in raw and b'KN_NATIVE_CAR_SAMPLE' in raw
          and b'edge_changes=' in raw and digest(raw)!=st["module"],"wrong candidate renderer")
    for key,h in data["hashes"].items():
        if key.startswith("B-Native/native/") and key not in (DLL,PACK):
            guard(hashfile(candidate/key)==h,"isolated SDK drift")
    guard(hashfile(candidate/DLL)==old["module"] and old["module"] in (st["module"],digest(raw)),"unexpected stage DLL")
    if old["module"]!=digest(raw):
        replace(candidate/DLL,(candidate/DLL).read_bytes(),raw)
        old.update(module=digest(raw),previous_module=st["module"],backend_patch=label)
        replace(candidate/STAMP,(candidate/STAMP).read_bytes(),dump(old))
    guard(old["pack"]==hashfile(candidate/PACK),"pack changed")
    before=snapshot(candidate/"B-Native")
    warm(candidate,build,label+"-isolated",True)
    guard(snapshot(candidate/"B-Native")==before,"test data changed")
    receipt=temp/("passed-"+label+".json")
    body=dump({"module":digest(raw),"pack":hashfile(candidate/PACK),"original":hashfile(lab/SEAL),
               "base":st["module"],"image":st["image"],"tested":["2x","off"]})
    if receipt.exists():guard(real(receipt).read_bytes()==body,"stale test receipt")
    else:
        with receipt.open("xb") as out:out.write(body)
    print("Isolated approval", label, digest(raw))


def replace_from(target,src,old_hash,new_hash):
    guard(real(target).stat().st_nlink==1 and hashfile(target)==old_hash,"file changed: "+target.name)
    temp=target.with_name(target.name+f".kn-{os.getpid()}-new")
    copy(src,temp)
    guard(hashfile(temp)==new_hash and hashfile(target)==old_hash,"copy or original drift")
    os.replace(temp,target)


def transition(lab,build,record,forward,before,after,newer,token):
    changed=[]
    ancestry={side:snapshot(lab/side) for side in ("A-Control","B-Native")}
    try:
        stopped()
        for k in FILES:
            replace_from(lab/k,forward[k],before[k],after[k])
            changed.append(k)
        verified(lab)
        warm(lab,build,token,newer)
        guard(all(hashfile(lab/k)==v for k,v in after.items()),"files changed during warmup")
        guard(all(snapshot(lab/k)==v for k,v in ancestry.items()),"profile changed")
    except BaseException:
        for k in reversed(changed):
            replace_from(lab/k,record/k,after[k],before[k])
        verified(lab)
        # Ready receipts are path/mtime specific. Always let the renderer reissue
        # a valid one instead of fabricating a warm marker.
        if changed:
            warm(lab,build,token+"-reverted",not newer)
        raise


def apply(lab,build,temp,label,undo):
    data,cfg,st=verified(lab)
    backup=build/"hotfix"/label
    previous=backup/"original"
    patch=backup/"receipt.json"
    before={k:hashfile(lab/k) for k in FILES}
    if undo:
        ticket=read(patch)
        guard(before==ticket["installed"] and st["backend_patch"]==label,"restore in reverse order")
        guard(all(hashfile(previous/k)==v for k,v in ticket["original"].items()),"invalid restore point")
        rollback=backup/("undo-"+datetime.now().strftime("%Y%m%d-%H%M%S%f"))
        for k in FILES:copy(lab/k,rollback/k)
        transition(lab,build,rollback,{k:previous/k for k in FILES},before,ticket["original"],False,label+"-restore")
        print("Restored previous pack and module", label)
        return
    candidate=guards(lab,build,temp,label)
    ticket=read(temp/("passed-"+label+".json"))
    guard(ticket==dict(module=hashfile(candidate/DLL),pack=hashfile(candidate/PACK),original=before[SEAL],
                       base=before[DLL],image=hashfile(lab/IMAGE),tested=["2x","off"]),"unverified candidate")
    guard(st["backend_patch"]=="rear2" and st["pack"]==before[PACK],"unexpected base pair")
    chosen=read(temp/"pack-selection.json")
    guard(chosen["inventory"]["pack_sha256"]==ticket["pack"] and chosen["old"]==before[PACK],"wrong selection")
    guard(compare(lab/PACK,candidate/PACK)==chosen["final"],"pack drift")
    guard(not os.path.lexists(backup),"preserve the previous recovery point")
    for k in FILES:copy(lab/k,previous/k)
    guard(before=={k:hashfile(previous/k) for k in FILES},"backup mismatch")
    st.update(previous_module=before[DLL],previous_pack=before[PACK],module=ticket["module"],
              pack=ticket["pack"],backend_patch=label)
    cfg["inventory"]=chosen["inventory"]
    blobs={STAMP:dump(st),PROFILE:dump(cfg)}
    data["hashes"].update({k:digest(v) for k,v in blobs.items()})
    data["hashes"].update({PACK:ticket["pack"],DLL:ticket["module"]})
    blobs[SEAL]=dump(data)
    seal=digest(blobs[SEAL])
    blobs[SIDE]=(lab/SIDE).read_bytes().replace(before[SEAL].encode(),seal.encode())
    blobs[".ready"]=(seal+"\n").encode("ascii")
    forward={PACK:candidate/PACK,DLL:candidate/DLL}
    for k,raw in blobs.items():
        f=backup/"manifests"/k
        f.parent.mkdir(parents=True,exist_ok=True)
        with f.open("xb") as out:out.write(raw)
        forward[k]=f
    after={k:hashfile(forward[k]) for k in FILES}
    guard(after[SEAL]==seal and after[DLL]==ticket["module"] and after[PACK]==ticket["pack"],"stage changed")
    with patch.open("xb") as out:
        out.write(dump({"original":before,"installed":after,"label":label}))
        out.flush()
        os.fsync(out.fileno())
    transition(lab,build,previous,forward,before,after,True,label+"-live")
    print("Verified pack and module at both Native launch paths",label,seal)


def main():
    p=argparse.ArgumentParser(description=__doc__)
    for k in ("lab","build","temp"):p.add_argument("--"+k,type=Path,required=True)
    p.add_argument("--label",required=True)
    p.add_argument("mode",choices=["stage","install","restore"])
    args=p.parse_args()
    guard(re.fullmatch("[a-zA-Z0-9_-]{1,36}",args.label),"bad label")
    lab,build=[real(x.absolute(),True) for x in (args.lab,args.build)]
    temp=args.temp.absolute()
    guard(not lab.is_relative_to(build) and not build.is_relative_to(lab),"overlapping folders")
    with exclusive(lab):
        if args.mode=="stage":stage_check(lab,build,temp,args.label)
        else:apply(lab,build,temp,args.label,args.mode=="restore")


if __name__=="__main__":main()
