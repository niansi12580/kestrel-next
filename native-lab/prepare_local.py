"""Materialize, check or precompile the local experimental Windows renderer. No gameplay."""
from pathlib import Path
import argparse,datetime as dt,json,os,shutil,subprocess as sp,sys
from stage import VERSION, TAG, TID, layout, guard, real, install, hashfile, text, inventory
platform="x86_64-pc-windows-msvc"


def run(exe,args,env,log,timeout=300):
    guard(not log.exists(),"Choose a new check name")
    with log.open("xb") as f:
        res=sp.run([str(exe),*map(str,args)],env=env,cwd=exe.parent,stdin=sp.DEVNULL,stdout=f,stderr=sp.STDOUT,
                   timeout=timeout,creationflags=sp.CREATE_NO_WINDOW|sp.BELOW_NORMAL_PRIORITY_CLASS)
    contents=log.read_text(encoding="utf-8-sig",errors="replace")
    print("Process exit:",res.returncode,hex(res.returncode&0xffffffff),flush=True)
    for s in contents.splitlines()[-9:]:
        if 'game\'s files:' not in s:print(s[:540],flush=True)
    guard(res.returncode==0,"Check "+str(log))
    return contents


def environment(b,game,profile,mode):
    n=b/'native'
    env={k:v for k,v in os.environ.items() if not k.upper().startswith(("KN_","LARP_","KLAB_","DARNER_","HUSTLER_","RUST_LOG","VICEHOOK_","KESTREL_","VICTORY_","PROBE_"))}
    env.update(KN_NATIVE_PACK=profile["profile"],KN_NATIVE_LAB=mode,DARNER_GAME_DIR=game,
          DARNER_HOME=b,DARNER_CACHE_DIR=b/"cache",DARNER_DATA_DIR=b/"data",DARNER_LOG="info",
          DARNER_NO_MODS="1",DARNER_UPDATE_CHECK="0",DARNER_D3D12_DRED="0",DARNER_LANGUAGE=profile["language"],
          DARNER_FSR_PATH=n/"fsr",DARNER_DLSS_PATH=n/"dlss",DARNER_PC_CONTROLS="darner",
          DARNER_CONTROLS_INI=b/"controls.ini",DARNER_MNK_BINDINGS=b/"bindings.ini",DARNER_MNK="1",
          TEMP=b/"temp",TMP=b/"temp")
    if mode=="prepare":env["DARNER_PC_RENDER_COMPILE"]="5"
    return {k:str(v)for k,v in env.items()}


def main():
    p=argparse.ArgumentParser()
    p.add_argument("--lab",type=Path,required=True)
    p.add_argument("--build",type=Path,required=True)
    p.add_argument("mode",choices=["make","check","prepare"])
    args=p.parse_args()
    assert not sys.flags.optimize
    out=args.build.absolute()
    t=dt.datetime.now().strftime("%Y%m%d-%H%M%S-%f")
    log=real(out/"checks",True)/("native-"+args.mode+"-"+t+".log")
    lab=real(args.lab.absolute(),True)
    guard(not os.path.lexists(lab/".ready"),"A player can use this kit. Use 00 or 06 instead.")
    profile=json.loads(real(lab/"profiles.json").read_bytes())
    guard(profile['version']==TAG and profile['private_local_only'],"Unexpected kit")
    a,b,n=layout(lab)
    for d in [a,b,n,b/"data",b/"temp",b/"cache",b/"logs",b/"data"/TID]:real(d,True)
    guard(text(b/'.kn-native-lab').strip()==TAG,"Missing KN root")
    folder=real(Path(text(b/"game_dir.txt").strip()),True)
    guard(not lab.is_relative_to(folder) and not folder.is_relative_to(lab),"Data and source overlap")
    game=real(folder/"game_scarlett_master.exe")
    guard(profile['game_sha']==hashfile(game),"Player files changed")
    native=real(out/"native-build"/platform/"release",True)
    exe=n/"Kestrel-Native.exe"
    dll=n/"darner_native.dll"
    env=environment(b,folder,profile,args.mode)
    guard(shutil.disk_usage(lab).free>10*2**30,'Free space under the lab reserve')
    if args.mode=="make":
        guard(not os.path.lexists(exe) and not os.path.lexists(exe.with_suffix('.new')),"Program already present; don't overwrite it")
        guard(inventory(n/"render.pack",n/"render.pipelines")==profile['inventory'],'Pack changed')
        for f in ['LICENSE','CREDITS.md','NOTICE.md','THIRD-PARTY-NOTICES.md','native/LICENSE','native/truekeys/THIRD-PARTY.md']:
            install(b,'sources/'+f,real(out/'upstream'/f).read_bytes())
        install(n,dll.name,real(native/dll.name).read_bytes())
        tool=real(native/"darner-native.exe")
        contents=run(tool,["pc-program",game,exe,VERSION],env,log)
        guard("asks Windows for" in contents and hashfile(exe)!=profile['game_sha'] and exe.stat().st_size>game.stat().st_size,"Image was not prepared")
        record={"version":VERSION,"generated":t,"source":profile['game_sha'],"pack":profile['inventory']['pack_sha256'],
            "local_only":True,"maker":hashfile(tool),"module":hashfile(dll),"image":hashfile(exe)}
        install(b,"built-here.json",(json.dumps(record,indent=2)+"\n").encode())
        print('Standalone image made locally; not for redistribution.')
    else:
        item=json.loads(real(b/'built-here.json').read_bytes())
        guard(hashfile(exe)==item["image"] and hashfile(dll)==item["module"]==hashfile(native/dll.name),"Binary mismatch")
        guard(hashfile(n/'render.pack')==item['pack'] and hashfile(n/'render.pipelines')==profile['inventory']['list_sha256'],'Pack or list mismatch')
        if args.mode=="prepare":
            guard(any('KN_NATIVE_CHECK' in text(z) and "mode=preflight" in text(z) and "title_started=false" in text(z) for z in (out/'checks').glob("native-check-*.log")),"Run preflight first")
        results=run(exe,[],env,log,timeout=5400 if args.mode=="prepare"else 180)
        guard("KN_NATIVE_CHECK" in results and "title_started=false" in results and "everything is in place; the game begins" not in results,"No isolated preflight evidence")
        guard("pipelines="+str(profile["inventory"]["pipeline_rows"])in results and "programs="+str(profile["inventory"]["standard"])in results,"Inventory mismatch")
        if args.mode=="prepare":
            guard('KN_NATIVE_PREPARED ready=true' in results and 'every pipeline is compiled' in results,"PSO preparation incomplete")
        print("Evidence",log.name)
    guard(hashfile(game)==profile['game_sha'],'Source changed')


if __name__=="__main__":
    main()
