#!/usr/bin/env python3
"""为当前克隆安装提交说明钩子和模板，仅修改本仓库 Git 配置。"""

import argparse
from pathlib import Path
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
CONFIG = {"core.hooksPath": ".githooks", "commit.template": ".gitmessage"}


def git(*args):
    return subprocess.run(["git", *args], cwd=ROOT, capture_output=True,
                          encoding="utf-8", errors="replace")


def init(replace):
    for path in (".githooks/commit-msg", "scripts/validate-commit-msg.py", ".gitmessage"):
        if not (ROOT / path).is_file():
            raise ValueError(f"缺少 {path}，请检查当前克隆。")
    root = git("rev-parse", "--show-toplevel")
    if root.returncode or Path(root.stdout.strip()).resolve() != ROOT:
        raise ValueError("请确认本项目位于独立的 Git 仓库中。")

    # 先核对两个配置，避免一个生效后才发现另一个要覆盖既有配置。
    for key, target in CONFIG.items():
        old = git("config", "--get", key)
        if old.returncode not in (0, 1):
            raise ValueError(f"无法读取 {key}。")
        if old.returncode == 0 and old.stdout.strip() != target and not replace:
            raise ValueError(f"已有自定义 {key}，若要在本仓库覆盖请添加 --replace。")

    for key, target in CONFIG.items():
        if git("config", "--local", "--replace-all", key, target).returncode:
            raise ValueError(f"无法设置 {key}，请检查本地 Git 配置和写权限。")
        current = git("config", "--get", key)
        if current.returncode or current.stdout.strip() != target:
            raise ValueError(f"{key} 未生效，请检查当前工作树的 Git 配置。")
        print(f"{key} = {target}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--replace", action="store_true",
                        help="允许本仓库覆盖已有钩子目录与提交模板配置")
    try:
        init(parser.parse_args().replace)
    except (OSError, ValueError) as exc:
        print(exc, file=sys.stderr)
        sys.exit(1)
