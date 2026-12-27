"""Native parity tests. No title, SteamVR or registry access.

Run in native-lab after Build-Backend.ps1 -Parity -Kind test-compile.
The explicit lab supplies a known FSR SDK and a save *copy*. Never pass the
live installation. All outputs go to the selected private build directory.
"""
import argparse
from datetime import datetime
import os
from pathlib import Path
import re
import subprocess
import time

from hotfix import dump, stopped
from stage import TID, guard, hashfile, install, real, snapshot
from shade_install import verified
from shade_pack import copy
from .local import TARGET


def exe_from(log, folder, stem):
    matches = re.findall(r"\(([^()\r\n]*\\"+stem+r"-[0-9a-f]+\.exe)\)", log)
    guard(len(matches) == 1, "no unambiguous built " + stem)
    exe = real(Path(matches[0]))
    guard(exe.parent == folder, "test exe outside the selected build")
    return exe


def main():
    parser=argparse.ArgumentParser()
    parser.add_argument("build", type=Path)
    parser.add_argument("lab", type=Path)
    parser.add_argument("--cycles",type=int, choices=range(1,11),default=1)
    parser.add_argument("--windows-release",action="store_true",
        help="Test the shipping Native settings, launcher and pipeline list helpers")
    args=parser.parse_args()
    build=real(args.build, True)
    lab=real(args.lab, True)
    guard(not build.is_relative_to(lab) and not lab.is_relative_to(build), "overlapping folders")
    stopped()
    verified(lab)
    before=snapshot(lab/"B-Native")
    latest=max((build/"checks").glob("build-test-compile-*.log"),key=lambda f:f.stat().st_mtime)
    built=real(latest).read_text("utf-8-sig",errors="replace")
    guard("Finished " in built and "error[" not in built, "tests not compiled")
    deps=real(build/"native-build"/TARGET/"debug/deps",True)
    pc=exe_from(built,deps,"darner_pc")
    inp=exe_from(built,deps,"darner_input")
    stamp=datetime.now().strftime("%Y%m%d-%H%M%S-%f")
    out=build/"checks"/("parity-"+stamp)
    tmp=build/"tmp"/("test-"+stamp)
    out.mkdir()
    tmp.mkdir()
    pictures=out/"previews"
    pictures.mkdir()
    base={k:v for k,v in os.environ.items() if not k.upper().startswith((
        "KN_","KNT_","KLAB_","DARNER_","HUSTLER_","KESTREL_","VICTORY_",
        "PROBE_","LARP_","RUST_LOG","VICEHOOK_","XR_"))}
    base.update(TEMP=str(tmp),TMP=str(tmp),DARNER_HOME=str(tmp/"profile"),
        DARNER_CACHE_DIR=str(tmp/"profile/cache"),DARNER_DATA_DIR=str(tmp/"profile/data"),
        DARNER_NO_MODS="1",DARNER_UPDATE_CHECK="0",RUST_TEST_THREADS="1",
        DARNER_FSR_PATH=str(lab/"B-Native/native/fsr"),KN_LAB_PREVIEW_DIR=str(pictures))
    settings=dict(KN_NATIVE_LAB="check",DARNER_PC_CONTROLS="darner",DARNER_MNK="1",
        DARNER_ADS_SENS="0.60",DARNER_CONSOLE="series-x",DARNER_FRAME_GENERATION="2x",
        DARNER_FRAME_GENERATOR="fsr",DARNER_UPSCALER="fsr",DARNER_UPSCALER_SCALE="balanced",
        DARNER_RESOLUTION="3840x2160",DARNER_FRAME_RATE="1000",DARNER_MENU_RT="hardware",
        DARNER_PC_RENDER_RAYS="1",DARNER_PERF_OVERLAY="off",DARNER_DISPLAY_MODE="borderless",
        DARNER_LANGUAGE="zh-CN")
    if args.windows_release:
        settings["KN_NATIVE_MODE"]=settings.pop("KN_NATIVE_LAB")
    xr=dict(settings,KN_VR="1",KN_VR_RECENTER_DELAY="0",HUSTLER_D3D_DEBUG="1")
    runs=[]
    print("No-play verification:",out,flush=True)
    def test(key,*filters,exe=pc,env=settings,ignored=False,require=()):
        stopped()
        params=[str(exe),*filters,"--test-threads=1","--nocapture"]
        if ignored: params.append("--ignored")
        start=time.monotonic()
        path=out/(key+".log")
        with path.open("xb") as f:
            p=subprocess.run(params,env={**base,**env},cwd=tmp,stdin=subprocess.DEVNULL,
               stdout=f,stderr=subprocess.STDOUT,timeout=180,
               creationflags=subprocess.CREATE_NO_WINDOW|subprocess.BELOW_NORMAL_PRIORITY_CLASS)
        data=path.read_text("utf-8-sig",errors="replace")
        # Some input tests spawn the same binary in an isolated child.
        # Its inner summary comes first; the parent reports the full set.
        result=re.findall(r"test result: ok\. ([1-9]\d*) passed; 0 failed; (\d+) ignored;",data)
        guard(p.returncode==0 and result and "test result: FAILED" not in data and all(k in data for k in require),
              "Check "+str(path)+"\n"+data[-1200:])
        n,skipped=map(int,result[-1])
        runs.append(dict(key=key,passed=n,ignored=skipped,log=path.name,sha256=hashfile(path),
           seconds=round(time.monotonic()-start,3)))
        print(f"{key}: {n} passed",flush=True)
    # All ignored tests are individually named. Never run arbitrary ignored
    # renderer tests (some intentionally simulate process/device crashes).
    if args.windows_release:
        test("windows","render::kn_boot::tests::",require=["2 passed"])
        desktop=tmp/"desktop-keys"
        scripts=Path(__file__).resolve().parents[2]/"scripts"
        install(desktop,"bindings.ini",(scripts/"native-bindings.default.ini").read_bytes())
        install(desktop,"controls.ini",(scripts/"controls.ini").read_bytes())
        keyboard=dict(settings, KN_CLASSIC_INPUT="1", DARNER_HOME=str(desktop),
                      DARNER_MNK_BINDINGS=str(desktop/"bindings.ini"),
                      DARNER_CONTROLS_INI=str(desktop/"controls.ini"))
        keyboard.pop("DARNER_ADS_SENS")
        test("kn-keys","mnk::classic::","--include-ignored",exe=inp,env=keyboard,
             require=["driver=512","held=35/68","auto_without_alt=3 wheel_only=0 release=3","KN_CLASSIC_AIM"])
        test("kn-stick","active_context_reader_detects_lockpick_mapping",
             "radio_skips_automatic_stick_routes_but_keeps_manual_control",
             "radio_context_only_suppresses_stick_in_a_vehicle",exe=inp,env=keyboard,require=["3 passed"])
        test("kn-key-hud","kn_classic_dial_and_wheel_without_performance_hud",env=keyboard)
        test("kn-mouse-menu","kn_mouse_v1_menu",ignored=True,env=keyboard,require=["KN_MOUSE_UI"])
    test("story","story::",require=["PASS 57 effect/action routes"])
    test("story-menu","kn_story_deck_parity",ignored=True,require=["distinct=79","locales=3"])
    test("story-input","kn_story_mouse_and_trigger_gates",exe=inp)
    test("story-discovery","training_discovery_budget",ignored=True)
    for dest,fn in (("story-backup-fixture","offline_save_copy_rehearsal"),
                    ("training-copy-fixture","training_verified_copy_before_each_edit")):
        here=tmp/dest
        install(here,"fixture-only",b"local test copy")
        for name,h in before.items():
            if name.startswith((f"data/{TID}/saves/",f"data/{TID}/storage/")):
                copy(lab/"B-Native"/name,here/name)
                guard(hashfile(here/name)==h,"invalid fixture")
        test(dest,fn,ignored=True,require=["PASS "])
    saves=tmp/"story-backup-fixture"/"data"/TID/"saves"
    roots=sorted({manifest.parent.parent.parent for manifest in saves.rglob("manifest")})
    guard(bool(roots) and all(root.is_relative_to(saves) for root in roots),"no fixture slots")
    for i,folder in enumerate(roots):
        test(f"save-slot-read-write-{i}","the_saves_there_are_read_and_written_alike",
             ignored=True,env={"HUSTLER_TEST_SAVES":str(folder)},require=["alike"])
    test("vr","render::vr::")
    test("eyes","render::vr::view::hardware_test",ignored=True,require=["wrong 0"])
    test("input","kn_vr_input_boundary",ignored=True,exe=inp)
    test("desktop-menu","kn_vr_controls_parity",ignored=True,require=["desktop_no_rows=true"])
    test("vr-menu","kn_vr_controls_parity",ignored=True,env=xr,require=["ctrl_f11=live","reload=ok"])
    test("pose","kn_vr_pose_contract",ignored=True,env=xr,require=["recenter=once"])
    test("warp","kn_vr_present_queue",ignored=True,env=dict(xr,KNT_WARP_TEST="1"),
         require=["KN_D3D_TEST WARP","cylinder_supported=false","cylinder_supported=true",
                  "KN_VR_INPUT sampled_before_draw=true","KN_VR_HANDS"])
    for mode in ("depth","hybrid","alternate","pairs"):
        env=dict(xr,KN_VR_STEREO=mode)
        test("camera-"+mode,"kn_vr_camera_roundtrip",ignored=True,env=env,require=["KN_VR_CAMERA"])
        for i in range(args.cycles):
            test(f"swap-{mode}-{i+1}","kn_vr_present_queue",ignored=True,env=env,
                require=["KN_VR_HANDS","KN_VR_INPUT sampled_before_draw=true",
                "cylinder_supported=false","cylinder_supported=true",
                "old_pixels_immutable=true","exit=true","misses=0","acquire/wait/release=9/9/9"]
                +([] if mode=="depth" else ["KN_VR_PAIR"]))
    test("vr-uhd","kn_vr_present_uhd",ignored=True,env=xr,require=["real=8 separate=7 fg=0"])
    test("desktop","kn_lab")
    test("nv-menu","kn_nv_menu_no_lock",ignored=True)
    for case in ("menu_roundtrip","direct_presents","interpolated_presents","transitions","f9_actual_not_requested"):
        test("amd-"+case,"kn_amd_"+case,ignored=True,env=dict(settings,DARNER_REFLEX="off"))
    test("uhd","kn_uhd_two_planes_and_vehicle_pipeline",ignored=True,require=["generated=29"])
    test("drag","kn_painted_drag_roundtrip",ignored=True,env=dict(settings,DARNER_REFLEX="off"))
    test("settings","settings::tests::",env={})
    test("profile","system::saves::tests::",env={})
    test("controls","frame::tests::","mouselook::tests::","feedback::tests::","vehicle::tests::",
        "joined::","pad_bindings::","rumble::tests::",exe=inp,env={})
    test("first-person","engine::first_person::tests::","engine::view_angle::tests::",env={})
    test("desktop-present","render::reflex::tests::","panels::overlay::","system::window::",env={})
    test("fsr-bumper","a_false_road_stripe_on_the_bumper",env={},ignored=True)
    test("fsr-grid","kn_rear_full_grid_reprojection",env={},ignored=True)
    test("fsr-edge","kn_edge_real_fsr_road",env={},ignored=True)
    test("fsr-planes","engine::budget::","render::fsr::generated::tests::",
        "--include-ignored","--skip","kn_edge_real_fsr_road",env={})
    resources={"HUSTLER_TEST_PACK":str(lab/"B-Native/native/render.pack")}
    test("pack","every_program_of_this_pcs_pack_is_as_it_was_written","every_finished_program_reads",
        ignored=True,env=resources)
    guard(snapshot(lab/"B-Native")==before,"source lab changed")
    install(out,"summary.json",dump(dict(private_local_only=True,headset=False,
        runtime="in-process OpenXR test double",title_started=False,source_unchanged=True,
        gpu_debug="debug=true" in (out/"swap-depth-1.log").read_text("utf8",errors="replace"),
        tests={pc.name:hashfile(pc),inp.name:hashfile(inp)},checks=runs)))
    print("Verified",len(runs),"groups. Not a hardware headset or gameplay test.",flush=True)

if __name__=="__main__":
    main()
