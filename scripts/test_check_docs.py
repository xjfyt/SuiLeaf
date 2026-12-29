"""用独立目录验证文档检查脚本及命令行退出状态。"""

from pathlib import Path
import shutil
import subprocess
import sys
from tempfile import TemporaryDirectory
import unittest


PAGE = """# 标题

> **维护提示** — 功能变更后更新
> **最后验证** — 2026-12-29

## 一、概述

### 1、用法

"""


class CheckDocsTests(unittest.TestCase):
    def setUp(self):
        sandbox = TemporaryDirectory()
        self.addCleanup(sandbox.cleanup)
        self.root = Path(sandbox.name) / "仓库"
        self.script = self.root / "scripts/check-docs.py"
        self.script.parent.mkdir(parents=True)
        shutil.copyfile(Path(__file__).with_name("check-docs.py"), self.script)
        for file in ("README.md", "AGENTS.md", "CLAUDE.md", "docs/README.md", "docs/00-doc-rules.md"):
            self.write(file)

    def write(self, file, content=PAGE):
        path = self.root / file
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(content, encoding="utf-8")

    def check(self, status, *args):
        result = subprocess.run(
            [sys.executable, "-X", "utf8", str(self.script), *args],
            cwd=self.root.parent, capture_output=True, encoding="utf-8", timeout=10,
        )
        self.assertEqual(result.stderr, "")
        self.assertEqual(result.returncode, status, result.stdout)
        return result.stdout

    def test_local_and_remote_links(self):
        self.write("docs/assets/a b(1).png", "")
        self.write("docs/01-notes/01-intro.md", PAGE + """
[首页](../../README.md?lang=zh#标题) [站外](https://example.org) [本页](#概述)
![配图](../assets/a%20b(1).png "标题") [文件](<../assets/a b(1).png>)
`[示例](missing.md)`
    [代码](ignored)
~~~~rust
# 字符串
[示例](missing.md)
~~~~
````markdown
```
[示例](missing.md)
````
""")
        self.write("docs/09-archive/2026-12-29-record.md", "# 快照")
        self.write("docs/assets/sample.md", "# 示例")
        self.check(0, "--strict")

    def test_missing_files_and_invalid_names(self):
        self.write("docs/01-Notes/unlisted.md", PAGE + "![图](missing.png)")
        self.write("docs/01-notes/02-text.md", PAGE + "# 重复一级标题")
        (self.root / "CLAUDE.md").unlink()
        output = self.check(1)
        for token in ("CLAUDE.md", "两位编号", "missing.png", "一个 H1"):
            self.assertIn(token, output)

    def test_reference_and_release_pages_still_check_links(self):
        self.write("docs/07-inspired/projects/sample.md", "[参考](absent.md)")
        self.write("docs/08-progress/releases/RELEASE_NOTES_0.1.md", "[链接](absent.md)")
        output = self.check(1, "--strict")
        self.assertEqual(output.count("absent.md"), 2)
        self.assertNotIn("两位编号", output)

    def test_strict_only(self):
        self.write("AGENTS.md", "# 标题\n### 示例\n## 说明\n")
        for output in (self.check(0), self.check(1, "--strict")):
            for token in ("维护提示", "最后验证", "层级", "H2 编号", "H3 编号"):
                self.assertIn(token, output)

    def test_local_paths_cannot_escape(self):
        self.write("../outside.md")
        self.write("docs/README.md", PAGE + """
[上级](../%2E%2E/outside.md) [绝对地址](/README.md)
[文件](file:///README.md) [本地盘](C:/README.md)
""")
        output = self.check(1)
        self.assertIn("越出仓库", output)
        self.assertIn("仓库相对路径", output)
        self.assertEqual(output.count("不允许本机文件链接"), 2)

    def test_symlinked_page_and_link_cannot_escape(self):
        self.write("../outside.md", PAGE + "[私有](hidden.md)")
        try:
            (self.root / "docs/01-link.md").symlink_to(self.root.parent / "outside.md")
        except OSError:
            self.skipTest("此环境不允许创建符号链接")
        self.write("docs/README.md", PAGE + "[链接](01-link.md)")
        output = self.check(1)
        self.assertIn("路径越界", output)
        self.assertIn("越出仓库", output)
        self.assertNotIn("hidden.md", output)


if __name__ == "__main__":
    unittest.main()
