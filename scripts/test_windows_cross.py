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
    *) exit 3 ;;
esac
""", encoding="utf-8")
        docker.chmod(0o700)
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
