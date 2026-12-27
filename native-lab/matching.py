"""Add a control using the Native lab's observed FSR 4.x upscaler. No changes to a live profile."""
from pathlib import Path
import argparse
import json

from publish_kit import cmd, entry
from stage import TAG, HERE, STABLE, guard, hashfile, install, layout, real, text


def add_control(lab):
    manifest = real(lab / "lab-files.json")
    data = json.loads(manifest.read_bytes())
    guard(data["version"] == TAG and hashfile(manifest) == text(lab/".ready").strip(), "Unsealed kit")
    pins = data["hashes"]
    a, b, _ = layout(lab)
    for f in ("Run-Lab.ps1","profiles.json","A-Control/lab-control.ps1","A-Control/bin/kestrel-next.exe"):
        guard(hashfile(lab/f) == pins[f], "Unexpected control files")
    guard(pins["A-Control/bin/kestrel-next.exe"] == STABLE and
          hashfile(HERE/"Run-Lab.ps1") == pins["Run-Lab.ps1"], "Unexpected launcher version")
    guard(json.loads((lab/"profiles.json").read_bytes())["private_local_only"], "Not an offline lab")
    guard(any("FSR: made for at most [2224, 1248] to [3840, 2160]" in line and line.rstrip().endswith(": 4.1.2")
              for log in (b/"logs").glob("play-*-2x.log") for line in real(log).read_text("utf8",errors="replace").splitlines()),
          "Verify Native's actual provider before adding the 4.x control")
    run = text(HERE/"Run-Lab.ps1")
    for old,new in [
        ("[ValidateSet('A','B')][string]$Side='B'", "[ValidateSet('A')][string]$Side='A'"),
        ("[ValidateSet('Check','Play','Prepare')]", "[ValidateSet('Check','Play')]"),
        ("'-FsrVersion','3.1'", "'-FsrVersion','4.1'"),
        ("3840×2160 / FSR Balanced", "3840×2160 / FSR 4.1 Balanced"),
        ("scale='balanced';log=''", "scale='balanced';upscaleRequest='4.1';log=''"),
        ("$Files=Read-Local", f"Check-Hash (Join-Path $Root 'lab-files.json') '{hashfile(manifest)}'\n    $Files=Read-Local"),
    ]:
        guard(run.count(old)==1, "Launcher anchor changed: "+old)
        run = run.replace(old,new)
    guard("'-FsrFgVersion','3.1'" in run, "FG must remain 3.1")
    runner = install(lab, "Run-A4.ps1", run.encode("utf-8-sig"))
    for case,mode in [("07-A-Matched-FSR4-2x.cmd","2x"), ("08-A-Matched-FSR4-NoFG.cmd","off")]:
        step = entry("A",mode,"Play").replace("Run-Lab.ps1",runner.name)
        content = cmd('set "dry="','if /i "%~1"=="-DryRun" set "dry=-DryRun"',
                      'if not "%~1"=="" if not defined dry exit /b 2',step+" %dry%")
        install(lab,case,content)
    print("Matched control only: upscale=4.1, FG=3.1; same exclusive session lock and A profile.",hashfile(runner))


if __name__=="__main__":
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("--lab",type=Path,required=True)
    args=p.parse_args()
    add_control(real(args.lab.absolute(),True))
