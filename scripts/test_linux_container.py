"""用临时仓库和模拟命令核对 Linux 容器的本地组件和离线依赖。"""

import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest


@unittest.skipUnless(os.name == "posix" and shutil.which("bash"), "需要 Bash")
class LinuxContainer(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name) / "example repo"
        tools = self.root / "scripts"
        tools.mkdir(parents=True)
        self.script = tools / "linux-container.sh"
        shutil.copy2(Path(__file__).with_name(self.script.name), self.script)
        self.plinth = self.root / "third_party/plinth"
        (self.plinth / "crates").mkdir(parents=True)
        (self.plinth / "Cargo.toml").touch()
        (self.root / "Cargo.lock").touch()
        (self.root / "Cargo.toml").touch()
        cargo = tools / "cargo"
        cargo.write_text("""#!/bin/sh
echo "$@" >> cargo-calls
[ "$*" = 'fetch --locked' ] && [ -z "$GIT_CONFIG_COUNT" ]
""", encoding="utf-8")
        cargo.chmod(0o700)
        docker = tools / "docker"
        docker.write_text("""#!/bin/sh
echo "$1" >> docker-calls
case "$1 $2" in
    'info --format') echo linux/arm64 ;;
    'image inspect') echo linux-validation ;;
    'volume inspect') echo "${5##*-}" ;;
    'run --rm') printf '%s\\n' "$@" >> arguments ;;
    *) exit 3 ;;
esac
""", encoding="utf-8")
        docker.chmod(0o700)

    def invoke(self, action):
        env = {"PATH": f"{self.script.parent}:/usr/bin:/bin", "DOCKER_HOST": "unix:///mock.sock"}
        return subprocess.run(["bash", self.script, action], cwd=self.root, env=env,
                              capture_output=True, encoding="utf-8")

    def test_fetch_only_uses_locked_manifest(self):
        result = self.invoke("--fetch")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual((self.root / "cargo-calls").read_text(), "fetch --locked\n")
        self.assertFalse((self.root / "docker-calls").exists())

    def test_reject_missing_or_linked_components_before_fetch(self):
        source = self.plinth / "crates"
        source.rmdir()
        result = self.invoke("--fetch")
        self.assertEqual(result.returncode, 1)
        self.assertIn("third_party/plinth", result.stderr)
        source.symlink_to(self.root.parent)
        result = self.invoke("--vendor-only")
        self.assertEqual(result.returncode, 1)
        self.assertIn("符号链接路径 third_party/plinth/crates", result.stderr)
        self.assertFalse((self.root / "cargo-calls").exists())
        self.assertFalse((self.root / "docker-calls").exists())

    def test_offline_release_mounts_only_the_plinth_subtree(self):
        vendor = self.root / "target/container-vendor"
        (vendor / "crates").mkdir(parents=True)
        for name in ("snapshot.lock", "config.toml", "ready"):
            (vendor / name).touch()
        (self.root / "assets").mkdir()
        (self.root / "assets/emoji.tsv").write_bytes(b"sample")
        (self.plinth.parent / "unrelated.txt").touch()
        result = self.invoke("--release")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertFalse((self.root / "cargo-calls").exists())
        args = (self.root / "arguments").read_text(encoding="utf-8").splitlines()
        self.assertEqual([arg for arg in args if "/src/third_party" in arg], [
            f"type=bind,src={self.plinth.resolve()},dst=/src/third_party/plinth,readonly"
        ])
        self.assertIn("CARGO_NET_OFFLINE=true", args)
        self.assertEqual(args[args.index("--network") + 1], "none")
