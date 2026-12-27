"""Recreate the public Windows ZIP, never by enumerating a play folder.

Run from native-lab: python -m port.distribute <WindowsRelease build>
    <new Classic exe> <verified v0.30.2 portable ZIP> <new output folder>
Only project sources, three build outputs, notices and the pinned portable
redistributables enter the archive. No generated title or rendering data.
"""
import argparse
from datetime import datetime, timezone
from hashlib import sha256
import json
from pathlib import Path, PurePosixPath
import re
import subprocess
import zipfile

from integrate import PIN, REF
from .migrate import ROOT

VERSION = "0.40.0"
PREVIOUS = "a6a4b33f99ba58eda7467aaa622dd51d660b4d271d8fcb090e0cf58507cca9d8"
TARGET = "x86_64-pc-windows-msvc/release"
SCRIPTS = ("start-kestrel-next.cmd", "start-kestrel-next-vr.cmd",
           "start-kestrel-classic.cmd", "start-kestrel-classic-vr.cmd",
           "start-kestrel-next.ps1", "start-kestrel-native.ps1",
           "story-profile.ps1", "doctor-kestrel-next.cmd", "native-input-profile.ps1",
           "bench-kestrel-next.ps1", "bench-kestrel-next.cmd")
DOCS = ("LICENSE", "README.md", "README.zh-CN.md", "STORY.md", "STORY.zh-CN.md",
        "THIRD-PARTY-NOTICES.md")
DLLS = ("bin/D3D12/D3D12Core.dll", "bin/D3D12/d3d12SDKLayers.dll",
        "bin/openxr_loader.dll", "story-tools/ViceHook.dll", "story-tools/ViceHook.ini",
        "story-tools/LICENSE", "story-tools/NOTICE.md")


def check(condition, reason):
    if not condition:
        raise ValueError(reason)


def digest(data):
    return sha256(data).hexdigest()


def get(path):
    check(path.is_file() and path.resolve() == path.absolute(), f"not a plain file: {path}")
    return path.read_bytes()


def json_bytes(data):
    return (json.dumps(data, sort_keys=True, indent=2) + "\n").encode()


def good_path(key):
    item = PurePosixPath(key)
    return (key == str(item) and not item.is_absolute() and ".." not in item.parts
            and ":" not in key and "\\" not in key and 0 < len(key) < 220)


def gather(build, classic, archive):
    check(digest(get(archive)) == PREVIOUS, "Expected the official v0.30.2 Windows ZIP")
    with zipfile.ZipFile(archive) as old:
        check(len(set(old.namelist())) == len(old.namelist()) == 288, "Unexpected old files")
        files = {n: old.read(n) for n in old.namelist() if n.startswith(
            ("bin/", "story-tools/", "licenses/vicehook/")) and n != "bin/kestrel-next.exe"}
    check(sum(n.startswith("bin/shader-replace/") for n in files) == 247, "Classic shader files")
    for n in DOCS:
        files[n] = get(ROOT / n)
    for n in SCRIPTS:
        data = get(ROOT / "scripts" / n)
        if n.endswith(".cmd"):
            data = data.replace(b"\r\n", b"\n").replace(b"\n", b"\r\n")
        files[n] = data
    files["bin/kestrel-next.exe"] = get(classic)
    files["native/defaults/bindings.ini"] = get(ROOT / "scripts/native-bindings.default.ini")
    files["native/defaults/controls.ini"] = get(ROOT / "scripts/controls.ini")
    for n in DLLS:
        files["native/" + n] = files[n]
    upstream = build / "upstream"
    native = build / "native-build" / TARGET
    files["native/bin/darner_native.dll"] = get(native / "darner_native.dll")
    files["native/bin/kn-setup.exe"] = get(native / "darner-native.exe")
    files["native/bin/kn-pack.exe"] = get(build / "pack-build" / TARGET / "make-pack.exe")
    overlay = json.loads(get(build / "overlay-manifest.json"))
    check(overlay["source"] == PIN and overlay["revision"] == REF, "Not the pinned backend")
    check(not any(n.endswith(("/kn_test_agility.rs", "/vr/xr_mock.rs")) for n in overlay["changes"]),
          "Test overlay is active. Rebuild with -WindowsRelease -Kind native before packaging")
    for key, expected in overlay["changes"].items():
        check(good_path(key) and digest(get(upstream / key)) == expected, "Overlay mismatch: " + key)
    for n in ("NOTICE.md", "LICENSE", "CREDITS.md", "THIRD-PARTY-NOTICES.md"):
        files["licenses/darner/" + n] = get(upstream / n)
    for dep in ("opus-1.5.2", "libdeflate-1.27"):
        files["licenses/" + dep + "/COPYING"] = get(upstream / "native/third-party" / dep / "COPYING")
    for dep in ("darner-coop", "darner-mp", "darner-mp-relay"):
        files["licenses/" + dep + "/LICENSE-MIT"] = get(upstream / "crates" / dep / "LICENSE-MIT")
    for n in ("LICENSE", "THIRD-PARTY.md", "assets/kenney/License.txt"):
        files["licenses/truekeys/" + n] = get(upstream / "native/truekeys" / n)
    files["native/.kn-native"] = (VERSION + "\n").encode()
    required = {n: digest(v) for n, v in files.items() if n == "native-input-profile.ps1" or n.startswith("native/") or
                n.startswith(("bin/fsr/", "bin/dlss/", "bin/streamline/")) and n.endswith(".dll")}
    files["native/release.json"] = json_bytes(dict(version=VERSION, upstream=REF, files=required))
    return files


def audit(files, build):
    check(not {"bindings.ini", "controls.ini", "native/bindings.ini", "native/controls.ini",
               "native/.kn-keyboard-v1"}.intersection(n.casefold() for n in files)
          and not any(".before-kbm" in n.casefold() for n in files),
          "Never overwrite a player input profile during extraction")
    check(len(set(n.casefold() for n in files)) == len(files), "Duplicate paths")
    for n, data in files.items():
        check(good_path(n), "Unsafe path")
        check(not re.search(r"(^|/)(?:data|vr-data|cache|logs|mods|save-backups|storage|saves|temp|"
              r"vr-profile|\.git)/|(?:game_dir\.txt|prepared\.json|settings\.ini|render\.pack|render\.pipelines|"
              r"game_scarlett_master\.exe|Kestrel-Native\.exe|\.pdb|\.dmp|\.log|\.bak)$", n, re.I)
              or n == "licenses/vicehook/data/LICENSE-nativedb", f"Private file: {n}")
        if n.startswith("bin/shader-replace/"):
            continue
        low = data.lower()
        for pattern in (str(build), str(Path.home()), str(ROOT), ".codex/worktrees", "portwatch-bench",
                        "codex-clipboard-", ".kn-native-lab", "KN_NATIVE_LAB", "KN_LAB_PREVIEW_DIR"):
            for spelling in {pattern.lower().replace("\\", "/"), pattern.lower().replace("/", "\\")}:
                check(all(spelling.encode(enc) not in low for enc in ("utf-8", "utf-16-le")),
                      "Embedded development data: " + n)
    runtime = files["native/bin/darner_native.dll"]
    check(b"KN_NATIVE_MODE" in runtime and b"KN_NATIVE_CHECK" in runtime and
          b"KN_NATIVE_KBM classic-v1 title_started=false" in runtime and
          b"KN synthetic offscreen runtime" not in runtime, "Not the release runtime")
    check(b"KN_BUILD supported=true" in files["native/bin/kn-setup.exe"], "Not the release helper")
    check(b"KN_STORY_TOOLS" in files["bin/kestrel-next.exe"], "Classic desktop tools missing")
    check(b"'-Classic'" in files["bench-kestrel-next.ps1"], "Classic benchmark misrouted")
    check(all(bool(files[n]) for n in files), "Empty entry")


def write_zip(files, output, timestamp):
    check(not output.exists(), "Use a new output path")
    stamp = datetime.fromtimestamp(timestamp, timezone.utc).timetuple()[:6]
    with zipfile.ZipFile(output, "x") as z:
        for n in sorted(files, key=str.casefold):
            info = zipfile.ZipInfo(n, stamp)
            info.create_system, info.external_attr = 0, 32
            z.writestr(info, files[n], compress_type=zipfile.ZIP_DEFLATED, compresslevel=6)
    with zipfile.ZipFile(output) as z:
        check(set(z.namelist()) == set(files), "File list changed")
        for n, original in files.items():
            check(z.read(n) == original, "Changed after compression: " + n)
    return digest(get(output))


def main():
    cmd = argparse.ArgumentParser(description=__doc__)
    for name in ("build", "classic", "previous", "output"):
        cmd.add_argument(name, type=Path)
    args = cmd.parse_args()
    folder = args.output.absolute()
    check(folder.resolve() == folder and not folder.is_relative_to(ROOT), "Output outside source only")
    files = gather(args.build.absolute(), args.classic.absolute(), args.previous.absolute())
    audit(files, args.build.absolute())
    version = subprocess.check_output([str(args.classic.absolute()), "--version"], text=True).strip()
    check(version == "kestrel-next " + VERSION, "Unexpected Classic version: " + version)
    stamp = int(subprocess.check_output(["git", "log", "-1", "--format=%ct"], cwd=ROOT))
    folder.mkdir(parents=True, exist_ok=False)
    archive = folder / f"Kestrel-Next-v{VERSION}-win64.zip"
    sha = write_zip(files, archive, stamp)
    (folder / "SHA256SUMS.txt").write_bytes(f"{sha}  {archive.name}\n".encode())
    print(archive.name, len(files), "files", archive.stat().st_size, "bytes", sha)


if __name__ == "__main__":
    main()
