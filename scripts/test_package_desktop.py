"""用临时合成程序核对包内清单、权限、签名失败和目标碰撞。"""

from contextlib import redirect_stderr
import io
from pathlib import Path
import hashlib
import json
import os
import plistlib
import subprocess
import tarfile
import tempfile
import unittest
from unittest.mock import patch
import zipfile

import package_desktop as desktop


class DesktopPackages(unittest.TestCase):
    def setUp(self):
        sandbox = tempfile.TemporaryDirectory()
        self.addCleanup(sandbox.cleanup)
        self.root = Path(sandbox.name)
        self.binary = self.root / "suileaf"
        self.binary.write_bytes(b"synthetic executable")
        self.cli = self.root / "suileaf-cli"
        self.cli.write_bytes(b"synthetic helper")
        self.cli_package = dict(id="cli-id", name="suileaf-cli", version="1.2.3")
        self.cli_artifact = dict(reason="compiler-artifact", package_id=self.cli_package["id"],
                                 target=dict(name="suileaf-cli"), executable=str(self.cli))
        (self.root / "unrelated.data").write_bytes(b"unrelated")

    def package(self, system):
        with patch.object(desktop, "make_icon",
                          side_effect=lambda source, output: output.write_bytes(b"icon")):
            result = desktop.package(self.binary, self.cli, system, "1.2.3-test", system, self.root)
        digest = hashlib.sha256(result.read_bytes()).hexdigest()
        self.assertEqual((result.parent / "SHA256SUMS.txt").read_text(encoding="ascii"),
                         f"{digest}  {result.name}\n")
        prefix = "" if system == "macos" else "SuiLeaf/"
        for name in ("LICENSE", "NOTICE"):
            with self.subTest(system=system, notice=name):
                if system == "linux":
                    with tarfile.open(result, "r:gz") as bundle:
                        data = bundle.extractfile(prefix + name).read()
                else:
                    with zipfile.ZipFile(result) as bundle:
                        data = bundle.read(prefix + name)
                self.assertEqual(data, (desktop.ROOT / name).read_bytes())
        return result

    def check_skill(self, read, name="SuiLeaf/"):
        for path in ["skills/suileaf/SKILL.md", "skills/suileaf/agents/openai.yaml"]:
            self.assertEqual(read(name + path), (desktop.ROOT / path).read_bytes())

    def test_linux_tarball(self):
        path = self.package("linux")
        with tarfile.open(path, "r:gz") as bundle:
            self.assertIn(f"SuiLeaf/share/applications/{desktop.BUNDLE_ID}.desktop",
                          bundle.getnames())
            self.assertIn(f"SuiLeaf/share/icons/hicolor/scalable/apps/{desktop.BUNDLE_ID}.svg",
                          bundle.getnames())
            self.assertIn("SuiLeaf/使用说明.txt", bundle.getnames())
            self.assertEqual(bundle.extractfile("SuiLeaf/suileaf").read(), self.binary.read_bytes())
            self.assertEqual(bundle.extractfile("SuiLeaf/suileaf-cli").read(), self.cli.read_bytes())
            self.check_skill(lambda name: bundle.extractfile(name).read())
            if os.name != "nt":
                for name in ("SuiLeaf/suileaf", "SuiLeaf/suileaf-cli"):
                    self.assertTrue(bundle.getmember(name).mode & 0o111)
            self.assertFalse(any("unrelated" in name for name in bundle.getnames()))
            self.assertTrue(all(item.uid == item.gid == 0 and not item.uname and not item.gname
                                for item in bundle.getmembers()))

    def test_windows_zip_and_exclusive_output(self):
        path = self.package("windows")
        with zipfile.ZipFile(path) as bundle:
            self.assertIsNone(bundle.testzip())
            self.assertEqual(bundle.read("SuiLeaf/SuiLeaf.exe"), self.binary.read_bytes())
            self.assertEqual(bundle.read("SuiLeaf/suileaf-cli.exe"), self.cli.read_bytes())
            self.check_skill(bundle.read)
            self.assertEqual(bundle.read("SuiLeaf/SuiLeaf.ico"), b"icon")
            self.assertIn("SuiLeaf/使用说明.txt", bundle.namelist())
            self.assertFalse(any("unrelated" in name for name in bundle.namelist()))
        original = path.read_bytes()
        self.binary.write_bytes(b"second build")
        with self.assertRaises(FileExistsError):
            self.package("windows")
        self.assertEqual(path.read_bytes(), original)

    @patch("package_desktop.sys.platform", "darwin")
    @patch("package_desktop.compile_apple_icon", return_value=b"BOMStore+layers")
    @patch("package_desktop.subprocess.run")
    def test_signed_macos_layout(self, execute, artwork):
        path = self.package("macos")
        artwork.assert_called_once_with()
        sign_helper, sign_app, verify = [call.args[0] for call in execute.call_args_list]
        app = path.parent / "SuiLeaf.app"
        self.assertIn("--sign", sign_helper)
        self.assertEqual(sign_helper[-1], app / "Contents/Helpers/suileaf-cli")
        self.assertIn("--sign", sign_app)
        self.assertEqual(sign_app[-1], app)
        self.assertIn("--verify", verify)
        self.assertIn("--deep", verify)
        self.assertIn("--strict", verify)
        self.assertEqual(verify[-1], app)
        with zipfile.ZipFile(path) as bundle:
            prefix = "SuiLeaf.app/Contents/"
            props = plistlib.loads(bundle.read(prefix + "Info.plist"))
            self.assertEqual(props["CFBundleIdentifier"], desktop.BUNDLE_ID)
            self.assertEqual(props["CFBundleVersion"], "1.2.3")
            self.assertEqual(props["CFBundleIconName"], desktop.APPLE_ICON.stem)
            self.assertEqual(bundle.read(prefix + "Resources/Assets.car"), b"BOMStore+layers")
            executable = prefix + "MacOS/" + props["CFBundleExecutable"]
            helper = prefix + "Helpers/suileaf-cli"
            self.assertEqual(bundle.read(executable), self.binary.read_bytes())
            self.assertEqual(bundle.read(helper), self.cli.read_bytes())
            self.check_skill(bundle.read, prefix + "Resources/")
            self.assertIn(prefix + "Resources/" + props["CFBundleIconFile"], bundle.namelist())
            if os.name != "nt":
                for name in (executable, helper):
                    self.assertTrue(bundle.getinfo(name).external_attr >> 16 & 0o111)
            self.assertIn("使用说明.txt", bundle.namelist())

    @patch("package_desktop.sys.platform", "darwin")
    @patch("package_desktop.compile_apple_icon", side_effect=subprocess.CalledProcessError(1, "actool"))
    @patch("package_desktop.subprocess.run")
    def test_macos_without_icon_composer(self, sign, _):
        warning = io.StringIO()
        with redirect_stderr(warning):
            path = self.package("macos")
        self.assertIn("沿用 ICNS", warning.getvalue())
        self.assertEqual(sign.call_count, 3)
        with zipfile.ZipFile(path) as bundle:
            prefix = "SuiLeaf.app/Contents/"
            props = plistlib.loads(bundle.read(prefix + "Info.plist"))
            self.assertNotIn("CFBundleIconName", props)
            self.assertNotIn(prefix + "Resources/Assets.car", bundle.namelist())
            self.assertEqual(bundle.read(prefix + "Resources/SuiLeaf.icns"), b"icon")

    def test_icon_composer_source_and_output(self):
        spec = json.loads((desktop.APPLE_ICON / "icon.json").read_text(encoding="utf-8"))
        images = [layer["image-name"] for group in spec["groups"] for layer in group["layers"]]
        self.assertEqual(images, ["Pen.svg", "Nib.svg", "Text.svg"])
        for image in images:
            self.assertTrue((desktop.APPLE_ICON / "Assets" / image).is_file())

        def simulate(arguments, **options):
            self.assertTrue(options["check"])
            self.assertIn(desktop.APPLE_ICON, arguments)
            self.assertTrue(desktop.APPLE_ICON.is_absolute())
            stage = arguments[arguments.index("--compile") + 1]
            info = arguments[arguments.index("--output-partial-info-plist") + 1]
            (stage / "Assets.car").write_bytes(self.catalog)
            info.write_bytes(plistlib.dumps({"CFBundleIconName": self.primary}))

        self.catalog, self.primary = b"BOMStore+assets", desktop.APPLE_ICON.stem
        with patch("package_desktop.subprocess.run", side_effect=simulate):
            self.assertEqual(desktop.compile_apple_icon(), self.catalog)
            self.catalog = b""
            with self.assertRaises(ValueError):
                desktop.compile_apple_icon()
            self.catalog, self.primary = b"BOMStore", "Other"
            with self.assertRaises(ValueError):
                desktop.compile_apple_icon()

    @patch("package_desktop.compile_apple_icon", return_value=b"BOMStore+layers")
    @patch("package_desktop.subprocess.run", side_effect=subprocess.CalledProcessError(1, "codesign"))
    def test_signing_failure_never_generates_checksum(self, _, artwork):
        with self.assertRaises(subprocess.CalledProcessError):
            self.package("macos")
        self.assertFalse(list((self.root / "macos").glob("*.zip")))
        self.assertFalse((self.root / "macos/SHA256SUMS.txt").exists())

    @patch("package_desktop.run")
    def test_build_selects_matching_target_and_locked_metadata(self, run):
        host = "aarch64-apple-darwin"
        package = dict(id="desktop-id", name="suileaf-desktop", version="1.2.3")
        artifact = dict(reason="compiler-artifact", package_id=package["id"],
                        target=dict(name="suileaf"), executable=str(self.binary))
        run.side_effect = [
            f"host: {host}\n",
            json.dumps(dict(packages=[package, self.cli_package])),
            "\n".join(json.dumps(value) for value in [
                dict(artifact, package_id="other-id", executable="unknown"),
                self.cli_artifact,
                artifact,
            ]),
        ]
        info = desktop.native_build(debug=False, offline=True)
        self.assertEqual(info, (self.binary, self.cli, "macos", host, package["version"]))
        self.assertIn("--frozen", run.call_args_list[1].args)
        self.assertIn("--frozen", run.call_args_list[2].args)
        self.assertIn("--release", run.call_args_list[2].args)
        self.assertEqual(run.call_args_list[2].args.count("suileaf-cli"), 2)
        self.assertIsNone(run.call_args_list[2].kwargs["env"])

    @patch("package_desktop.run")
    def test_unrelated_artifact_cannot_replace_helper(self, run):
        package = dict(id="desktop-id", name="suileaf-desktop", version="1.2.3")
        artifact = dict(reason="compiler-artifact", package_id=package["id"],
                        target=dict(name="suileaf"), executable=str(self.binary))
        run.side_effect = [
            "host: aarch64-apple-darwin\n",
            json.dumps(dict(packages=[package, self.cli_package])),
            json.dumps(artifact) + "\n" + json.dumps(dict(self.cli_artifact, package_id="other")),
        ]
        with self.assertRaises(ValueError):
            desktop.native_build(debug=True, offline=True)

    def test_empty_cli_stops_packaging(self):
        self.cli.write_bytes(b"")
        with self.assertRaises(ValueError):
            self.package("windows")
        self.assertFalse((self.root / "windows/SHA256SUMS.txt").exists())

    def test_only_named_skill_files(self):
        for name in ("LICENSE", "NOTICE"):
            (self.root / name).write_bytes(b"synthetic notice")
        skill = self.root / "skills/suileaf"
        (skill / "agents").mkdir(parents=True)
        for name in ("SKILL.md", "agents/openai.yaml", "unrelated", "agents/unrelated"):
            (skill / name).write_bytes(b"synthetic")
        with patch.object(desktop, "ROOT", self.root):
            path = self.package("windows")
        with zipfile.ZipFile(path) as bundle:
            self.assertFalse(any("unrelated" in name for name in bundle.namelist()))

    @unittest.skipIf(os.name == "nt", "符号链接需要额外权限")
    def test_linked_skill_source_refuses_packaging(self):
        target = self.root / "skills/suileaf"
        target.mkdir(parents=True)
        (target / "SKILL.md").write_bytes(b"synthetic")
        (target / "agents").symlink_to(self.root, target_is_directory=True)
        (self.root / "openai.yaml").write_bytes(b"unrelated")
        with patch.object(desktop, "ROOT", self.root), self.assertRaises(ValueError):
            self.package("linux")
        self.assertFalse((self.root / "linux/SHA256SUMS.txt").exists())

    @patch("package_desktop.run")
    def test_windows_build_provides_icon_python_only_to_cargo_build(self, run):
        package = dict(id="desktop-id", name="suileaf-desktop", version="1.2.3")
        artifact = dict(reason="compiler-artifact", package_id=package["id"],
                        target=dict(name="suileaf"), executable=str(self.binary))
        run.side_effect = [
            "host: x86_64-pc-windows-msvc\n",
            json.dumps(dict(packages=[package, self.cli_package])),
            json.dumps(artifact) + "\n" + json.dumps(self.cli_artifact),
        ]
        desktop.native_build(debug=True, offline=True)
        self.assertNotIn("env", run.call_args_list[1].kwargs)
        env = run.call_args_list[2].kwargs["env"]
        self.assertEqual(env["SUILEAF_ICON_PYTHON"], desktop.sys.executable)


if __name__ == "__main__":
    unittest.main()
