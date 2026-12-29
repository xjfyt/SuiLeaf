"""只使用虚构说明和临时 Git 仓库，不影响实际克隆的配置和提交历史。"""

import os
from pathlib import Path
import shutil
from subprocess import run
import sys
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]
VALIDATOR = ROOT / "scripts" / "validate-commit-msg.py"
MESSAGE = """fix(calendar): 保留同一天的多篇日记

原因：
日期相同的条目应可分别打开。
事项：日历导航
关联：无

改动：
- 日期索引按文档标识保留同日记录

验证：
待统一执行日历回归
"""


class CommitRules(unittest.TestCase):
    def check(self, text, valid):
        result = run([sys.executable, "-B", VALIDATOR], input=text.encode(),
                     capture_output=True)
        self.assertEqual(result.returncode, 0 if valid else 1, result.stderr)

    def test_valid(self):
        self.check(MESSAGE, True)
        self.check("\ufeff# 模板\r\n" + MESSAGE.replace("\n", "\r\n"), True)
        self.check(MESSAGE + "\nCo-Authored-By: 示例协作者\nSigned-off-by: 示例维护者", True)
        for title in ("Merge branch 'main'", 'Revert "title"', "fixup! title", "squash! title"):
            self.check(title, True)

    def test_rejected(self):
        for case in ("", "# 注释", "feat(ui): 标题", MESSAGE.replace("fix(", "other("),
                     MESSAGE.replace("保留同一天的多篇日记", "change title"),
                     MESSAGE.replace("保留同一天的多篇日记", "优化"),
                     MESSAGE.replace("日记\n", "日记。\n"),
                     MESSAGE.replace("关联：无", "关联：\n# 无"),
                     MESSAGE.replace("事项：日历导航", "事项："),
                     MESSAGE.replace("关联：无", "关联：无\n关联：无"),
                     MESSAGE.replace("改动：", "修改："),
                     MESSAGE.replace("- 日期", "日期"),
                     MESSAGE.replace("待统一执行日历回归", "Co-Authored-By: 示例协作者"),
                     MESSAGE + "\nCo-Authored-By: "):
            with self.subTest(case=case):
                self.check(case, False)

    def test_template_must_be_filled_in(self):
        self.check((ROOT / ".gitmessage").read_text(encoding="utf-8"), False)

    @unittest.skipUnless(shutil.which("git"), "需要 Git")
    def test_install_and_invoke_in_temporary_clone(self):
        with tempfile.TemporaryDirectory() as temporary:
            clone = Path(temporary) / "example repo"
            for name in (".githooks/commit-msg", ".gitmessage", "scripts/install-git-hooks.py",
                         "scripts/validate-commit-msg.py"):
                (clone / name).parent.mkdir(parents=True, exist_ok=True)
                shutil.copy2(ROOT / name, clone / name)
            env = {k: v for k, v in os.environ.items() if not k.startswith("GIT_")}
            env.update(GIT_CONFIG_NOSYSTEM="1", GIT_CONFIG_GLOBAL=os.devnull,
                       GIT_AUTHOR_NAME="Example", GIT_AUTHOR_EMAIL="writer@example.invalid",
                       GIT_COMMITTER_NAME="Example", GIT_COMMITTER_EMAIL="writer@example.invalid")

            def invoke(*args, valid=True):
                result = run(args, cwd=clone, env=env, capture_output=True)
                self.assertEqual(result.returncode == 0, valid, result.stderr)
                return result.stdout.strip()

            invoke("git", "init", "--quiet")
            installer = [sys.executable, "-B", "scripts/install-git-hooks.py"]
            invoke("git", "config", "--local", "commit.template", "existing")
            invoke(*installer, valid=False)
            invoke("git", "config", "--get", "core.hooksPath", valid=False)
            invoke(*installer, "--replace")
            invoke(*installer)
            self.assertEqual(invoke("git", "config", "--get", "commit.template"), b".gitmessage")
            invoke("git", "commit", "--allow-empty", "-m", "不完整", valid=False)
            invoke("git", "commit", "--allow-empty", "-m", MESSAGE)


if __name__ == "__main__":
    unittest.main()
