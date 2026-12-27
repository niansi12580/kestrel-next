"""Self-contained tests. Uses only synthetic tracing lines under a temporary directory."""
import contextlib
import csv
from datetime import datetime, timedelta
import io
import os
import json
from pathlib import Path
import struct
import tempfile
import unittest
from unittest.mock import patch

import Report
import observe
import stage


def trace(side, fg, count=14, draws=4600, render="2224x1248"):
    # Keep timestamps offset by one second: the control reports FG on another thread.
    t = datetime(2000, 1, 1)
    lines = []

    def log(message, extra=0):
        lines.append(f"{(t + timedelta(seconds=extra)).isoformat()}.000000Z  INFO test: {message}")

    active = fg == "2x"
    if side == "A":
        log('Kestrel-Next drive requests version="0.30.2" execute=true vr=false pacing_trace=true')
        log("host ray tracing: on, test")
        log(f'upscaler: the title made its FidelityFX context upscaler="FSR" max_render={render} max_upscale=3840x2160')
    for _ in range(count):
        t += timedelta(seconds=5)
        if side == "A":
            log("times between presents over 200 frames: shortest 2.0 ms, median 25.0, 95th percentile 30.0, 99th 32.0, longest 38.0; test")
            log(f"submission window frames=200 elapsed_us=5000000 game_fps=40.000 draws_per_frame={draws}")
            log("main graphics/compute submissions frames=200 execute_calls=2000 command_lists=8000")
            if active:
                log("frame generation FSR 2x: per second 40.0 of the title's frames, 80.0 presented by it (40.0 generated)", 1)
        else:
            log(f"KN_NATIVE_SAMPLE rev=1 frames=250 seconds=5.000000 fps=50.000 shown_fps={100 if active else 50} "
                f"generated={250 if active else 0} median_ms=20 p95_ms=27 p99_ms=29 max_ms=35 gt50=0 "
                f"draws={draws} late=0 execute_calls=1250 command_lists=7000 calls_by_queue=750,250,250,0,0 "
                f"lists_by_queue=4000,1500,1500,0,0 signals=1800 submit_us_frame=500 pso_wait_us_frame=8 "
                f"fence_wait_us_frame=48 rt=true output=3840x2160 render={render} up=FSR")
    return "\n".join(lines) + "\n"


class Telemetry(unittest.TestCase):
    def test_antilag_driver_availability_is_not_input_or_frame_generation(self):
        ready="KN_NATIVE_AL2 driver=ready requested=true active=false sdk=dx12-v2"
        sample="KN_NATIVE_AL2_SAMPLE event=sample requested=true active=true input_ticks=240 render_end=180 real=180 generated=175 update_us=1240 errors=0"
        closed=sample.replace("event=sample","event=closed").replace("active=true","active=false")
        self.assertNotIn("anti_lag2",observe.extra("KN_NATIVE_LATENCY title_started=false","B",[]))
        self.assertFalse(observe.amd_latency([ready])["accepted_input"])
        direct=sample.replace("generated=175","generated=0").replace("render_end=180","render_end=0")
        self.assertFalse(observe.amd_latency([ready,direct])["fg_markers"])
        state=observe.extra("\n".join([ready,sample,direct,closed]),"B",[])["anti_lag2"]
        self.assertTrue(state["fg_markers"] and state["accepted_input"])
        self.assertEqual((state["input_ticks"],state["generated"],state["malformed"]),(240,175,1))
        self.assertFalse(state["active"])
        failed=observe.amd_latency([ready,sample,"KN_NATIVE_AL2 active=false failed=present fallback=normal"])
        self.assertEqual(failed["failure"],"present")
        self.assertFalse(failed["active"])

    def test_native_vehicle_probes_are_distinct_from_rendered_frames(self):
        sample=("KN_NATIVE_CAR_SAMPLE frame=1 box=700x280 step=8 stencil=1000 body=855 seed=830 "
                "covered=1400 car_px=6.1 road_px=108.5 rear=3000 shade=875 fixed_rear=245 fixed_shade=5 paint_kept=3")
        data=observe.rear_samples([sample,sample.replace("box=700x280","box=0x0").replace("fixed_rear=245","fixed_rear=0")
                                   .replace("fixed_shade=5","fixed_shade=0"),sample.replace("fixed_shade=5","fixed_shade=890"),
                                   "KN_NATIVE_CAR resolved=1200", "KN_NATIVE_CAR_SAMPLE frame=232"])
        self.assertEqual((data["samples"],data["masks"],data["malformed"]),(2,1,2))
        self.assertEqual((data["body_but_no_mask"],data["rear_changes"],data["shade_changes"]),(1,1,1))
        edge=observe.rear_samples([sample,sample+" edge_changes=0",sample+" edge_changes=135",
                                   sample+" edge_changes=-1"])
        self.assertEqual((edge["samples"],edge["edge_pass_samples"],edge["edge_changes"],edge["malformed"]),
                         (3,2,1,1))

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name).resolve()
        (self.root / "profiles.json").write_text("{}", encoding="utf8")
        self.ids = 0

    def receipt(self, side, fg, content, **fields):
        self.ids += 1
        stamp = f"20000101-0000{self.ids:02d}-000"
        logs = self.root / ("A-Control" if side == "A" else "B-Native") / "logs"
        logs.mkdir(exist_ok=True, parents=True)
        log = f"play-{stamp}-{fg}.log" if side == "B" else f"play-{stamp[:-4]}.log"
        (logs / log).write_text(content, encoding="utf8")
        m = dict(version=Report.PROFILE, side=side, stamp=stamp, fg=fg, status="ended", log=log,
                 settingsChanged=False, initialSettings=True, exitCode=0)
        m.update(fields)
        path = logs / f"session-{stamp}.json"
        path.write_text(json.dumps(m), encoding="utf8")
        return path

    def report(self):
        with contextlib.redirect_stdout(io.StringIO()):
            got = Report.run(self.root)
            # Rerunning must be idempotent and not double-count a session.
            self.assertEqual(Report.run(self.root), got)
        self.assertEqual(got, json.loads((self.root / "results.json").read_text(encoding="utf-8-sig")))
        return got

    def test_no_session_no_result(self):
        self.assertEqual(self.report()["sessions"], [])

    def test_matching_pairs_and_separate_render_fps(self):
        for fg in ("off", "2x"):
            for side in "AB":
                self.receipt(side, fg, trace(side, fg))
        got = self.report()
        self.assertEqual([p["fg"] for p in got["pairs"]], ["off", "2x"])
        for p in got["pairs"]:
            self.assertEqual(p["percent"]["real"], 25)
            self.assertEqual(p["percent"]["output"], 25)
            self.assertEqual(p["percent"]["calls"], -50)
            self.assertEqual(p["percent"]["p95"], -10)
        for s in got["sessions"]:
            self.assertFalse(s["issue"])
            self.assertEqual((s["windows"], s["seconds"]), (12, 60))
            self.assertEqual(s["medians"]["output"], s["medians"]["real"] * (2 if s["fg"] == "2x" else 1))
        with (self.root / "windows.csv").open(encoding="utf-8-sig", newline="") as data:
            rows = list(csv.DictReader(data))
        self.assertEqual(len(rows), 56)
        self.assertEqual(sum(bool(r["exclude"]) for r in rows), 8)

    def test_no_cross_group_matching(self):
        self.receipt("B", "off", trace("B", "off"))
        self.receipt("A", "2x", trace("A", "2x"))
        self.assertEqual(self.report()["pairs"], [])

    def test_menus_wrong_grid_lost_and_unexpected_interpolation(self):
        for side in "AB":
            for variant in [trace(side, "2x", draws=83), trace(side, "2x", render="2224x1256"),
                            trace(side, "off"), trace(side, "2x").replace("execute_calls=", "missing=")]:
                rows, _ = Report.parse(variant, side)
                self.assertEqual(Report.summarize(rows, "2x")["windows"], 0)
            rows, _ = Report.parse(trace(side, "2x"), side)
            self.assertEqual(Report.summarize(rows, "off")["windows"], 0)

    def test_unreadable_rows_and_crash_do_not_win(self):
        self.receipt("A", "2x", trace("A", "2x"))
        self.receipt("B", "2x", trace("B", "2x") + "2000-01-01T00:01:13Z ERROR GPU: 0x887A0006\n")
        self.assertIn("reason", self.report()["pairs"][0])
        self.receipt("B", "2x", trace("B", "2x") + "2000-01-01T00:01:15Z INFO KN_NATIVE_SAMPLE rev=1 frames=999\n")
        self.assertEqual(self.report()["sessions"][-1]["malformed"], 1)
        self.assertIn("reason", self.report()["pairs"][0])

    def test_old_good_result_cannot_cover_latest_fault_or_change(self):
        for side in "AB":
            self.receipt(side, "off", trace(side, "off"))
        for fields in [dict(status="running", exitCode=None), dict(exitCode=1), dict(initialSettings=False),
                       dict(settingsChanged=True), dict(log="")]:
            self.receipt("B", "off", trace("B", "off"), **fields)
            self.assertNotIn("percent", self.report()["pairs"][0])

    def test_draw_duration_and_sample_size_gates(self):
        self.receipt("A", "2x", trace("A", "2x"))
        for fields in [dict(count=13), dict(count=35), dict(draws=6500)]:
            self.receipt("B", "2x", trace("B", "2x", **fields))
            self.assertIn("reason", self.report()["pairs"][0])

    def test_read_only_live_reader(self):
        body = trace("B", "2x") + "2000-01-01T00:01:10Z INFO gpu: 5139 of 6100 MiB on the card, 44 beside it\n"
        self.receipt("B","2x",body + "2000-01-01T00:01:15Z INFO KN_NATIVE_SAMPLE rev=1 frames=",status="running",exitCode=None)
        self.receipt("A","2x",trace("A","2x"),status="running",exitCode=None,log="")
        before = sorted(self.root.rglob("*"))
        b, a = (observe.read_latest(self.root,group) for group in "BA")
        self.assertEqual(b["peak_local_mib"],5139)
        self.assertEqual(b["worst_budget_headroom_mib"],961)
        self.assertEqual(b["calls_by_queue_per_frame"],[3.0,1.0,1.0,0.0,0.0])
        self.assertEqual(b["median_fence_wait_us_frame"],48)
        self.assertEqual(b["malformed"],0)
        self.assertEqual(a["windows"],12)
        self.assertEqual(a["native_weighted_fps"],40.0)
        self.assertEqual(before,sorted(self.root.rglob("*")))

    def test_ambiguous_live_control_and_native_queue_mismatch(self):
        self.receipt("A","off",trace("A","off"),status="running",exitCode=None,log="")
        self.receipt("A","off",trace("A","off"),status="running",exitCode=None,log="")
        logs=self.root/"A-Control"/"logs"
        self.assertIsNone(observe.running_log(logs,dict(stamp="20000101-000001-000",status="running",side="A")))
        self.receipt("B","off",trace("B","off").replace("750,250,250","750,0,250"))
        self.assertTrue(observe.read_latest(self.root,"B")["queue_mismatch"])

    def test_malformed_name_and_path(self):
        m = self.receipt("A", "off", "", log="../other.log")
        with self.assertRaises(ValueError):
            Report.inspect(self.root, "A", m)
        for path in ("../a", "ok/../../escape", "/outside", "name:stream", "a\\b", "a//b"):
            with self.assertRaises(RuntimeError):
                stage.name(path)


@unittest.skipUnless(os.name == "nt", "The local inventory checks Windows file attributes")
class Inventory(unittest.TestCase):
    def test_stage_coverage_and_truncation(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder).resolve()
            pack = root / "render.pack"
            listing = root / "render.pipelines"
            head = struct.pack("<8sII", b"HUSTLER2", 1, 0)
            entry = struct.pack("<QBBHIQ24sII", 42, 1, 0, 0, 4, 72, bytes(24), 0, 0)
            pack.write_bytes(head + entry + b"test")
            row = struct.pack("<IBBQB", 11, 1, 0, 42, 0)
            listing.write_bytes(b"VICPSOS1" + row)
            self.assertEqual(stage.inventory(pack, listing)["pairs_used"], 1)
            for bad in [row[:3], row[:-1], row + b"\x00", struct.pack("<IBBQB", 11, 1, 1, 42, 0)]:
                listing.write_bytes(b"VICPSOS1" + bad)
                with self.assertRaises(RuntimeError):
                    stage.inventory(pack, listing)


@unittest.skipUnless(os.name == "nt", "Requires Windows file attributes")
class LocalRendererSwap(unittest.TestCase):
    """All files are fixtures. Neither the game's files nor a process are needed."""

    def setUp(self):
        import hotfix as hf
        self.hf = hf
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        root = Path(tmp.name).resolve()
        self.lab, self.build = root / "kit", root / "build"
        a, b, n = stage.layout(self.lab)
        source = root / "input"
        for p in (a, b):
            for name in ["logs", "temp", "cache", f"data/{stage.TID}/storage"]:
                (p / name).mkdir(parents=True)
            stage.install(p, f"data/{stage.TID}/saves/file", b"save")
            stage.install(p, f"data/{stage.TID}/settings.ini", b"settings")
            stage.install(p, "game_dir.txt", str(source).encode())
            for name in ["controls.ini", "bindings.ini"]:
                stage.install(p, name, b"local keys")
        stage.install(source, "game_scarlett_master.exe", b"fixture")
        stage.install(a, "bin/kestrel-next.exe", b"control")
        stage.install(n, "Kestrel-Native.exe", b"image")
        stage.install(self.lab, "profiles.json",
                      hf.dump(dict(version=stage.TAG, private_local_only=True, game_sha=hf.digest(b"fixture"))))
        dll = stage.install(n, "darner_native.dll", b"previous")
        receipt = stage.install(b, "built-here.json",
            hf.dump(dict(module=hf.digest(b"previous"), image=hf.digest(b"image"), local_only=True)))
        index = stage.install(self.lab, "lab-files.json",
            hf.dump(dict(hashes={p.relative_to(self.lab).as_posix(): stage.hashfile(p) for p in (dll, receipt)})))
        seal = stage.hashfile(index)
        stage.install(self.lab, ".ready", (seal + "\n").encode())
        stage.install(self.lab, "Run-A4.ps1", ("matched " + seal).encode())
        stage.install(self.build, f"native-build/{hf.platform}/release/darner_native.dll", b"KN_NATIVE_HUD deck-v2 chase-v2")
        self.original = self.files()

    def files(self):
        return {p.relative_to(self.lab): stage.hashfile(p) for p in self.lab.rglob("*") if p.is_file()}

    def swap(self, restore=False, stale=False):
        def simulate(_, args, env, log, timeout):
            is_2x = env["DARNER_FRAME_GENERATION"] == "2x"
            ui = "" if stale and not is_2x else "KN_NATIVE_UI build=deck-v2 caption=Kestrel-Next mini=eagle title_started=false"
            return (f"KN_NATIVE_CHECK ready=true title_started=false\n{ui}\n"
                    "KN_NATIVE_CAR build=chase-v2 program_count=8 title_started=false\n"
                    "KN_NATIVE_I18N build=runtime-zh-v1 scope=renderer+tools+notices title_started=false\n"
                    "KN_NATIVE_HUD policy=split-uhd-v1 enabled=" + str(is_2x).lower())
        with patch.object(self.hf, "STABLE", self.hf.digest(b"control")), \
             patch.object(self.hf, "environment", return_value={}), \
             patch.object(self.hf, "run", side_effect=simulate) as preflight, \
             contextlib.redirect_stdout(io.StringIO()):
            self.hf.update(self.lab, self.build, "trial", restore, "chase-v2")
            self.assertEqual(preflight.call_count, 2)

    def test_installs_and_restores_exact_files_including_matched_launcher(self):
        self.swap()
        seal = stage.hashfile(self.lab / "lab-files.json")
        self.assertEqual(stage.text(self.lab / ".ready").strip(), seal)
        self.assertIn(seal, stage.text(self.lab / "Run-A4.ps1"))
        self.assertNotEqual(self.original, self.files())
        self.swap(restore=True)
        self.assertEqual(self.original, self.files())

    def test_missing_ui_in_second_preflight_reverts_the_complete_swap(self):
        with self.assertRaisesRegex(RuntimeError, "Missing Kestrel window"):
            self.swap(stale=True)
        self.assertEqual(self.original, self.files())

    def latency_fixture(self):
        hf=self.hf
        path=Path(__file__).resolve().parent/"Run-Lab.ps1"
        clause=b"if($Profile.profile -ne 'nvidia'){$env:DARNER_REFLEX='off'}"
        self.assertEqual(path.read_bytes().count(clause),1)
        prior=path.read_bytes().replace(clause,b"$env:DARNER_REFLEX='off'")
        stage.install(self.lab,"Run-Lab.ps1",prior)
        pack=stage.install(self.lab,"B-Native/native/render.pack",b"existing shade1")
        fp=stage.hashfile(pack)
        for key,fields in [
            ("B-Native/built-here.json",dict(backend_patch="shade1",pack=fp)),
            ("profiles.json",dict(profile="amd",inventory={"pack_sha256":fp})),
        ]:
            p=self.lab/key
            p.write_bytes(hf.dump(dict(json.loads(p.read_bytes()),**fields)))
        k=self.lab/"lab-files.json"
        keys=["Run-Lab.ps1","B-Native/native/render.pack","profiles.json","B-Native/built-here.json","B-Native/native/darner_native.dll"]
        k.write_bytes(hf.dump({"hashes":{n:stage.hashfile(self.lab/n) for n in keys}}))
        seal=stage.hashfile(k)
        (self.lab/".ready").write_text(seal+"\n",encoding="ascii")
        (self.lab/"Run-A4.ps1").write_text("matched "+seal,encoding="ascii")
        (self.build/f"native-build/{hf.platform}/release/darner_native.dll").write_bytes(
            b"KN_NATIVE_HUD KN_NATIVE_EDGE vendor-v1 KN_NATIVE_LATENCY KN_NATIVE_AL2_SAMPLE AMD Anti-Lag 2")
        return self.files()

    def latency_swap(self,undo=False,failed=False):
        hf=self.hf
        def simulate(_,args,env,log,timeout):
            yes=str(env["DARNER_FRAME_GENERATION"]=="2x").lower()
            self.assertEqual(env["DARNER_REFLEX"],"off")
            body=("KN_NATIVE_CHECK ready=true title_started=false\n"
                  "KN_NATIVE_UI build=deck-v2 caption=Kestrel-Next mini=eagle title_started=false\n"
                  "KN_NATIVE_CAR build=chase-v2 program_count=8 title_started=false\n"
                  "KN_NATIVE_SHADE build=leaf-road-v1\n"
                  "KN_NATIVE_I18N build=runtime-zh-v1 scope=renderer+tools+notices title_started=false\n"
                  f"KN_NATIVE_EDGE build=warp-v1 enabled={yes}\n"
                  f"KN_NATIVE_HUD policy=split-uhd-v1 enabled={yes}\n")
            if not undo:
                avail="false" if failed and yes=="false" else "true"
                body+=f"KN_NATIVE_LATENCY build=vendor-v1 vendor=1002 control=antilag2 al2_available={avail} al2_requested=true active=false title_started=false\n"
            return body
        with patch.object(hf,"STABLE",hf.digest(b"control")),patch.object(hf,"stopped"), \
             patch.object(hf,"environment",return_value={}), patch.object(hf,"run",side_effect=simulate) as check, \
             contextlib.redirect_stdout(io.StringIO()):
            hf.update(self.lab,self.build,"latency1",undo,"vendor-v1" if not undo else "split-uhd-v1")
            self.assertEqual(check.call_count,2)

    def test_latency_update_restores_the_driver_override_and_both_launch_paths(self):
        old=self.latency_fixture()
        self.latency_swap()
        current=self.files()
        self.assertIn(b"$Profile.profile -ne 'nvidia'",(self.lab/"Run-Lab.ps1").read_bytes())
        self.assertEqual(sum(old[k]!=current[k] for k in old),6)
        self.latency_swap(undo=True)
        self.assertEqual(old,self.files())

    def test_latency_unavailable_on_second_path_cancels_the_whole_update(self):
        old=self.latency_fixture()
        with self.assertRaisesRegex(RuntimeError,"AMD preflight failed"):
            self.latency_swap(failed=True)
        self.assertEqual(old,self.files())

    def paired_kit(self):
        # Tiny two-entry fixture to verify selection, relocation, and rollback.
        import shade_install as pair
        import shade_pack as sp
        self.idle = self.enterContext(patch.object(pair, "stopped"))
        hf=self.hf
        keys=[sp.KEY,(sp.KEY[0]+1,3,0)]
        def kit(code):
            head=struct.pack("<8sII",b"HUSTLER2",2,0)
            index=b""
            payload=b""
            for key,body in zip(keys,[code,b'DXBCuntouched']):
                index+=sp.ENTRY.pack(*key,0,len(body),16+2*sp.ENTRY.size+len(payload),
                                     body[4:5]*24,3,0)
                payload+=b"abi"+body
            return head+index+payload
        tmp=self.build/"tmp"/"probe"
        realpack=stage.install(self.lab,pair.PACK,kit(b"DXBCbefore-code-test"))
        newpack=stage.install(tmp,pair.PACK,kit(b"DXBCafter-compile-test"))
        selected=tmp/"test"/pair.PACK
        selected.parent.mkdir(parents=True)
        sp.compare(realpack,newpack,selected)
        delta=sp.compare(realpack,selected)
        self.assertEqual(newpack.read_bytes(),selected.read_bytes())
        fp=stage.hashfile(realpack)
        newfp=stage.hashfile(selected)
        cfg=pair.read(self.lab/pair.PROFILE)
        cfg.update(profile="amd",inventory={"pack_sha256":fp})
        (self.lab/pair.PROFILE).write_bytes(hf.dump(cfg))
        stamp=pair.read(self.lab/pair.STAMP)
        stamp.update(backend_patch="rear2",pack=fp)
        (self.lab/pair.STAMP).write_bytes(hf.dump(stamp))
        (self.lab/pair.SEAL).write_bytes(hf.dump({"hashes":{k:stage.hashfile(self.lab/k) for k in [pair.PACK,pair.STAMP,pair.DLL,pair.PROFILE]}}))
        seal=stage.hashfile(self.lab/pair.SEAL)
        (self.lab/".ready").write_text(seal+"\n",encoding="ascii")
        (self.lab/pair.SIDE).write_text("matched "+seal,encoding="ascii")
        dll=stage.install(tmp/"test",pair.DLL,b"new fixture renderer")
        stage.install(tmp,"pack-selection.json",hf.dump(dict(inventory=dict(pack_sha256=newfp),old=fp,final=delta)))
        stage.install(tmp,"passed-shade.json",hf.dump(dict(module=stage.hashfile(dll),pack=newfp,original=seal,
                     base=stamp["module"],image=stamp["image"],tested=["2x","off"])))
        return pair,tmp

    def test_focus_pack_update_and_restore(self):
        pair,temp=self.paired_kit()
        before=self.files()
        with patch.object(pair,"STABLE",self.hf.digest(b"control")),patch.object(pair,"warm"),contextlib.redirect_stdout(io.StringIO()):
            pair.apply(self.lab,self.build,temp,"shade",False)
            self.assertEqual(pair.verified(self.lab)[2]["backend_patch"],"shade")
            self.assertEqual((self.lab/pair.SIDE).read_text(),"matched "+stage.hashfile(self.lab/pair.SEAL))
            pair.apply(self.lab,self.build,temp,"shade",True)
            self.assertEqual(self.files(),before)

    def test_focus_pack_failed_preparation_restores_both(self):
        pair,temp=self.paired_kit()
        before=self.files()
        with patch.object(pair,"STABLE",self.hf.digest(b"control")),patch.object(pair,"warm",side_effect=[RuntimeError("prepare failed"),None]):
            with self.assertRaisesRegex(RuntimeError,"prepare failed"):
                pair.apply(self.lab,self.build,temp,"shade",False)
        self.assertEqual(self.files(),before)

    def test_substitution_after_isolated_check_is_rejected_before_install(self):
        pair,temp=self.paired_kit()
        before=self.files()
        with patch.object(pair,"STABLE",self.hf.digest(b"control")),patch.object(pair,"warm") as warm:
            for key in [pair.DLL,pair.PACK]:
                item=temp/"test"/key
                original=item.read_bytes()
                item.write_bytes(original+b"x")
                with self.assertRaisesRegex(RuntimeError,"unverified candidate"):
                    pair.apply(self.lab,self.build,temp,"shade",False)
                self.assertEqual(self.files(),before)
                self.assertFalse((self.build/"hotfix/shade").exists())
                item.write_bytes(original)
            warm.assert_not_called()

    def test_focus_pack_rejects_unrelated_compute_change(self):
        pair,temp=self.paired_kit()
        candidate=temp/"test"/pair.PACK
        raw=candidate.read_bytes()
        self.assertTrue(raw.endswith(b"untouched"))
        candidate.write_bytes(raw[:-1]+b"x")
        with self.assertRaisesRegex(RuntimeError,"unexpected change"):
            pair.compare(self.lab/pair.PACK,candidate)

    def test_active_session_before_final_file_swap_aborts(self):
        pair,temp=self.paired_kit()
        before=self.files()
        self.idle.side_effect=RuntimeError("game session active")
        with patch.object(pair,"STABLE",self.hf.digest(b"control")),patch.object(pair,"warm") as warm:
            with self.assertRaisesRegex(RuntimeError,"game session active"):
                pair.apply(self.lab,self.build,temp,"shade",False)
            self.assertEqual(before,self.files())
            warm.assert_not_called()


if __name__ == "__main__":
    unittest.main()
