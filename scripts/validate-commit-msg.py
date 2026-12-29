#!/usr/bin/env python3
"""读取 Git 说明文件或标准输入，按文档规范第八节检查提交说明。"""

import argparse
from pathlib import Path
import re
import sys

TYPES = {
    "feat", "fix", "hotfix", "refactor", "arch", "perf", "security", "docs",
    "ops", "infra", "chore", "research", "ai", "revert", "test", "build",
}
HEADINGS = ("原因", "事项", "关联", "改动", "验证")
TITLE = re.compile(r"([a-z]+)\(([a-zA-Z0-9][a-zA-Z0-9._/-]*)\):\s*(\S.*)")
HAN = re.compile(r"[\u3400-\u9fff\U00020000-\U0002fa1f]")
SECTION = re.compile(r"(" + "|".join(HEADINGS) + r")：(.*)")
TRAILER = re.compile(r"([A-Za-z][A-Za-z-]*):\s*(.*)")
AUTO = re.compile(r'^(Merge(?:\s|$)|Revert "|(?:fixup|squash)! )')


def validate(message):
    # Git 在执行 commit-msg 后才移除模板注释。空节不能从注释或签名中取值。
    lines = [line.rstrip() for line in message.splitlines() if not line.startswith("#")]
    while lines and not lines[0]:
        lines.pop(0)
    if not lines:
        return ["提交说明为空。"]
    if AUTO.match(lines[0]):
        return []
    errors = []
    title = TITLE.fullmatch(lines[0])
    if not title or title[1] not in TYPES:
        errors.append("标题应为 type(scope): 中文摘要，类型见文档规范第八节。")
    elif not HAN.search(title[3]) or title[3] in {"修改", "更新", "调整", "优化", "完善"}:
        errors.append("请用中文概括具体改动和结果。")
    elif title[3].endswith((".", "。", "．")):
        errors.append("标题末尾请去掉句号。")
    if len(lines) < 2 or lines[1]:
        errors.append("标题与正文之间需要一个空行。")

    seen = []
    fields = {}
    in_trailers = False
    for line in lines[1:]:
        if not line:
            continue
        trailer = TRAILER.fullmatch(line)
        if trailer and (in_trailers or trailer[1].lower() in {
            "co-authored-by", "signed-off-by", "reviewed-by", "acked-by",
        }):
            in_trailers = True
            if not trailer[2].strip() or trailer[2].strip() in {"<实际协作者>", "名称"}:
                errors.append("请填写实际协作者或删除未用的签名行。")
            continue
        if in_trailers:
            errors.append("签名应位于说明末尾。")
            break
        section = SECTION.fullmatch(line)
        if section:
            seen.append(section[1])
            fields[section[1]] = [section[2].strip()]
        elif seen:
            fields[seen[-1]].append(line.strip())
        else:
            errors.append("正文请从「原因：」开始。")
            break

    if tuple(seen) != HEADINGS:
        errors.append("请依次填写「原因：」「事项：」「关联：」「改动：」「验证：」，每节一次。")
    for heading, values in fields.items():
        if not any(values):
            errors.append(f"「{heading}」缺少内容。")
        elif heading == "改动" and not any(re.match(r"^-\s+\S", row) for row in values):
            errors.append("「改动」下请用「- 」分条列出具体变化。")
    return errors


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("file", nargs="?", default="-", help="说明文件，缺省或 - 读取标准输入")
    source = parser.parse_args().file
    try:
        data = sys.stdin.buffer.read() if source == "-" else Path(source).read_bytes()
        errors = validate(data.decode("utf-8-sig"))
    except (UnicodeError, OSError):
        errors = ["无法读取提交说明，请检查文件路径和 UTF-8 编码。"]
    if errors:
        print("提交说明需调整，详见 docs/00-doc-rules.md 第八节。", file=sys.stderr)
        for error in errors:
            print(f"- {error}", file=sys.stderr)
    return int(bool(errors))


if __name__ == "__main__":
    sys.exit(main())
