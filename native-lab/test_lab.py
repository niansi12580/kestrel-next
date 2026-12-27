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


if __name__ == "__main__":
    unittest.main()
