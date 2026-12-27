"""Stage a private local-only Native test directory. Not a release packager.

Run from native-lab: python -B -m port.local ... . Only the previously
verified Native lab and a pinned classic ZIP are read. Existing profiles
are never recycled or overwritten. No game process is started here.
"""
from __future__ import annotations

import argparse
import json
import os
import shutil
from pathlib import Path
from zipfile import ZipFile

from hotfix import dump, exclusive, stopped
from shade_install import verified
from shade_pack import copy
from stage import PIN, TID, guard, hashfile, install, inventory, name, real, snapshot, text
from .migrate import HERE

VERSION="0.40.0-native.2"
TARGET="x86_64-pc-windows-msvc"
LAUNCH={
    "00-Check.cmd": ("Check","Story","2x","depth"),
    "01-Story-FSR2x.cmd": ("Play","Story","2x","depth"),
    "02-OpenXR.cmd": ("Play","VR","off","depth"),
    "03-Story-NoFG.cmd": ("Play","Story","off","depth"),
    "04-OpenXR-Hybrid.cmd": ("Play","VR","off","hybrid"),
}
RUNTIME={
    "native/openxr_loader.dll":"bin/openxr_loader.dll",
    **{p:p for p in ("THIRD-PARTY-NOTICES.md","LICENSE",
        "story-tools/ViceHook.dll","story-tools/ViceHook.ini","story-tools/NOTICE.md",
        "story-tools/LICENSE","licenses/vicehook/NOTICE.md","licenses/vicehook/LICENSE",
        "licenses/vicehook/data/LICENSE-nativedb")}
}
PACK="c68b36a5382fa8275ffa49c56b099adf34036dce8e9f614f65eec7be058af7c3"


def launcher(mode,profile,fg,stereo):
    def command(p,f):
        return (r'"%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe"'
                r' -NoLogo -NoProfile -NonInteractive -ExecutionPolicy Bypass -File "%~dp0Run-Parity.ps1"'
                f" -Mode {mode} -Profile {p} -FG {f} -Stereo {stereo} %dry%")
    lines=["@echo off","setlocal","chcp 65001 >nul",'cd /d "%~dp0" || exit /b 1',
           'set "dry="','if /i "%~1"=="-DryRun" set "dry=-DryRun"',
           'if not "%~1"=="" if not defined dry exit /b 2','if not "%~2"=="" exit /b 2',
           command(profile,fg)]
    if mode=="Check":
        lines+=["if errorlevel 1 goto finish",command("VR","off")]
    lines += [":finish",'set "rc=%errorlevel%"']
    if mode=="Check":
        lines.append("if not defined dry pause")
    else:
        lines.append('if not "%rc%"=="0" if not defined dry pause')
    lines.append("exit /b %rc%")
    return ("\r\n".join(lines)+"\r\n").encode("ascii")


def public_source(lab):
    receipt,cfg,build=verified(lab)
    side=lab/"B-Native"
    guard(cfg["inventory"]["pack_sha256"]==PACK,"Use the approved local render pack")
    guard(hashfile(real(Path(text(side/"game_dir.txt").strip()),True)/"game_scarlett_master.exe")==cfg["game_sha"],"Title changed")
    base=snapshot(side)
    for n in ("menu_style.ini","dlss5.ini"):
        r=f"data/{TID}/{n}"
        if (side/r).exists():
            base[r]=hashfile(side/r)
    return receipt,cfg,build,base


def user_files(root:Path):
    # Only player-editable files, not the cache or test reports.
    found={}
    for folder,prefix in [("data",""),("vr-data","vr-profile/")]:
        for n in ("controls.ini","bindings.ini"):
            found[prefix+n]=hashfile(root/(prefix+n))
        for f in real(root/folder,True).rglob("*"):
            if f.is_dir():
                real(f,True)
            else:
                found[f.relative_to(root).as_posix()]=hashfile(f)
    return found


def stage(lab:Path,build:Path,stable:Path,output:Path):
    # Refuse aliases to any source or an existing profile. Keep the work in
    # the private build tree until both launchers pass a no-play preflight.
    for path in (lab,build):
        real(path,True)
    guard(output.parent==real(build/"tmp",True) and output.name.startswith("kit-")
          and output.resolve()==output and not os.path.lexists(output),"Choose a fresh build/tmp/kit-*")
    guard(hashfile(stable)==PIN,"Expected the signed-off v0.30.2 archive")
    guard(shutil.disk_usage(build).free>6*1024**3,"not enough disk space")
    libs=real(build/"native-build"/TARGET/"release/darner_native.dll")
    manifest=json.loads(real(build/"overlay-manifest.json").read_bytes())
    guard("native/crates/darner-pc/src/render/vr.rs" in manifest["changes"],"Not a parity build")
    guard(not any("xr_mock" in k or "offscreen.rs" in k for k in manifest["changes"]),"use the non-test build")
    with exclusive(lab):
        source,cfg,prev,before=public_source(lab)
        side=lab/"B-Native"
        output.mkdir()
        for n in ["logs","temp","cache","vr-profile","save-backups"]:
            (output/n).mkdir()
        fixed={}
        def frozen(key):
            fixed[name(key)]=hashfile(output/key)
        for rel,h in source["hashes"].items():
            if not rel.startswith("B-Native/native/"):
                continue
            p=name(rel.removeprefix("B-Native/"))
            if p=="native/darner_native.dll":
                continue
            copy(lab/name(rel),output/p)
            frozen(p)
            guard(h==fixed[p],"changed runtime: "+p)
        copy(libs,output/"native/darner_native.dll")
        frozen("native/darner_native.dll")
        guard(fixed["native/darner_native.dll"]!=prev["module"],"missing new backend")
        inventory_local=inventory(output/"native/render.pack",output/"native/render.pipelines")
        guard(inventory_local==cfg["inventory"],"pipeline inventory mismatch")
        # Copy the small portable PSO directory only. No private streamed
        # asset cache, executable cache, game folder or inherited logs.
        src=real(side/"cache/pipelines/pc",True)
        for p in src.iterdir():
            if p.suffix in (".bin",".list"):
                copy(p,output/"cache/pipelines/pc"/p.name)
        with ZipFile(stable) as z:
            for key,origin in RUNTIME.items():
                install(output,key,z.read(origin))
                frozen(key)
        for key in ["game_dir.txt","SDK-NOTICES.md"]:
            copy(side/key,output/key)
            frozen(key)
        install(output,".kn-native-lab",(VERSION+"\r\n").encode())
        frozen(".kn-native-lab")
        for key,h in before.items():
            if key=="game_dir.txt":
                continue
            for dest in (key,"vr-"+key if key.startswith("data/") else "vr-profile/"+key):
                copy(side/name(key),output/name(dest))
                guard(hashfile(output/dest)==h,"incorrect profile copy")
                guard(not os.path.samefile(side/key,output/dest),"a profile may not share a file")
        for data in ("data","vr-data"):
            for key in ("saves","storage"):
                (output/data/TID/key).mkdir(exist_ok=True)
        for n,args in LAUNCH.items():
            install(output,n,launcher(*args))
            frozen(n)
        for n in ("Run-Parity.ps1","README.zh-CN.md"):
            install(output,n,read_bytes(HERE/n))
            frozen(n)
        guard(before==public_source(lab)[3],"profile changed during copy")
        seed=user_files(output)
        install(output,".running",b"")
        spec=dict(version=VERSION,private_local_only=True,revision=manifest["revision"],
                  profile=cfg["profile"],language=cfg.get("language") or "en",
                  inventory=inventory_local,game_sha=cfg["game_sha"],hashes=fixed,
                  seed=seed,source_profile=before,initial_native_module=prev["module"])
        meta=install(output,"kit.json",dump(spec))
        install(output,".ready",(hashfile(meta)+"\n").encode())
        print(f"Local-only {VERSION}: {len(seed)} independent profile files; {len(fixed)} pinned inputs")
        print("PSO inventory",inventory_local["pipeline_rows"],"missing",inventory_local["missing"])


def read_bytes(path):
    return real(path).read_bytes()


def verify(lab,kit,check_seed=True):
    stopped()
    real(kit,True)
    spec=json.loads(real(kit/"kit.json").read_bytes())
    guard(spec["version"]==VERSION and spec["private_local_only"] and
          text(kit/".ready").strip()==hashfile(kit/"kit.json"),"mixed versions")
    for n,h in spec["hashes"].items():
        guard(hashfile(kit/name(n))==h,"changed "+n)
    guard(spec["inventory"]["pack_sha256"]==PACK,"unknown pack")
    if check_seed:
        guard(user_files(kit)==spec["seed"],"profile changed during non-play checks")
        guard(spec["source_profile"]==public_source(lab)[3],"source profile changed")
        guard(not any((kit/"save-backups").iterdir()),"unexpected backup before play")
    print("PASS sealed private kit; verified files:",len(spec["hashes"]),"unchanged player files:",len(spec["seed"]) if check_seed else "not compared")


def main():
    p=argparse.ArgumentParser()
    p.add_argument("mode",choices=["stage","verify"])
    for n in ("lab","kit"):
        p.add_argument(n,type=Path)
    p.add_argument("--build",type=Path)
    p.add_argument("--stable",type=Path)
    args=p.parse_args()
    if args.mode=="stage":
        guard(args.build is not None and args.stable is not None,"supply --stable and --build")
        stage(args.lab,args.build,args.stable,args.kit)
    else:
        verify(args.lab,args.kit)

if __name__=="__main__":
    main()
