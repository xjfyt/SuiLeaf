"""用临时仓库和模拟命令核对交叉构建的边界，不调用本机 Docker 或 Cargo。"""

import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest
import zipfile


class WindowsIcon(unittest.TestCase):
    def test_build_script_emits_binary_ico(self):
        generator = Path(__file__).with_name("desktop_icons.py").resolve()
        with tempfile.TemporaryDirectory() as out:
            ico = subprocess.check_output(
                [sys.executable, "-I", "-B", generator, "--windows-ico"], cwd=out
            )
            self.assertEqual(ico[:6], b"\x00\x00\x01\x00\x0a\x00")
            self.assertEqual(list(Path(out).iterdir()), [])


@unittest.skipUnless(os.name == "posix" and shutil.which("sh"), "需要 POSIX shell")
class WindowsCross(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name) / "example repo"
        tools = self.root / "scripts"
        tools.mkdir(parents=True)
        self.script = tools / "windows-cross.sh"
        shutil.copy2(Path(__file__).with_name(self.script.name), self.script)
        docker = tools / "docker"
        docker.write_text("""#!/bin/sh
echo "$@" >> calls
case "$1 $2" in
    'info --format') echo linux ;;
    'image inspect') [ "$3" = --format ] || exit 1; echo windows-cross ;;
    'build --tag') cat > Dockerfile ;;
    'volume inspect') echo "${5##*-}" ;;
    'run --rm')
        printf '%s\\n' "$@" >> arguments
        for argument in "$@"; do
            case "$argument" in
                type=bind,src=*,dst=/export)
                    out=${argument#type=bind,src=}
                    out=${out%,dst=/export}
                    printf desktop > "$out/suileaf.exe"
                    printf helper > "$out/suileaf-cli.exe"
                    ;;
            esac
        done
        ;;
    *) exit 3 ;;
esac
""", encoding="utf-8")
        docker.chmod(0o700)
        vendor = tools / "linux-container.sh"
        vendor.write_text('#!/bin/sh\n[ "$1" = --vendor-only ]\n', encoding="utf-8")
        vendor.chmod(0o700)
        self.calls = self.root / "calls"

    def invoke(self, *args, host="unix:///mock.sock"):
        env = {"PATH": f"{self.script.parent}:/usr/bin:/bin", "DOCKER_HOST": host}
        return subprocess.run(["sh", self.script, *args], cwd=self.root, env=env,
                              capture_output=True, encoding="utf-8")

    def test_refuse_remote_docker(self):
        result = self.invoke("--debug", host="tcp://example.invalid:1234")
        self.assertEqual(result.returncode, 1)
        self.assertIn("本机 Docker", result.stderr)
        self.assertFalse(self.calls.exists())

    def test_invalid_profile_never_starts_docker(self):
        self.assertEqual(self.invoke("--undeclared").returncode, 2)
        self.assertEqual(self.invoke("--debug", "--release").returncode, 2)
        self.assertFalse(self.calls.exists())

    def test_prepare_sends_only_dockerfile(self):
        result = self.invoke("--prepare")
        self.assertEqual(result.returncode, 0, result.stderr)
        calls = self.calls.read_text(encoding="utf-8")
        self.assertRegex(calls, r"(?m)^build --tag [^ ]+ -$")
        self.assertNotIn(str(self.root.resolve()), calls)
        self.assertNotIn("run ", calls)
        dockerfile = (self.root / "Dockerfile").read_text(encoding="utf-8")
        self.assertIn("rustup target add x86_64-pc-windows-gnu", dockerfile)

    def test_refuse_linked_output(self):
        (self.root / "dist").symlink_to(self.root.parent, target_is_directory=True)
        result = self.invoke("--release")
        self.assertEqual(result.returncode, 1)
        self.assertIn("符号链接路径 dist", result.stderr)
        self.assertNotIn("run ", self.calls.read_text(encoding="utf-8"))

    def test_mount_only_required_assets_read_only(self):
        plinth = self.root / "third_party/plinth"
        (plinth / "crates").mkdir(parents=True)
        (plinth / "Cargo.toml").touch()
        (plinth.parent / "unrelated.txt").touch()
        assets = self.root / "assets"
        assets.mkdir()
        catalog = assets / "emoji.tsv"
        catalog.write_text("自然\t🌱\t幼苗\n", encoding="utf-8")
        (assets / "unrelated.txt").touch()
        icon = self.root / "packaging/assets/suileaf.svg"
        icon.parent.mkdir(parents=True)
        icon.touch()
        (icon.parent / "unrelated.svg").touch()
        generator = self.root / "scripts/desktop_icons.py"
        generator.touch()
        result = self.invoke("--check")
        self.assertEqual(result.returncode, 0, result.stderr)
        args = (self.root / "arguments").read_text(encoding="utf-8").splitlines()
        self.assertIn("SUILEAF_ICON_PYTHON=python3", args)
        self.assertIn("WINDRES=x86_64-w64-mingw32-windres", args)
        self.assertEqual([arg for arg in args if "/work/third_party" in arg], [
            f"type=bind,src={plinth.resolve()},dst=/work/third_party/plinth,readonly"
        ])
        self.assertCountEqual([arg for arg in args if any(
            path in arg for path in ("/work/assets", "/work/packaging", "/work/scripts")
        )], [
            f"type=bind,src={catalog.resolve()},dst=/work/assets/emoji.tsv,readonly",
            f"type=bind,src={icon.resolve()},dst=/work/packaging/assets/suileaf.svg,readonly",
            f"type=bind,src={generator.resolve()},dst=/work/scripts/desktop_icons.py,readonly",
        ])

    def test_package_both_exports_and_skill_on_host(self):
        scripts = self.script.parent
        shutil.copy2(Path(__file__).with_name("package_desktop.py"), scripts)
        (scripts / "desktop_icons.py").write_text(
            'def make_icon(source, dest): dest.write_bytes(b"icon")\n', encoding="utf-8"
        )
        for name in ("LICENSE", "NOTICE", "assets/emoji.tsv", "packaging/assets/suileaf.svg", "packaging/使用说明.txt",
                     "skills/suileaf/SKILL.md", "skills/suileaf/agents/openai.yaml"):
            item = self.root / name
            item.parent.mkdir(exist_ok=True, parents=True)
            item.write_bytes(b"sample")
        cargo = scripts / "cargo"
        cargo.write_text(
            """#!/bin/sh
[ "$1" = metadata ] || exit 1
echo '{"packages":[{"name":"suileaf-desktop","version":"1.2.3"}]}'
""", encoding="utf-8")
        cargo.chmod(0o700)
        result = self.invoke("--debug")
        self.assertEqual(result.returncode, 0, result.stderr)
        args = (self.root / "arguments").read_text(encoding="utf-8")
        self.assertNotIn("/work/skills", args)
        self.assertIn("-p suileaf-cli", args)
        self.assertIn("--bin suileaf-cli", args)
        self.assertIn("for name in suileaf.exe suileaf-cli.exe", args)
        (archive,) = (self.root / "dist").rglob("*.zip")
        with zipfile.ZipFile(archive) as bundle:
            self.assertEqual(bundle.read("SuiLeaf/SuiLeaf.exe"), b"desktop")
            self.assertEqual(bundle.read("SuiLeaf/suileaf-cli.exe"), b"helper")
            self.assertEqual(bundle.read("SuiLeaf/LICENSE"), b"sample")
            self.assertEqual(bundle.read("SuiLeaf/NOTICE"), b"sample")
            self.assertEqual(bundle.read("SuiLeaf/skills/suileaf/SKILL.md"), b"sample")
            self.assertEqual(bundle.read("SuiLeaf/skills/suileaf/agents/openai.yaml"), b"sample")

    def test_refuse_linked_icon_inputs(self):
        for path in ("packaging/assets/suileaf.svg", "scripts/desktop_icons.py"):
            with self.subTest(path=path):
                source = self.root / path
                source.parent.mkdir(parents=True, exist_ok=True)
                source.symlink_to(self.script)
                result = self.invoke("--check")
                self.assertEqual(result.returncode, 1)
                self.assertIn(f"符号链接路径 {path}", result.stderr)
                self.assertNotIn("run ", self.calls.read_text(encoding="utf-8"))
                source.unlink()

    def test_refuse_linked_components(self):
        for path in ("third_party", "third_party/plinth", "third_party/plinth/crates",
                     "third_party/plinth/Cargo.toml"):
            with self.subTest(path=path):
                source = self.root / path
                source.parent.mkdir(parents=True, exist_ok=True)
                source.symlink_to(self.root.parent)
                result = self.invoke("--check")
                self.assertEqual(result.returncode, 1)
                self.assertIn(f"符号链接路径 {path}", result.stderr)
                self.assertNotIn("run ", self.calls.read_text(encoding="utf-8"))
                source.unlink()

    def test_refuse_missing_or_non_file_catalog(self):
        for kind in ("missing", "directory"):
            with self.subTest(kind=kind):
                if kind == "directory":
                    (self.root / "assets/emoji.tsv").mkdir(parents=True)
                result = self.invoke("--debug")
                self.assertEqual(result.returncode, 1)
                self.assertIn("assets/emoji.tsv", result.stderr)
                self.assertNotIn("run ", self.calls.read_text(encoding="utf-8"))

    def test_refuse_linked_assets_or_catalog(self):
        outside = self.root.parent / "emoji.tsv"
        outside.touch()
        assets = self.root / "assets"
        assets.symlink_to(outside.parent, target_is_directory=True)
        for link in ("assets", "assets/emoji.tsv"):
            with self.subTest(link=link):
                if link == "assets/emoji.tsv":
                    assets.unlink()
                    assets.mkdir()
                    (assets / "emoji.tsv").symlink_to(outside)
                result = self.invoke("--check")
                self.assertEqual(result.returncode, 1)
                self.assertIn(f"符号链接路径 {link}", result.stderr)
                self.assertNotIn("run ", self.calls.read_text(encoding="utf-8"))
