"""Small launcher regression suite. No SDK, user profiles, title or headset."""
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest
from zipfile import ZipFile

from .distribute import ROOT, SCRIPTS, audit, good_path, write_zip


class Portable(unittest.TestCase):
    def test_all_four_shortcuts_keep_their_flags_and_status(self):
        for suffix, expected in (("next", []), ("next-vr", ["-Vr"]),
                                 ("classic", ["-Classic"]), ("classic-vr", ["-Classic", "-Vr"])):
            name = "start-kestrel-" + suffix + ".cmd"
            self.assertIn(name, SCRIPTS)
            text = (ROOT / "scripts" / name).read_text("utf-8-sig")
            cmd = next(line for line in text.splitlines() if line.startswith("powershell.exe "))
            self.assertEqual(cmd.split('start-kestrel-next.ps1"')[1].split(), [*expected, "%*"])
            self.assertIn("exit /b %kn_rc%", text)

    def test_benchmark_is_classic_and_tools_off(self):
        bench = (ROOT / "scripts/bench-kestrel-next.ps1").read_text("utf-8-sig")
        self.assertIn("$launchArgs.Add('-Classic')", bench)
        self.assertIn("$launchArgs.Add('-NoStoryTools')", bench)

    def test_template_keeps_kestrel_bindings(self):
        text = (ROOT / "scripts/native-bindings.default.ini").read_text("utf-8-sig")
        values = dict(line.split(" = ", 1) for line in text.splitlines() if " = " in line)
        classic = (ROOT / "crates/kn-hle/src/modules/gameinput/mnk.rs").read_text("utf-8-sig")
        body = classic.split("const DEFAULT_BINDINGS: &str =", 1)[1].split('";', 1)[0]
        for line in body.splitlines():
            if " = " in line:
                k, v = line.split(" = ", 1)
                self.assertEqual(values[k], v)
        self.assertEqual(values["Horn"], "G")
        self.assertEqual(values["VehicleAutoCenter"], "on")
        self.assertEqual(values["RightStickMouse"], "Alt")
        self.assertEqual(values["NativeAim"], "1")
        self.assertEqual(values["NativeActions"], "1")
        self.assertEqual(values["SwitchShoulder"], "none")
        self.assertEqual(values["QuickThrow"], "none")
        self.assertEqual(len(values), sum(" = " in s for s in text.splitlines()))

    def test_upgrading_never_installs_user_profiles(self):
        self.assertIn("native-input-profile.ps1", SCRIPTS)
        for name in ("Controls.INI", "bindings.ini", "native/controls.ini", "Native/Bindings.ini",
                     "native/.kn-keyboard-v1", "native/controls.ini.before-kbm"):
            with self.subTest(name=name), self.assertRaisesRegex(ValueError, "player input profile"):
                audit({name: b"local only"}, ROOT)

    def test_known_names(self):
        for name in ("../saves", "/file", "C:/data", r"..\x", "tests//extra", "D:drive"):
            self.assertFalse(good_path(name))
        self.assertTrue(good_path("native/bin/D3D12/D3D12Core.dll"))

    def test_audit_rejects_play_data_and_debug_files(self):
        for path in ("native/data/test", "game_dir.txt", "native/prepared.json",
                     "native/bin/Kestrel-Native.exe", "native/bin/render.pack",
                     "native/bin/render.pipelines", "logs/launch.log", "native/cache/desc",
                     "bin/dump.dmp", "private.pdb", "native/vr-profile/bindings.ini"):
            with self.subTest(path=path), self.assertRaisesRegex(ValueError, "Private file"):
                audit({path: b"not for release"}, ROOT)
        with self.assertRaisesRegex(ValueError, "Duplicate paths"):
            audit({"A": b"test", "a": b"test"}, ROOT)

    def test_repeatable_zip_and_no_clobber(self):
        with tempfile.TemporaryDirectory() as folder:
            entries = {"native/defaults/bindings.ini": b"R", "README.md": b"test"}
            a, b = (Path(folder) / f for f in ("a.zip", "b.zip"))
            stamp = 1_799_000_000
            self.assertEqual(write_zip(entries, a, stamp), write_zip(dict(reversed(entries.items())), b, stamp))
            with ZipFile(a) as z:
                self.assertEqual(z.testzip(), None)
                self.assertEqual(len(z.namelist()), len(entries))
            with self.assertRaises(ValueError):
                write_zip(entries, a, stamp)

    @unittest.skipUnless(shutil.which("powershell.exe"), "Windows PowerShell")
    def test_unavailable_native_never_starts_classic_or_creates_a_save(self):
        with tempfile.TemporaryDirectory(prefix="Kestrel test ") as tmp:
            folder = Path(tmp)
            for f in ("start-kestrel-next.ps1", "start-kestrel-native.ps1"):
                shutil.copyfile(ROOT / "scripts" / f, folder / f)
            for shell in ("powershell.exe", "pwsh.exe"):
                if not shutil.which(shell):
                    continue
                for switches, expected in (([], "start-kestrel-classic.cmd"),
                                           (["-Vr"], "start-kestrel-classic-vr.cmd"),
                                           (["-VrStereo", "depth"], "start-kestrel-classic-vr.cmd")):
                    run = subprocess.run([shell, "-NoProfile", "-ExecutionPolicy", "Bypass", "-File",
                        str(folder / "start-kestrel-next.ps1"), "-DryRun", *switches], cwd=folder,
                        capture_output=True, timeout=25, check=False)
                    self.assertNotEqual(run.returncode, 0)
                    self.assertIn(expected.encode(), run.stdout)
                    self.assertNotIn(b"Missing runtime executable", run.stdout)
                    self.assertEqual({f.suffix for f in folder.iterdir()}, {".ps1"})


if __name__ == "__main__":
    unittest.main()
