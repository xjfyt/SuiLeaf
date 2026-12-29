"""用临时仓库和模拟命令核对交叉构建的边界，不调用本机 Docker 或 Cargo。"""

import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest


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
    'run --rm') printf '%s\\n' "$@" >> arguments ;;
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

    def test_mount_only_emoji_catalog_read_only(self):
        assets = self.root / "assets"
        assets.mkdir()
        catalog = assets / "emoji.tsv"
        catalog.write_text("自然\t🌱\t幼苗\n", encoding="utf-8")
        (assets / "unrelated.txt").touch()
        result = self.invoke("--check")
        self.assertEqual(result.returncode, 0, result.stderr)
        args = (self.root / "arguments").read_text(encoding="utf-8").splitlines()
        self.assertEqual([arg for arg in args if "/assets" in arg], [
            f"type=bind,src={catalog.resolve()},dst=/work/assets/emoji.tsv,readonly"
        ])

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
