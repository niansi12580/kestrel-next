"""Seal a private, non-distributable native comparison kit. Never uploads or runs the game."""
import argparse, json, os
from pathlib import Path
from stage import TAG,HERE,STABLE,guard,hashfile,real,layout,install,name,snapshot
from prepare_local import platform

CASES={
    "01-B-Native-FSR2x.cmd":("B","2x","Play"),
    "02-A-Control-FSR2x.cmd":("A","2x","Play"),
    "03-B-Native-NoFG.cmd":("B","off","Play"),
    "04-A-Control-NoFG.cmd":("A","off","Play"),
    "06-Prepare-Native.cmd":("B","off","Prepare"),
}

def cmd(*lines):
    return ('\r\n'.join(['@echo off','setlocal','chcp 65001 >nul','cd /d "%~dp0" || exit /b 1',*lines,
                       'set "rc=%errorlevel%"','if not "%rc%"=="0" if /i not "%~1"=="-DryRun" pause','exit /b %rc%',''])).encode('ascii')


def entry(side,fg,mode):
    return ('"%SystemRoot%\\System32\\WindowsPowerShell\\v1.0\\powershell.exe" -NoLogo -NoProfile -NonInteractive -ExecutionPolicy Bypass '
            f'-File "%~dp0Run-Lab.ps1" -Side {side} -Mode {mode} -FG {fg}')


def refresh(folder,relative,content,known=None):
    dst=folder/name(relative)
    guard(dst.absolute()==dst.resolve() and dst.is_relative_to(folder),"link in kit path")
    if os.path.lexists(dst):
        real(dst)
        if dst.read_bytes()==content:return
        guard(dst.stat().st_nlink==1 and known and known.get(relative)==hashfile(dst),"Unexpected edit: "+relative)
        temp=install(folder,relative+".kn-new",content)
        os.replace(temp,dst)
    else:
        install(folder,relative,content)


def sync(lab,build,proof=None):
    guard(not (lab/'.ready').exists(),'Kit is already live')
    a,b,n=layout(lab)
    real(n,True)
    exe=n/'Kestrel-Native.exe'; dll=n/'darner_native.dll'
    release=real(build/'native-build'/platform/'release',True)
    stamp=real(b/'built-here.json')
    info=json.loads(stamp.read_bytes())
    guard(hashfile(exe)==info['image'] and hashfile(dll)==info['module'] and info['local_only'],"Unknown build")
    new=hashfile(release/dll.name)
    if new==info['module']:return
    maker=hashfile(release/'darner-native.exe')
    if maker!=info['maker']:
        guard(proof is not None,"Image maker changed; first reproduce the local image in a fresh scratch directory")
        proof=real(proof.absolute())
        guard(proof.is_relative_to(build/'tmp') and proof.stat().st_nlink==1 and not proof.samefile(exe)
              and hashfile(proof)==info['image'],"Not an independent byte-identical local image")
        info['previous_maker']=info['maker']
        info['maker']=maker
        info['confirmed_rebuild']=info['image']
    guard(not list((b/'logs').glob("play-*.log")),'Existing game tests must be kept separate')
    before=build/'prior-dll'
    install(before,dll.name,dll.read_bytes())
    install(before,stamp.name,stamp.read_bytes())
    refresh(n,dll.name,real(release/dll.name).read_bytes(),{dll.name:info['module']})
    info['module']=new
    refresh(b,stamp.name,(json.dumps(info,indent=2)+'\n').encode(),{stamp.name:hashfile(stamp)})
    print('Updated isolated renderer only',new)


def stage(lab,build):
    guard(not (lab/'.ready').exists(),'Kit is already live')
    a,b,n=layout(lab)
    cfg=json.loads(real(lab/'profiles.json').read_bytes())
    guard(cfg['version']==TAG and cfg['private_local_only'] and hashfile(a/'bin/kestrel-next.exe')==STABLE,'Wrong kit')
    info=json.loads(real(b/'built-here.json').read_bytes())
    guard(info['image']==hashfile(n/'Kestrel-Native.exe') and info['module']==hashfile(n/'darner_native.dll'),'Unexpected runtime')
    guard(cfg['inventory']['pack_sha256']==hashfile(n/'render.pack') and cfg['inventory']['list_sha256']==hashfile(n/'render.pipelines'),'Warm-up inputs changed')
    guard(not list((b/'logs').glob('play-*.log')) and not list((a/'logs').glob('play-*.log')),'Player has already started')
    hx=lab/'lab-files.json'
    prior={}
    if hx.exists():
        prior=json.loads(real(hx).read_bytes())['hashes']
        prior[hx.name]=hashfile(hx)
    # Keep every editable control and all player files outside the immutable manifest.
    monitor=['profiles.json','A-Control/lab-control.ps1','A-Control/bin/kestrel-next.exe','B-Native/.kn-native-lab',
             'B-Native/built-here.json','B-Native/native/Kestrel-Native.exe','B-Native/native/darner_native.dll',
             'B-Native/native/render.pipelines','B-Native/native/render.pack','A-Control/game_dir.txt','B-Native/game_dir.txt']
    for d in ('A-Control/bin','B-Native/native'):
        monitor.extend(f.relative_to(lab).as_posix() for f in sorted((lab/d).glob('*/*.dll')))
    for which in [a,b]:
        snap=snapshot(which)
        for k,digest in cfg['initial'].items():
            if not k.endswith('/settings.ini'):guard(snap.get(k)==digest,'Initial save/control differs: '+k)
    files={k:(HERE/k).read_bytes() for k in ['Run-Lab.ps1','Report.py','README.zh-CN.md']}
    for k,(side,fg,mode) in CASES.items():
        step=entry(side,fg,mode)
        lines=['set "dry="','if /i "%~1"=="-DryRun" set "dry=-DryRun"','if not "%~1"=="" if not defined dry exit /b 2',step+' %dry%']
        files[k]=cmd(*lines)
    files['00-Check.cmd']=cmd(entry('A','off','Check'),'if errorlevel 1 exit /b 1',entry('B','off','Check'),
        'if errorlevel 1 exit /b 1','if /i not "%~1"=="-DryRun" pause','exit /b 0')
    files['05-Report.cmd']=cmd('python -I -B -X utf8 "%~dp0Report.py"','if errorlevel 1 exit /b 1',
                               'if /i not "%~1"=="-DryRun" pause','exit /b 0')
    for k,v in files.items():refresh(lab,k,v,prior)
    monitor.extend(files)
    hashes={k:hashfile(lab/k) for k in sorted(set(monitor))}
    settings={s:hashfile(profile/'data/7952987A/settings.ini')for s,profile in [('A',a),('B',b)]}
    body=dict(version=TAG,hashes=hashes,settings=settings)
    refresh(lab,hx.name,(json.dumps(body,indent=2,ensure_ascii=False)+'\n').encode('utf8'),prior)
    print('Local launch files:',len(files),'pins:',len(hashes),'seal:',hashfile(hx))


if __name__=='__main__':
    p=argparse.ArgumentParser()
    p.add_argument('--lab',type=Path,required=True)
    p.add_argument('--build',type=Path,required=True)
    p.add_argument('--verified-rebuild',type=Path,help='Independently regenerated, byte-identical local image for a changed build tool')
    p.add_argument('op',choices=['stage','sync'])
    args=p.parse_args()
    lab,build=real(args.lab.absolute(),True),real(args.build.absolute(),True)
    guard(not lab.is_relative_to(build) and not build.is_relative_to(lab) and lab.name.startswith('Kestrel-Native-'),"Use a lab outside the build folder")
    if args.op=='sync':sync(lab,build,args.verified_rebuild)
    else:stage(lab,build)
