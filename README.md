# 岁笺 · SuiLeaf

> **维护提示** — 产品入口、构建条件和验证状态发生变化时同步更新。
> **最后验证** — 2026-12-30（预览版说明与构建依赖核对，平台验证结果单独记录）

岁笺是一款本地优先的个人日记和 Markdown 笔记应用，支持在同一份日记旁记录收支，也能维护一张自定义月表。无需注册。不开启同步即可写作、查询和备份。没有 Web 客户端、AI 服务或协作服务器。

[查看 SuiLeaf 公开预览版](https://github.com/xjfyt/SuiLeaf/releases)。请按系统和芯片架构选择文件，下载后核对 SHA-256。macOS 预览包采用临时签名，未经 Apple 公证。Windows 预览包未签名。首次试用请使用资料副本。

## 一、从一次记录开始

新设备直接打开本机笔记库。想在打开时核验身份，可在设置里启用主密码和设备支持的系统验证。使用加密备份或同步前需要先设置主密码，之后仍可在本机选择免密。

在一篇文档下继续写子文档，笔记本和文档都可以选择表情图标。按 ⌘P 或 Ctrl+P 查找笔记，右击所需位置打开操作菜单。新日记按年、月归档，每一层都能写正文。可把常用的笔记设为日记模板。输入 `[[` 查找笔记或日期，在「双向链接」中查看来处和去向。普通表格随正文编辑，数据表可重复引用、筛选和计算。月末在收支表按分类或日期筛选，查看当前小计和全表合计。一个日期可以保留多篇日记。独立加锁的记录在常规搜索、汇总和明文导出中隐藏。

- [首次使用与换机](docs/02-getting-started/01-first-use.md)　[隐私与同步配置](docs/03-config/01-privacy.md)
- [思源导入](docs/04-modules/03-import.md)　[表格与公式](docs/04-modules/02-tables.md)　[备份与恢复](docs/04-modules/05-backup.md)
- [界面与交互](docs/01-overview/02-interface.md)　[当前进度与限制](docs/08-progress/01-status.md)　[文档中心](docs/README.md)

外观默认跟随设备，支持浅蓝白、深色和四种强调色。同步、导入、备份和外观集中在设置里。配置好独立的 S3 存储后，可按设备开启前台自动同步。

如需请外部助手整理资料，桌面包附带[本机命令行](docs/10-developer-api/03-cli.md)和可选的 [SuiLeaf Skill](skills/suileaf/SKILL.md)。它们不会自动启动或连接模型。使用时限定来源副本与目标库，先核对迁移预览。外部工具接收到的信息可能离开本机。

开发中的数据格式请先用副本核对。保留独立的原始资料、加密备份和离线恢复码。单篇密码另行保管。

## 二、运行桌面端

准备 Git、Rust 1.100.1、Python 3.9+ 和系统原生编译工具。从 0.1.1 起，CPUI、Markdown 和排版等十个组件的[可编辑源码](third_party/plinth/crates/)随仓库提供。构建无需另行克隆 Folio 或配置 GitHub 令牌。具体平台工具见[构建说明](docs/06-build/00-overview.md)。

```sh
git clone https://github.com/xjfyt/SuiLeaf.git
cd SuiLeaf
python3 scripts/install-git-hooks.py
cargo run --locked -p suileaf-desktop
```

在开发环境指定绝对路径 `SUILEAF_HOME` 即可隔离桌面库。桌面源码共用 Windows、macOS、Linux 宿主，移动端通过同一个 Rust 库工作。

| 桌面 | iOS | Android |
| --- | --- | --- |
| [Rust 与 CPUI](docs/11-hosts/01-desktop/01-overview.md) | [SwiftUI 与 UIKit](docs/11-hosts/02-ios/01-overview.md) | [Kotlin 原生界面](docs/11-hosts/03-android/01-overview.md) |

## 三、参与开发

从[架构与数据流](docs/01-overview/01-architecture.md)和[开发指引](AGENTS.md)开始。使用合成数据，避免将真实笔记、截图、日志、设备凭据和构建产物放入仓库。提交说明采用[中文事项格式](docs/00-doc-rules.md)，代码、对应测试和受影响文档一起维护。

## 四、许可与源码

SuiLeaf 采用 [GPL-3.0-or-later](LICENSE) 许可。上游项目及版权声明见 [NOTICE](NOTICE)。构建依赖由 [Cargo.lock](Cargo.lock) 锁定，本地组件源自 [Folio 的固定提交](https://github.com/xjfyt/Folio/tree/2842af6c902d2eae5ae17f980b5484eef1493dc6)，具体来源和第三方许可见[依赖说明](docs/07-inspired/01-sources.md)。
