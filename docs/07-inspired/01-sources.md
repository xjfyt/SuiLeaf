# 参考项目和依赖边界

> **维护提示** — 更新依赖版本、复用代码或准备分发时复核许可和第三方声明。
> **最后验证** — 2026-12-30（依赖清单、来源和许可说明核对）
> **对应实现** — [Cargo 工作区](../../Cargo.toml) · [锁定依赖](../../Cargo.lock)

## 一、代码依赖

从 0.1.1 起，SuiLeaf 在 [third_party/plinth/crates/](../../third_party/plinth/crates/) 维护十个本地组件，覆盖核心类型、CPUI、表情、国际化、Markdown、渲染、富文本、语法、主题和排版。它们源自 Folio 的 [`2842af6c902d2eae5ae17f980b5484eef1493dc6`](https://github.com/xjfyt/Folio/tree/2842af6c902d2eae5ae17f980b5484eef1493dc6)，该工作区声明 GPL-3.0-or-later。构建只读取本仓中的组件源码。升级时核对输入法、渲染接口和构建依赖。库格式、笔记保护、同步、备份与移动桥接由岁笺的 Rust 工作区维护。

存储依赖 SQLCipher、Argon2 和认证加密库，传输通过 HTTPS 与 AWS 签名库。版本见锁文件。移动原生代码另有系统和构建依赖。SuiLeaf 采用 [GPL-3.0-or-later](../../LICENSE) 许可，版权声明见 [NOTICE](../../NOTICE)。分发前核对各项依赖的许可和署名，并在发布页提供对应源码与构建说明。

## 二、交互和兼容性参考

- [思源笔记](https://github.com/siyuan-note/siyuan/tree/44355b20959fb68dae34639cb940563c0486c399) 采用 AGPL。关注日期导航、普通表格、数据库列和文档的离线兼容。采用独立 Rust 导入逻辑。
- [Outline](https://github.com/outline/outline/tree/797cab9c9d9536d06c08d2c34d103e1150c535ee) 此版本采用 BSL 1.1。参考正文编辑、临时筛选、视图和列菜单交互。仓库不包含其服务端或协作组件。
- 移动平台使用系统输入法处理选词与编辑，五端共用保存、加密和明细查询逻辑。移动端未移植桌面窗口层。
