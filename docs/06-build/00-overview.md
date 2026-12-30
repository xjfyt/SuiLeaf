# 构建、校验与桌面打包

> **对应代码** — [Rust 工具链](../../rust-toolchain.toml)、[依赖表](../../Cargo.toml)、[打包脚本](../../scripts/package_desktop.py)、[持续集成](../../.github/workflows/ci.yml)
> **维护提示** — 修改工具链、依赖修订、应用标识、打包清单或工作流权限时更新。
> **最后验证** — 2026-12-30（核对本地组件与持续集成范围。实际构建与设备验证见进度记录）

## 一、获取依赖

从项目根目录执行命令。Rust 1.100.1 由 rustup 管理。开发机需要 Git、Python 3.9+ 和 C 编译工具链。从 0.1.1 起，十个 Plinth 组件随仓库提供。Cargo 按本地路径读取 [third_party/plinth/crates/](../../third_party/plinth/crates/)，可以直接修改和编译。克隆本仓或解压对应源码包后请保留这个目录，无需准备其他 Git 仓库或访问令牌。

| 目标 | 额外条件 | 主要入口 |
| --- | --- | --- |
| macOS | Xcode 命令行工具与 SDK，使用系统 CommonCrypto | [桌面宿主](../11-hosts/01-desktop/01-overview.md) |
| Windows | 本机构建使用 Visual Studio C++ 桌面开发组件、MSVC 工具链、Windows SDK、Strawberry Perl。使用 PowerShell 构建，确认 `perl -MIPC::Cmd -MLocale::Maketext::Simple -e 1` 通过。安装了多个 Perl 时，可将 `OPENSSL_SRC_PERL` 指向 Strawberry Perl 的可执行文件。另可在本地 Linux 容器中构建 GNU 版 | [桌面宿主](../11-hosts/01-desktop/01-overview.md) · [Windows 交叉构建](02-windows-cross.md) |
| Linux | C/C++ 工具链、Perl、pkg-config、fontconfig、Wayland、X11、xkbcommon 与中文字体 | [桌面宿主](../11-hosts/01-desktop/01-overview.md) |
| iOS | macOS、Xcode 和对应 Apple Rust 目标 | [iOS 宿主](../11-hosts/02-ios/01-overview.md) |
| Android | JDK、Android SDK、NDK 和对应 Android Rust 目标 | [Android 宿主](../11-hosts/03-android/01-overview.md) |

在 Ubuntu 24.04 环境准备依赖时，可安装以下软件包。

```sh
sudo apt-get update
sudo apt-get install -y build-essential pkg-config perl libfontconfig1-dev libxkbcommon-dev libwayland-dev libx11-dev libxcb1-dev fonts-noto-cjk
```

联网预取锁定依赖后，后续构建可断网。若获取失败，检查 crates.io 的网络连接并核对锁文件。遇到本地路径缺失时，请检查源码包是否完整。

```sh
rustup toolchain install 1.100.1 --profile minimal --component rustfmt,clippy
cargo fetch --locked
cargo build --frozen -p suileaf-desktop -p suileaf-cli --bin suileaf --bin suileaf-cli
```

单独验证组件时，从项目根目录运行 `cargo test --manifest-path third_party/plinth/Cargo.toml --workspace --locked`。子工作区的锁文件只用于组件测试。应用构建使用根目录的锁文件。`third_party/plinth/VERSION` 记录导入的上游版本，供翻译示例读取。SuiLeaf 版本由根清单管理。

## 二、统一验证

依赖已预取时执行以下检查。Windows 可用 `python` 替代 `python3`。应用测试仅使用隔离目录、合成笔记和本地测试服务。

```sh
python3 scripts/check-docs.py --strict
python3 -B -m unittest discover -s scripts -p 'test_*.py'
cargo fmt --all -- --check
cargo test --workspace --frozen
```

桌面归档单测检查三种目录结构、命令行工具、Skill 文件清单、中文文件名、图标容器、可执行位、校验值、签名失败和重复目标。它使用合成程序和模拟签名。真机需单独验证首次打开、中文输入、字体回退、锁定恢复及关闭后再启动。手机还应按各宿主文档执行 SDK 构建、签名和真机测试。

准备 Linux ARM64 容器验证时，本机 Docker 须通过 Unix 套接字提供 Linux ARM64 引擎。首次联网获取工具镜像和依赖，其余测试与打包在断网容器中执行。在仓库根目录执行以下命令，先用 `cargo fetch --locked` 预取依赖，再构建调试包。

```sh
scripts/linux-container.sh --fetch
scripts/linux-container.sh --debug
```

[Linux 容器脚本](../../scripts/linux-container.sh)的 `--vendor-only` 仅准备离线缓存，供[Windows x64 交叉构建](02-windows-cross.md)复用。镜像准备和交叉编译分别使用 `scripts/windows-cross.sh --prepare`、`scripts/windows-cross.sh --debug`。这些命令不验证 Windows 真机运行。

## 三、打包本机桌面应用

在目标操作系统直接运行以下命令。一个 Cargo 构建同时生成窗口程序和[本地命令行工具](../../crates/suileaf-cli/)，按包标识和目标名核对可执行文件。版号取自桌面 crate，目标取自本机 Rust 工具链。默认使用 release 配置，`--debug` 生成开发包。缺少依赖缓存时先预取，或移除 `--offline` 允许 Cargo 拉取锁定依赖。

```sh
python3 scripts/package_desktop.py --offline
```

输出在 `dist/SuiLeaf-<版号>-<本机目标>[-debug]/`。每次构建独占一个新目录。若目标已存在，可加 `--out-dir dist/second` 选择新的父目录。归档成功后才生成 `SHA256SUMS.txt`。中断后保留目录排查，不要分发缺少校验文件的包。

| 系统 | 生成物 | 检查重点 |
| --- | --- | --- |
| macOS | `SuiLeaf.app` 和 ZIP，包标识 `io.github.xjfyt.suileaf`，工具在 `Contents/Helpers/suileaf-cli` | `codesign --verify --strict --deep SuiLeaf.app`，解压后复查可执行位。使用临时签名，未做 Developer ID 签名或公证 |
| Windows | 含 `SuiLeaf.exe`、`suileaf-cli.exe` 和独立 `SuiLeaf.ico` 的 ZIP | 解压后在资源管理器中确认程序图标，双击运行。此流程不做 Authenticode 签名 |
| Linux | 包含 `SuiLeaf/suileaf`、`SuiLeaf/suileaf-cli`、桌面入口和 SVG 图标的 tar.gz | 解压后在 `SuiLeaf` 目录运行 `./suileaf`，分别检查 X11 和 Wayland。验证目标环境的 glibc 和系统库兼容性 |

在输出目录核对校验值。macOS 使用 `shasum -a 256 -c SHA256SUMS.txt`，Linux 使用 `sha256sum -c SHA256SUMS.txt`，Windows 使用 `Get-FileHash -Algorithm SHA256 -Path ./*.zip` 并对照清单。校验和用于发现损坏，仍需核实来源。打包脚本只读取指定的程序、图标、系统元数据、中文说明、Skill 文件和仓库内已有的许可说明，不扫描本机配置目录。

[迁移与整理 Skill](../../skills/suileaf/SKILL.md)只随包提供，不会自动注册、启动或授权。macOS 将 `SKILL.md` 和 `agents/openai.yaml` 置于 `SuiLeaf.app/Contents/Resources/skills/suileaf/`，先对命令行工具签名，再签整个应用并递归验证。Windows 与 Linux 放在解压后的 `SuiLeaf/skills/suileaf/`。命令行工具加 `--help` 可离线检查帮助，无须指定笔记库。Linux 容器逐个只读挂载这两份文件，打包后检查两个程序的动态库和工具的帮助输出。

独立菜单安装仅针对 Linux。将 `suileaf` 放在桌面会话的可执行路径中，将解压目录内 `share/applications` 和 `share/icons` 的文件按相对路径复制到用户数据目录中。遇到同名文件先核对已有安装。默认数据目录为 `~/.local/share`，若设置了 `XDG_DATA_HOME` 则使用该目录。

## 四、应用图标与回退资源

五端应用图标使用蓝色渐变底、斜放的白色笔和两道圆端笔画。显示名称为 `SuiLeaf`。以[通用 SVG](../../packaging/assets/suileaf.svg)的 128 点画板为准，保留笔尖与笔杆间的留白。回退光栅器支持不透明 RGB、从画板顶部到底部的双端渐变，以及由 `M`、`L`、`C`、`Z` 组成的绝对坐标闭合路径。

macOS 与 iOS 共用 [SuiLeaf.icon](../../packaging/assets/SuiLeaf.icon)。笔杆、笔尖和两道笔画分为三层，在 1024 像素画布上使用同一套矢量坐标。玻璃高光和投影由系统生成。修改后请用 Xcode 的 Icon Composer 查看小尺寸、深色、浅色和着色外观。图标构建流程参考 [Apple Icon Composer 文档](https://developer.apple.com/documentation/xcode/creating-your-app-icon-using-icon-composer)。

- macOS 打包时用 Xcode 的 `actool` 生成 `Assets.car`。确认资源名为 `SuiLeaf` 后，才在签名前写入 `CFBundleIconName`。同时将通用 SVG 转为全尺寸 `SuiLeaf.icns`，供旧系统使用。若开发工具不支持分层资源，脚本输出警告，仅使用 ICNS。
- iOS 通过 Xcode 工程编译分层图标。通用 SVG 更新后执行 `python3 -B mobile/ios/package-icon.py` 重新生成不透明方形备用图。详见 [iOS 图标与构建](../11-hosts/02-ios/01-overview.md)。
- Android 的[矢量图标](../../mobile/android/app/src/main/res/drawable/ic_suileaf.xml)与通用 SVG 保持相同的 128 点画板、路径顺序及填色。
- Windows 打包时，[构建脚本](../../crates/suileaf-desktop/build.rs)使用打包命令传入的 Python 3.9+ 解释器，从同一 SVG 生成 16 至 256 像素的十档图标。MSVC 使用 Windows SDK 的 `rc.exe`，GNU 使用 MinGW 的 `windres`。在非标准安装目录可分别用 `RC` 或 `WINDRES` 指定工具路径。普通 `cargo build` 和 `cargo test` 不启用图标生成，无须为此安装 Python。
- Linux 直接使用通用 SVG。修改图标后运行 `python3 -B -m unittest discover -s scripts -p 'test_*.py'` 核对打包脚本、iOS 备用图像素和 Android 矢量路径。

在 macOS 应用包所在目录执行以下核验，检查默认图标名称、兼容文件与资源目录。仅使用 ICNS 回退时，预期名称字段和分层资源目录缺省。

```sh
plutil -p SuiLeaf.app/Contents/Info.plist
ls -l SuiLeaf.app/Contents/Resources
SuiLeaf.app/Contents/Helpers/suileaf-cli --help
codesign --verify --strict --deep SuiLeaf.app
```

## 五、持续集成范围

- 推送到主分支、向主分支提交 PR 或手动触发时，检查文档、脚本与 Rust 格式。推送和 PR 还校验提交说明。
- PR 和非主分支手动任务仅执行源码检查。主分支推送和主分支手动任务默认在 Linux 运行工作区测试。构建任务直接使用仓库中的 Plinth 组件，预取其余锁定依赖后离线编译，无需跨仓凭据。
- 在主分支手动启用 `package_all` 时，Linux、macOS 和 Windows 分别执行测试和打包。工作流保留归档与校验文件三天。
- 工作流只读代码，不自动打标签或发布。核验文件和校验值后，按授权手动发布。构建、系统签名、公证、真机与升级验收分开记录。移动端按各宿主文档独立验证。

工作流的权限和第三方动作固定版本参考 [GitHub Actions 安全使用说明](https://docs.github.com/en/actions/reference/security/secure-use)。
