"""Integrate the classic Kestrel modules into a separate Darner Native build.
The pinned archive never receives any player data. Sources come only from
the verified Darner tree and this checkout; no files are downloaded.
"""
from pathlib import Path
import hashlib
import re

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent
HLE = ROOT / "crates/kn-hle/src"
GPU = ROOT / "crates/kn-gpu/src"
GAME = ROOT / "crates/kn-game/src"
INPUT = "native/crates/darner-input/src/"
PC = "native/crates/darner-pc/src/"


def read(path):
    return path.read_text(encoding="utf-8")


def between(source, first, after):
    i = source.index(first)
    return source[i:source.index(after, i + len(first))]


def function(source, signature):
    i = source.index(signature)
    return source[i:source.index("\n}",i)+2]


def edit(src, before, after, n=1):
    if src.count(before) != n:
        raise ValueError(f"Kestrel source drift ({src.count(before)} != {n}): {before[:90]}")
    return src.replace(before, after)


def dependencies(result):
    # Use the same crate versions and checksums as the classic OpenXR frontend.
    key = 'native/crates/darner-pc/Cargo.toml'
    s = result[key].decode()
    s = edit(s, '[dependencies]\n', '[dependencies]\nopenxr = { version = "=0.22.0", default-features = false, features = ["loaded"] }\n')
    s = edit(s, '    "Win32_Graphics_Direct3D",', '    "Win32_Graphics_Direct3D",\n    "Win32_Graphics_Direct3D_Fxc",\n    "Win32_UI_Input_KeyboardAndMouse",')
    s = edit(s, '    "Win32_Globalization",','    "Win32_Globalization",\n    "Win32_System_Memory",')
    result[key] = s.encode()
    key = "native/Cargo.lock"
    lock = result[key].decode()
    packages = {x.split('"')[1]:x for x in read(ROOT/"Cargo.lock").split('[[package]]\n')[1:]}
    for name,ver in [("libloading","0.9.1"),("openxr","0.22.0"),("openxr-sys","0.14.0")]:
        p = packages[name]
        if not p.startswith(f'name = "{name}"\nversion = "{ver}"\nsource = "registry+'):
            raise ValueError("OpenXR dependency changed")
        entries=lock.split('[[package]]\n')
        loc=next(i for i,block in enumerate(entries[1:],1) if block.split('"')[1]>name)
        entries.insert(loc,p.rstrip()+"\n\n")
        lock='[[package]]\n'.join(entries)
    pc=between(lock,'name = "darner-pc"\n','[[package]]')
    lock=edit(lock,pc,edit(pc,' "memchr",',' "memchr",\n "openxr",'))
    result[key]=lock.encode()


def adapt(result,lib,change,add,menu_test):
    if lib!=PC:
        raise RuntimeError("not the Native PC renderer")
    dependencies(result)
    # All parity-specific modules must be reachable via the build manifest.
    from . import story, vr, vr_input, vr_camera, vr_menu
    story.adapt(result,change,add,menu_test)
    vr.adapt(result,change,add,menu_test)
    vr_input.adapt(result,change,add)
    vr_camera.adapt(result,change,add)
    vr_menu.adapt(result,change,add,menu_test)
