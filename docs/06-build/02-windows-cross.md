# 交叉构建 Windows x64 桌面包

> **对应代码** — [交叉构建脚本](../../scripts/windows-cross.sh)、[离线依赖准备](../../scripts/linux-container.sh)、[桌面打包](../../scripts/package_desktop.py)
> **维护提示** — Rust 工具链、容器镜像、依赖缓存、目标架构或归档清单变更时复核。
> **最后验证** — 2026-12-29（模拟 Docker 和 Cargo 验证两个程序及 Skill 的归档清单。实际交叉构建见进度记录，未在 Windows 运行）

## 一、准备本机环境

在 macOS 或 Linux 开发机上安装 Git、Bash、Python 3.9+、Rust 1.100.1 和 Docker。使用本地 Unix 套接字连接 Linux 容器引擎。编译容器最多使用 2 个 CPU 和 5 GiB 内存。Windows 原生 MSVC 构建见[构建与打包](00-overview.md)。

从仓库根目录运行下列命令。通过宿主机的 Git 凭据助手获取锁定的 Folio 修订。若已有包含该修订的本地 Folio 仓库，可以将第一步换成 `SUILEAF_FOLIO=../Folio scripts/linux-container.sh --fetch`。

```sh
cargo fetch --locked
scripts/windows-cross.sh --prepare
scripts/windows-cross.sh --debug
```

`--prepare` 只准备工具镜像，首次构建也会自动执行。镜像含 Rust、Windows GNU 标准库、MinGW-w64、Python 3 和 NASM。准备工具和预取依赖需要联网。构建镜像时只传入 Dockerfile。实际编译使用断网容器，只读挂载工作区清单、锁文件、`crates/` 和离线依赖，不挂载主目录或 Git 凭据。

容器还按文件只读挂载表情词表 `assets/emoji.tsv`、[图标生成器](../../scripts/desktop_icons.py)和[应用图标](../../packaging/assets/suileaf.svg)。脚本通过 `SUILEAF_ICON_PYTHON` 指定容器内的解释器，使用 `x86_64-w64-mingw32-windres` 将 ICO 编译成 COFF 资源。所有中间文件均写入 Cargo 的 `OUT_DIR`。

## 二、选择构建范围

| 命令参数 | 验证范围 | 结果 |
| --- | --- | --- |
| `--check` | 使用 `cargo check --workspace --all-targets` 检查 Windows 目标的工作区代码与测试代码 | 无可执行文件，不运行测试 |
| `--debug` 或省略参数 | 编译并链接 Windows x64 桌面程序和命令行工具，关闭调试符号与增量编译 | 生成带 `-debug` 后缀的开发包 |
| `--release` | 使用 Cargo 的 release 配置编译并链接同一目标 | 生成未签名的优化包 |

脚本调用 `scripts/linux-container.sh --vendor-only` 复用 `target/container-vendor/`。如果上次准备中断或锁文件已变更，先确认没有其他容器使用缓存，将旧目录另存到新位置，再预取依赖并重试。Docker 构建卷按仓库路径和用户隔离。缓存与卷含私有依赖和中间产物，均应留在本机。

## 三、核对交付物

链接完成后，脚本逐个检查 `suileaf.exe` 和 `suileaf-cli.exe` 的 PE 文件架构与导入表。窗口程序还须有图标资源节 `.rsrc`。若资源节缺失或发现需要额外的 MinGW、OpenSSL 或 SQLite 运行库，会停止打包。检查仅覆盖列出的依赖，Windows 上仍须实际启动。

容器仅导出两个程序。宿主从仓库按清单加入 `skills/suileaf/SKILL.md` 与 `skills/suileaf/agents/openai.yaml`，无需将 Skill 目录挂载到交叉编译容器。

脚本最后打印 ZIP 路径。归档与 `SHA256SUMS.txt` 位于 `dist/windows-x64.<随机串>/SuiLeaf-<版号>-x86_64-pc-windows-gnu[-debug]/`。在对应目录用 `shasum -a 256 -c SHA256SUMS.txt` 或 `sha256sum -c SHA256SUMS.txt` 核对校验和，再用 `unzip -tq ./*.zip` 检查归档。

将整个 ZIP 解压到 Windows 测试机，在隔离账户中启动 `SuiLeaf/SuiLeaf.exe`，用 PowerShell 执行 `.\SuiLeaf\suileaf-cli.exe --help` 核对命令行入口。使用合成笔记，按[五端验收](../05-maintenance/02-acceptance.md)复核中文输入、落盘、重新解锁和退出重启。交叉构建不执行 Windows 测试，不含 Authenticode 签名。MSVC 构建、系统兼容性与发行验收分别记录。
