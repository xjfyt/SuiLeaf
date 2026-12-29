#!/usr/bin/env python3
"""为当前系统构建岁笺，按明确清单归档，不读取笔记库和用户配置。"""

import argparse
import hashlib
import json
import os
import platform
from pathlib import Path
import plistlib
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
import zipfile

from desktop_icons import make_icon

ROOT = Path(__file__).resolve().parents[1]
TEMPLATES = ROOT / "packaging"
ICON = TEMPLATES / "assets/suileaf.svg"
APPLE_ICON = TEMPLATES / "assets/SuiLeaf.icon"
BUNDLE_ID = "io.github.xjfyt.suileaf"
PACKAGE = "suileaf-desktop"
BINARY = "suileaf"
CLI = "suileaf-cli"
SKILL = Path("skills/suileaf")
SKILL_FILES = ("SKILL.md", "agents/openai.yaml")


def run(*args, env=None):
    """只解析工具标准输出，编译诊断留在标准错误。"""
    return subprocess.check_output(args, cwd=ROOT, encoding="utf-8", env=env)


def native_build(debug, offline):
    """从 Cargo 实际产出的可执行文件及清单获取路径和版号。"""
    host = next(
        line.split()[1] for line in run("rustc", "-vV").splitlines()
        if line.startswith("host: ")
    )
    if not re.fullmatch(r"[a-zA-Z0-9_.-]+", host):
        raise ValueError("无法确认本机 Rust 目标")
    if host.endswith("-apple-darwin"):
        system = "macos"
    elif "-windows-" in host:
        system = "windows"
    elif "-linux-" in host:
        system = "linux"
    else:
        raise ValueError("此平台没有桌面打包方案")

    lock = "--frozen" if offline else "--locked"
    meta = json.loads(run("cargo", "metadata", lock, "--format-version", "1", "--no-deps"))
    package = next(p for p in meta["packages"] if p["name"] == PACKAGE)
    cli = next(p for p in meta["packages"] if p["name"] == CLI)
    binaries = {package["id"]: BINARY, cli["id"]: CLI}
    version = package["version"]
    # 根 manifest 设置了工具链。显式选择本机 target 防止配置文件悄悄交叉编译。
    args = ["cargo", "build", lock, "-p", PACKAGE, "-p", CLI, "--bin", BINARY, "--bin", CLI,
            "--target", host, "--message-format=json-render-diagnostics"]
    if not debug:
        args.append("--release")
    env = dict(os.environ, SUILEAF_ICON_PYTHON=sys.executable) if system == "windows" else None
    built = {}
    for message in map(json.loads, run(*args, env=env).splitlines()):
        name = binaries.get(message.get("package_id"))
        if (message.get("reason") == "compiler-artifact" and name
                and message.get("target", {}).get("name") == name
                and message.get("executable")):
            built[name] = Path(message["executable"])
    if built.keys() != {BINARY, CLI}:
        raise ValueError("编译未同时生成桌面程序和命令行工具")
    return built[BINARY], built[CLI], system, host, version


def check_file(path):
    """只打包非空普通文件，缺失或意外的链接一律中断。"""
    if path.is_symlink() or not path.is_file() or not path.stat().st_size:
        raise ValueError(f"打包需要非空普通文件 {path.name}")


def copy_skill(root):
    """只收录明列的 Skill 说明与元数据，避免把本机配置一起打包。"""
    for name in SKILL_FILES:
        relative = SKILL / name
        if any((ROOT / parent).is_symlink() for parent in relative.parents):
            raise ValueError("Skill 源目录不能是符号链接")
        source = ROOT / relative
        check_file(source)
        target = root / relative
        target.parent.mkdir(parents=True, exist_ok=True)
        with source.open("rb") as src, target.open("xb") as dst:
            shutil.copyfileobj(src, dst)


def copy_exe(binary, dest):
    """仅复制可执行文件，避免把同目录的数据和调试工件放入包。"""
    check_file(binary)
    dest.parent.mkdir(parents=True, exist_ok=True)
    with binary.open("rb") as source, dest.open("xb") as target:
        shutil.copyfileobj(source, target)
    dest.chmod(0o755)


def compile_apple_icon():
    """用 Xcode 编译分层图标。仅接收与目标图标一致的资源目录。"""
    minimum = "11.0" if platform.machine() == "arm64" else "10.12"
    with tempfile.TemporaryDirectory(prefix="suileaf-icon-") as folder:
        out = Path(folder)
        info = out / "partial.plist"
        subprocess.run([
            "/usr/bin/xcrun", "--sdk", "macosx", "actool", APPLE_ICON,
            "--compile", out, "--platform", "macosx", "--target-device", "mac",
            "--minimum-deployment-target", os.environ.get("MACOSX_DEPLOYMENT_TARGET") or minimum,
            "--app-icon", APPLE_ICON.stem, "--output-partial-info-plist", info,
            "--output-format", "human-readable-text", "--warnings", "--errors",
        ], check=True, capture_output=True, timeout=90)
        metadata = plistlib.loads(info.read_bytes())
        if metadata.get("CFBundleIconName") != APPLE_ICON.stem:
            raise ValueError("actool 未输出指定的主图标")
        catalog = (out / "Assets.car").read_bytes()
        if not catalog.startswith(b"BOMStore"):
            raise ValueError("分层资源目录格式不符")
        return catalog


def macos_icons(resources, props):
    """保留旧版全尺寸 ICNS。原生分层资源通过独立的图标名称加载。"""
    make_icon(ICON, resources / props["CFBundleIconFile"])
    if sys.platform != "darwin":
        return
    try:
        catalog = compile_apple_icon()
    except (FileNotFoundError, ValueError, plistlib.InvalidFileException,
            subprocess.SubprocessError) as error:
        print(f"分层图标编译失败，沿用 ICNS 图标（{type(error).__name__}）。", file=sys.stderr)
        return
    with (resources / "Assets.car").open("xb") as output:
        output.write(catalog)
    props["CFBundleIconName"] = APPLE_ICON.stem


def macos_bundle(binary, cli, version, output):
    """生成含图标的本机应用，签名校验通过后才进入归档。"""
    app = output / "SuiLeaf.app"
    contents = app / "Contents"
    resources = contents / "Resources"
    resources.mkdir(parents=True)
    props = plistlib.loads((TEMPLATES / "macos/Info.plist").read_bytes())
    if props["CFBundleIdentifier"] != BUNDLE_ID or props["CFBundleExecutable"] != BINARY:
        raise ValueError("macOS 应用身份或执行文件与包定义不符")
    short = version.split("-", 1)[0].split("+", 1)[0]
    props.update(CFBundleShortVersionString=short, CFBundleVersion=short)
    macos_icons(resources, props)
    with (contents / "Info.plist").open("xb") as stream:
        plistlib.dump(props, stream)
    copy_exe(binary, contents / "MacOS" / BINARY)
    helper = contents / "Helpers" / CLI
    copy_exe(cli, helper)
    copy_skill(resources)
    # 先签名嵌套代码，再封装含 Skill 资源的应用。
    for item in (helper, app):
        subprocess.run(["/usr/bin/codesign", "--force", "--sign", "-", "--timestamp=none", item],
                       check=True)
    subprocess.run(["/usr/bin/codesign", "--verify", "--strict", "--deep", app], check=True)
    return app


def desktop_layout(binary, cli, system, version, output):
    if system == "macos":
        return macos_bundle(binary, cli, version, output)
    app = output / "SuiLeaf"
    app.mkdir()
    if system == "linux":
        copy_exe(binary, app / BINARY)
        copy_exe(cli, app / CLI)
        icons = app / "share/icons/hicolor/scalable/apps"
        applications = app / "share/applications"
        icons.mkdir(parents=True)
        applications.mkdir(parents=True)
        shutil.copyfile(ICON, icons / f"{BUNDLE_ID}.svg")
        shutil.copy(TEMPLATES / "linux" / f"{BUNDLE_ID}.desktop", applications)
    elif system == "windows":
        copy_exe(binary, app / "SuiLeaf.exe")
        copy_exe(cli, app / f"{CLI}.exe")
        make_icon(ICON, app / "SuiLeaf.ico")
    else:
        raise ValueError("无法识别桌面平台")
    copy_skill(app)
    return app


def sha256(path):
    digest = hashlib.sha256()
    with path.open("rb") as stream:
        for block in iter(lambda: stream.read(1024 * 1024), b""):
            digest.update(block)
    return digest.hexdigest()


def package(binary, cli, system, version, name, directory):
    """独占创建目标目录。校验文件最后生成，失败后可用新目录重试。"""
    output = directory / name
    output.mkdir(parents=True, exist_ok=False)
    app = desktop_layout(binary, cli, system, version, output)
    extras = [TEMPLATES / "使用说明.txt"]
    extras.extend(p for p in (ROOT / "LICENSE", ROOT / "NOTICE") if p.is_file())
    for source in extras:
        shutil.copy(source, output if system == "macos" else app)

    members = [app]
    if system == "macos":
        members.extend(output / p.name for p in extras)
    if system == "linux":
        archive = output / f"{name}.tar.gz"

        def owner(entry):
            entry.uid = entry.gid = 0
            entry.uname = entry.gname = ""
            return entry

        with tarfile.open(archive, "x:gz", format=tarfile.PAX_FORMAT) as target:
            target.add(app, arcname=app.name, filter=owner)
    else:
        archive = output / f"{name}.zip"
        with zipfile.ZipFile(archive, "x", compression=zipfile.ZIP_DEFLATED) as target:
            for member in members:
                files = sorted(member.rglob("*")) if member.is_dir() else [member]
                for path in files:
                    if path.is_file():
                        target.write(path, arcname=path.relative_to(output).as_posix())
    with (output / "SHA256SUMS.txt").open("x", encoding="ascii", newline="\n") as stream:
        stream.write(f"{sha256(archive)}  {archive.name}\n")
    return archive


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--offline", action="store_true", help="只使用已缓存的锁定依赖")
    parser.add_argument("--debug", action="store_true", help="打包本地开发版本")
    parser.add_argument("--out-dir", type=Path, default=ROOT / "dist", help="产物的父目录")
    args = parser.parse_args()
    try:
        binary, cli, system, host, version = native_build(args.debug, args.offline)
        name = f"SuiLeaf-{version}-{host}" + ("-debug" if args.debug else "")
        print(package(binary, cli, system, version, name, args.out_dir.resolve()))
        return 0
    except FileExistsError:
        print("目标已存在，保留已有内容。请用 --out-dir 指定新的父目录。", file=sys.stderr)
    except (OSError, ValueError, subprocess.SubprocessError, StopIteration,
            KeyError, tarfile.TarError, zipfile.BadZipFile) as exc:
        print(f"打包未完成。请检查工具链、依赖与输出目录。{exc}", file=sys.stderr)
    return 1


if __name__ == "__main__":
    raise SystemExit(main())
