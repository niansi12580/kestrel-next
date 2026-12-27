"""Atomically install or restore a verified renderer inside an *idle* local lab."""
import argparse
from contextlib import contextmanager
from datetime import datetime
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
from stage import TAG, STABLE, guard, hashfile, install, layout, real, snapshot, text
from prepare_local import environment, platform, run


def digest(raw):
    return hashlib.sha256(raw).hexdigest()


def dump(obj):
    return (json.dumps(obj,ensure_ascii=False,indent=2)+"\n").encode("utf8")


def stopped():
    ps = Path(os.environ["SystemRoot"]) / "System32/WindowsPowerShell/v1.0/powershell.exe"
    cmd = ("if(Get-Process -Name Kestrel-Native,kestrel-next,game_scarlett_master,darner "
           "-ErrorAction SilentlyContinue){exit 1};exit 0")
    rc = subprocess.run([str(ps),"-NoProfile","-NonInteractive","-Command",cmd],
                        creationflags=subprocess.CREATE_NO_WINDOW,timeout=20)
    guard(rc.returncode==0,"Close the game normally first. Nothing was stopped.")


@contextmanager
def exclusive(lab):
    import msvcrt
    stopped()
    with real(lab/".running").open("r+b") as lock:
        msvcrt.locking(lock.fileno(),msvcrt.LK_NBLCK,1)
        try:
            stopped()
            yield
        finally:
            lock.seek(0)
            msvcrt.locking(lock.fileno(),msvcrt.LK_UNLCK,1)


def replace(path,old,new):
    guard(real(path).stat().st_nlink==1 and hashfile(path)==digest(old),"Unexpected edit: "+path.name)
    tmp=path.with_name(path.name+f".{os.getpid()}.new")
    with tmp.open("xb") as out:
        out.write(new)
        out.flush()
        os.fsync(out.fileno())
    guard(hashfile(tmp)==digest(new),"Temporary file mismatch")
    os.replace(tmp,path)


def update(lab,build,label,restore,flag):
    a,b,n=layout(lab)
    cfg=json.loads(real(lab/"profiles.json").read_bytes())
    guard(cfg["version"]==TAG and cfg["private_local_only"] and hashfile(a/"bin/kestrel-next.exe")==STABLE,
          "Not a local Kestrel lab")
    marker=real(lab/".ready")
    index=real(lab/"lab-files.json")
    seal=text(marker).strip()
    guard(hashfile(index)==seal,"Invalid seal")
    manifest=json.loads(index.read_bytes())
    pins=manifest["hashes"]
    for f,h in pins.items():
        guard((lab/f).resolve().is_relative_to(lab) and hashfile(lab/f)==h,"File drift: "+f)
    source=real(Path(text(b/"game_dir.txt").strip()),True)
    guard(hashfile(source/"game_scarlett_master.exe")==cfg["game_sha"], "Player files changed")
    for x in (a,b):
        for d in ["logs","data","cache","temp"]:
            real(x/d,True)
    before={x:snapshot(x) for x in (a,b)}
    stamp="B-Native/built-here.json"
    mod="B-Native/native/darner_native.dll"
    launcher="Run-Lab.ps1"
    backup=build/"hotfix"/label
    record=backup/"patch.json"
    req=json.loads(real(record).read_bytes()) if restore else None
    latency=launcher in req["original"] if restore else flag=="vendor-v1"
    files=[mod, stamp, "lab-files.json"]
    if latency:
        guard(launcher in pins and not os.path.lexists(a/"bin/kestrel-next.update.exe"),"Unexpected control or launcher")
        files.append(launcher)
    if (lab/"Run-A4.ps1").exists():
        files.append("Run-A4.ps1")
    files.append(".ready")
    old={f:real(lab/f).read_bytes() for f in files}
    if restore:
        guard(req["updated"]==seal,"Restore patches in reverse order")
        if "installed" in req:
            guard(req["installed"]=={f:digest(v) for f,v in old.items()},"Installed file changed")
        new={f:real(backup/"original"/f).read_bytes() for f in files}
        guard(req["original"]=={f:digest(v) for f,v in new.items()},"Backup mismatch")
    else:
        guard(not os.path.lexists(record),"Keep previous recovery point; choose a fresh label")
        module=real(build/"native-build"/platform/"release/darner_native.dll")
        raw=module.read_bytes()
        guard(raw!=old[mod] and b"KN_NATIVE_HUD" in raw and flag.encode("ascii") in raw,
              "Expected hotfix not present in new module")
        info=json.loads(old[stamp])
        guard(info["module"]==digest(old[mod]) and info["image"]==hashfile(n/"Kestrel-Native.exe") and info["local_only"],
              "Wrong base module")
        if latency:
            guard(info.get("backend_patch")=="shade1" and cfg["profile"]=="amd"
                  and info["pack"]==pins["B-Native/native/render.pack"]==cfg["inventory"]["pack_sha256"],
                  "Apply only on the tested AMD shade1 pair")
            guard(all(x in raw for x in (b"KN_NATIVE_LATENCY",b"KN_NATIVE_AL2_SAMPLE",b"AMD Anti-Lag 2",b"KN_NATIVE_EDGE")),
                  "Expected latency renderer with edge guard")
            lock=b"$env:DARNER_REFLEX='off'"
            conditional=b"if($Profile.profile -ne 'nvidia'){"+lock+b"}"
            guard(old[launcher].count(lock)==1 and conditional not in old[launcher],"Unexpected Reflex override")
            revised=old[launcher].replace(lock,conditional)
            guard(revised==real(Path(__file__).resolve().parent/launcher).read_bytes(),"Unexpected launcher delta")
        for f,content in old.items():
            install(backup,"original/"+f,content)
        info.update(module=digest(raw),backend_patch=label,previous_module=info["module"])
        new={mod:raw,stamp:dump(info)}
        if latency:new[launcher]=revised
        pins.update({f:digest(content) for f,content in new.items()})
        new["lab-files.json"]=dump(manifest)
        replacement=digest(new["lab-files.json"])
        if "Run-A4.ps1" in files:
            match=old["Run-A4.ps1"]
            guard(match.count(seal.encode())==1,"Unknown matched control launcher")
            new["Run-A4.ps1"]=match.replace(seal.encode(),replacement.encode())
        new[".ready"]=(replacement+"\n").encode("ascii")
        install(backup,"patch.json",dump(dict(updated=replacement,original={f:digest(v) for f,v in old.items()},
                                               installed={f:digest(v) for f,v in new.items()})))
    changed=[]
    try:
        if latency:stopped()
        for f in files:
            replace(lab/f,old[f],new[f])
            changed.append(f)
        guard(text(marker).strip()==hashfile(index),"New seal mismatch")
        guard(all(hashfile(lab/f)==digest(new[f]) for f in files),"Staged kit drift")
        for fg in ("2x","off"):
            log=build/"checks"/f"hotfix-{label}-{'restore' if restore else 'install'}-{fg}-{datetime.now():%H%M%S%f}.log"
            env=environment(b,source,cfg,"check")
            env.update(DARNER_CONSOLE="series-x",DARNER_FRAME_GENERATOR="fsr",DARNER_FRAME_GENERATION=fg,
                       DARNER_RESOLUTION="3840x2160",DARNER_UPSCALER="fsr",DARNER_UPSCALER_SCALE="balanced",
                       DARNER_MENU_RT="hardware",DARNER_PC_RENDER_RAYS="1")
            if latency:env.update(DARNER_REFLEX="off",DARNER_MNK="1",DARNER_PERF_OVERLAY="off")
            result=run(n/"Kestrel-Native.exe",[],env,log,timeout=90)
            guard("KN_NATIVE_CHECK" in result and "title_started=false" in result and "ready=true" in result
                  and "the game begins" not in result,"Non-play preflight failed")
            enabled="true" if fg=="2x" else "false"
            if latency:
                guard("KN_NATIVE_SHADE build=leaf-road-v1" in result and "KN_NATIVE_CAR build=chase-v2" in result
                      and f"KN_NATIVE_EDGE build=warp-v1 enabled={enabled}" in result
                      and f"KN_NATIVE_HUD policy=split-uhd-v1 enabled={enabled}" in result,"Missing road or HUD guard")
                guard(("KN_NATIVE_LATENCY build=vendor-v1 vendor=1002 control=antilag2 al2_available=true" in result)==(not restore)
                      and "title_started=true" not in result,"AMD preflight failed")
            if not restore:
                guard("policy=split-uhd-v1 enabled="+enabled in result,"Unexpected HUD selection")
                if flag in ("deck-v2","chase-v2","vendor-v1"):
                    guard("KN_NATIVE_UI build=deck-v2 caption=Kestrel-Next mini=eagle title_started=false" in result,
                          "Missing Kestrel window and UI")
                    expected = "chase-v1" if flag=="deck-v2" else "chase-v2"
                    guard(f"KN_NATIVE_CAR build={expected} program_count=8 title_started=false" in result,
                          "Missing vehicle shader set")
                    if flag in ("chase-v2","vendor-v1"):
                        guard("KN_NATIVE_I18N build=runtime-zh-v1 scope=renderer+tools+notices title_started=false" in result,
                              "Missing localized status layer")
        guard(all(before[x]==snapshot(x) for x in before),"Progress file mismatch")
    except BaseException:
        for f in reversed(changed):
            replace(lab/f,new[f],old[f])
        raise
    print("Verified",label,"restore" if restore else "installed",text(marker).strip(),
          "both profiles unchanged; no game entry")


if __name__=="__main__":
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("--lab",type=Path,required=True)
    p.add_argument("--build",type=Path,required=True)
    p.add_argument("--label",required=True)
    p.add_argument("--flag",default="split-uhd-v1")
    p.add_argument("--restore",action="store_true")
    args=p.parse_args()
    guard(re.fullmatch("[a-zA-Z0-9_-]{1,56}",args.label),"Unexpected label")
    lab,build=real(args.lab.absolute(),True),real(args.build.absolute(),True)
    guard(not lab.is_relative_to(build) and not build.is_relative_to(lab),"Overlapping folders")
    with exclusive(lab):
        update(lab,build,args.label,args.restore,args.flag)
