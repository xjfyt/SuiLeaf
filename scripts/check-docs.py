#!/usr/bin/env python3
"""离线检查岁笺的 Markdown 文档。只用 Python 3.9+ 标准库。"""

import argparse
import os
from pathlib import Path, PureWindowsPath
import re
from urllib.parse import unquote, urlsplit


ROOT = Path(__file__).resolve().parents[1]
ENTRIES = ("README.md", "AGENTS.md", "CLAUDE.md", "docs/README.md", "docs/00-doc-rules.md")
NUMBERED = re.compile(r"[0-9]{2}-[a-z0-9]+(?:-[a-z0-9]+)*")
LINK = re.compile(
    r'(?<!\\)\[[^\]\n]*\]\(\s*(?:<([^>]+)>|((?:[^()\s]|\([^()]*\))+))'
    r'''(?:\s+(?:"[^"]*"|'[^']*'|\([^()]*\)))?\s*\)'''
)
HEADING = re.compile(r"^ {0,3}(#{1,6})\s+(\S.*)$")
PREFIX = {2: r"[一二三四五六七八九十百零]+、", 3: r"[1-9][0-9]*、"}


def prose(text):
    """保留行号，跳过围栏、缩进代码和单行代码片段。"""
    closing = None
    for number, line in enumerate(text.splitlines(), 1):
        if closing:
            if closing.fullmatch(line):
                closing = None
            continue
        opening = re.match(r"^ {0,3}(`{3,}|~{3,})", line)
        if opening:
            closing = re.compile(r" {0,3}" + opening[1] + opening[1][0] + r"*\s*")
        elif not line.startswith(("    ", "\t")):
            yield number, re.sub(r"(`+).*?\1", "示例", line)


def link_error(page, target):
    """检查内联链接的路径，忽略站外资源、查询参数和页内锚点。"""
    try:
        url = urlsplit(target)
        if url.scheme == "file" or len(url.scheme) == 1:
            return "不允许本机文件链接"
        if url.scheme or url.netloc:
            return None
        name = unquote(url.path, errors="strict")
        if not name:
            return None
        if name.startswith("/") or PureWindowsPath(name).anchor or "\\" in name:
            return "请使用仓库相对路径"
        path = (page.parent / name).resolve()
        if not path.is_relative_to(ROOT):
            return "链接越出仓库"
        if not path.exists():
            return f"链接目标不存在 {name!r}"
    except (ValueError, OSError, RuntimeError):
        return "链接路径无效"
    return None


def review(page, errors, warnings):
    rel = page.relative_to(ROOT).as_posix()
    try:
        source = page.resolve()
        if not source.is_relative_to(ROOT) or not source.is_file():
            errors.append(f"{rel} 缺失文档或路径越界")
            return
        lines = list(prose(source.read_text(encoding="utf-8-sig")))
    except (OSError, UnicodeError, RuntimeError):
        errors.append(f"{rel} 无法读取 UTF-8 文档")
        return

    for number, line in lines:
        for match in LINK.finditer(line):
            problem = link_error(page, match[1] or match[2])
            if problem:
                errors.append(f"{rel}:{number} {problem}")

    if rel.startswith(("docs/07-inspired/", "docs/08-progress/releases/")):
        return
    if rel not in ENTRIES:
        parts = page.relative_to(ROOT / "docs").with_suffix("").parts
        if page.suffix != ".md" or not all(NUMBERED.fullmatch(p) for p in parts):
            errors.append(f"{rel} 目录及文件须用两位编号、小写英文和短横线")

    previous = h1 = 0
    header = []
    for number, line in lines:
        heading = HEADING.match(line)
        if not heading:
            if previous == 1:
                header.append(line)
            continue
        level = len(heading[1])
        if level == 1:
            h1 += 1
        if level > previous + 1 or level > 5:
            warnings.append(f"{rel}:{number} 标题层级不合规 H{previous} → H{level}")
        if level in PREFIX and not re.match(PREFIX[level], heading[2]):
            warnings.append(f"{rel}:{number} 请检查 H{level} 编号及顿号")
        previous = level
    if h1 != 1:
        errors.append(f"{rel} 需要且仅允许一个 H1")
    if not any("**维护提示**" in line for line in header):
        warnings.append(f"{rel} 页首缺少维护提示")
    if not any(re.search(r"\*\*最后验证\*\*.*[0-9]{4}-[0-9]{2}-[0-9]{2}", line) for line in header):
        warnings.append(f"{rel} 页首缺少最后验证日期")


def documents(errors):
    pages = {ROOT / name for name in ENTRIES}
    docs = ROOT / "docs"

    def unreadable(_):
        errors.append("无法完整扫描 docs")

    if docs.is_symlink() or not docs.resolve().is_relative_to(ROOT):
        errors.append("docs 路径越界或指向符号链接")
        return {p for p in pages if p.parent == ROOT}
    for folder, subdirs, files in os.walk(docs, onerror=unreadable):
        directory = Path(folder)
        for name in subdirs.copy():
            path = directory / name
            if directory == docs and name in ("assets", "09-archive"):
                subdirs.remove(name)
            elif path.is_symlink() or not path.resolve().is_relative_to(ROOT):
                errors.append(f"{path.relative_to(ROOT)} 文档目录越界或指向符号链接")
                subdirs.remove(name)
        pages.update(directory / name for name in files if name.lower().endswith(".md"))
    return pages


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--strict", action="store_true", help="有警告也返回失败")
    args = parser.parse_args()
    errors, warnings = [], []
    pages = documents(errors)
    for page in sorted(pages):
        review(page, errors, warnings)
    for kind, messages in (("ERROR", errors), ("WARN", warnings)):
        for message in messages:
            print(kind, message)
    print(f"检查 {len(pages)} 页，发现 {len(errors)} 个错误，{len(warnings)} 个警告。")
    return int(bool(errors or (args.strict and warnings)))


if __name__ == "__main__":
    raise SystemExit(main())
