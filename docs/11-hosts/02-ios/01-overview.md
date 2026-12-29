# iOS 客户端

> **对应代码** — [Xcode 工程](../../../mobile/ios/SuiLeaf.xcodeproj/project.pbxproj)、[Swift 宿主](../../../mobile/ios/SuiLeaf)、[Rust 接口](../../../crates/suileaf-bridge/include/suileaf_bridge.h)
> **维护提示** — 系统要求、登录、桥接、资料目录、锁定时机或文件授权改变时更新。
> **最后验证** — 2026-12-29（多级文档与图标交互已实现，模拟器复核中）

## 一、首次使用

首次启动输入一次至少 8 个字符的主密码，点「创建笔记库」，也可以从加密备份或 S3 恢复。输入时可临时查看密码。离线恢复码只在新建后显示一次，请与加密备份分开保管。单篇密码独立管理。

打开笔记库后即可写作。标题和正文均可直接输入。右上角新建笔记会先保存当前内容，再切换到空白页。保存失败时原稿仍在。新建时标题处显示「未命名文档」，输入名称后按回车转到正文，也可以直接输入正文。没有输入的空页不会写入笔记库。

| 操作 | 入口 |
| --- | --- |
| 找到笔记 | 左上角打开「文档」，搜索标题、正文或标签，筛选收藏和独立加锁项 |
| 整理笔记本 | 在目录内直接输入名称创建空本。点笔记本右侧加号在本内新建笔记，长按名称或左滑原位改名。仅由历史路径推导的目录不能直接改名 |
| 新建子文档 | 轻点文档右侧加号，或打开文档后在「更多」里选「新建子文档」。点箭头展开、收起，点标题打开。已保存的子文档可以继续添加下一级 |
| 设置图标 | 轻点目录中的文档图标，或在编辑器的「更多」中选「添加图标」。选择后可点标题前的图标更换，或恢复默认 |
| 写日记 | 从更多菜单打开「今日日记」，或在日记日历选择日期。可续写、同日再写一篇、看往年同日和当日收支 |
| 插入表格 | 用编辑工具栏新建或选取表格，正文保存为 `![[table:ID]]`。轻点引用打开表格笔记，按视图筛选、排序、分组和汇总 |
| 记一笔 | 从笔记插入收支账本或添加收支记录。文档目录内可直接打开账本及既有表格笔记 |
| 调整外观与隐私 | 从「文档 → 更多与筛选 → 设置」管理设备外观、快捷解锁、空闲锁定和数据迁移 |

新日记第一次保存时才会建立「日记」笔记本、年文档和月文档。同一日期可保存多篇。年份和月份文档可以填写正文和更名。已有日记仍按原位置打开。子文档通过上级文档的标识关联，改标题不会改变层级。若创建期间上级已变更，保留草稿，可另存为独立副本。子文档不会继承上级的单篇密码。上级被加锁、删除或出现冲突时，可访问的子文档仍可单独找到。

[文档树](../../../mobile/ios/SuiLeaf/Library/NotebookIndex.swift)支持逐层展开。进入目录时自动展开正在编辑的文档所在分支，检索时直接列出命中项。[图标选择器](../../../mobile/ios/SuiLeaf/Editor/NoteIconPicker.swift)使用随应用打包的[本地图标目录](../../../assets/emoji.tsv)，支持按分类、中英文关键词和表情查找，搜索内容不写入设备偏好。

普通笔记和表格笔记出现在同一文档列表，普通笔记排在前面。顶部日历按钮用于按日期查看日记。「更多与筛选」中可新建表格和导入 CSV。已保存且含表格引用的未加锁笔记再次打开时先显示阅读预览，点「编辑」切回原文。表格独立存储，单篇密码不会自动保护被引用的表格。

在笔记正文中单独输入 `/` 调出常用块。原生文本框处理拼音候选、选区和撤销。编辑器以 Markdown 原文保存，预览使用本地解析，支持常用标题、列表、引用、围栏代码、普通表格、本地图片、笔记引用和数据表入口。未解析的扩展会保留源码，数学排版和 Mermaid 图形不在此宿主内绘制。远程图片不会自动下载。编辑普通表的筛选或排序只改变当前预览。

[外观组件](../../../mobile/ios/SuiLeaf/App/Glass.swift) 以 iOS 27.3 为设计基准。iOS 26 及以上使用系统 Liquid Glass 按钮、操作组与工具栏。文字、表格和密码输入区保留不透明底色。iOS 17–18 回退到系统按钮与材料，开启「降低透明度」时自定义浮层改为实色。界面适应系统字号。通过[外观设置](../../../mobile/ios/SuiLeaf/App/Appearance.swift)选择跟随系统、浅色或深海 Abyss，强调色有蓝、青、紫、玫瑰四种。两项偏好由 Rust 核心保存在库旁的 `vault.appearance.json`，仅含两个枚举值，锁定时也能读取。[山水旭日插画](../../../mobile/ios/SuiLeaf/App/MistyPeaks.swift) 由 SwiftUI Canvas 在设备上绘制。

## 二、本机资料与锁定

- [应用模型](../../../mobile/ios/SuiLeaf/App/SuiModel.swift) 在应用沙盒的 `Library/Application Support/SuiLeaf/vault` 打开加密库。宿主为上级目录请求系统文件保护和排除系统备份。换机前请专门导出加密备份。
- [桥接层](../../../mobile/ios/SuiLeaf/App/Bridge.swift) 在后台串行队列调用进程内 Rust 服务。主线程仅更新界面。返回字串用完交还 Rust。锁库时撤销会话许可，晚到结果不得更新下一次会话。
- [编辑器](../../../mobile/ios/SuiLeaf/Editor) 停止输入约 850 毫秒后提交有变化的正文，关闭前等待保存。没有输入时不创建空记录。版本冲突和写入失败需保留草稿，可重试或另存副本。
- [设备快捷解锁](../../../mobile/ios/SuiLeaf/App/DeviceUnlock.swift) 需要用户主动开启，先验证库密码和系统生物识别。主密码只存入此设备绑定当前生物特征集的钥匙串项。关闭后删除该项。改变系统生物识别、移除设备密码或无法认证时应使用主密码。
- [隐私遮罩](../../../mobile/ios/SuiLeaf/App/PrivacyController.swift) 在窗口不活跃时盖住应用，切后台、系统数据即将不可用或空闲超时时尝试保存并锁定。默认空闲时间为 5 分钟，可在设置中修改。独立锁定的笔记不参加全文检索和日历聚合。
- 表单尚未确认保存、笔记写入失败或核心拒绝锁定时，保留当前页面和进程内会话，遮罩要求重新验证主密码。此时资料库仍在内存中。请返回确认保存或取消表单，再点「立即锁定」。系统强行终止进程会丢失尚未写入的输入。

## 三、同步和文件

进入「文档 → 更多与筛选 → 设置 → 同步、备份与迁移」。S3 连接必须指定独立目录。首次配置需要核对授权范围与条件写能力，使用专属测试前缀执行探测，不向原思源目录写入。同步凭据由 Rust 核心在本机加密库保管。设备在前台且联网时按自动同步设置请求核心检查，活跃任务按状态轮询。切后台不保证继续上传，重新打开后确认云端状态。

在[冲突中心](../../../mobile/ios/SuiLeaf/Sync/ConflictCenter.swift)逐个载入候选版本，核对后指定保留项。如果两台设备为同一篇笔记设置了不同密码，请打开「各版本使用不同密码」，为每个版本填写相应的原密码。留空的版本使用默认密码。确认采用后，所选版本使用上方的最终密码。修改密码输入会清除已载入的预览。

通过系统文件选择器选授权目录。[备份与迁移](../../../mobile/ios/SuiLeaf/Sync/Backup.swift) 用系统文件协调器保持授权到读写结束。思源导入请选择已停止写入、文件已完整下载的工作空间副本，先看预检报告，再确认导入。明文导出会新建目录，排除锁定、冲突和已删除内容。单独导出的附件与 CSV 也不受库密码保护。恢复 `.suileaf` 文件仅适用于尚未建库的设备，可用备份时的主密码或离线恢复码。

本机读取单个附件或 CSV 文件限制为 16 MiB。CSV 与 TSV 使用 UTF-8。表格附件选入后即写入资料库，取消编辑行时已经导入的附件仍保留。

## 四、构建

使用 macOS 和支持 Icon Composer 分层图标的 Xcode 26 或更新版本。部署目标为 iOS 17，支持 iPhone 与 iPad。以下命令在仓库根目录执行。遵循根目录锁定的 Rust 工具链，并准备好工作区依赖所需的 Git 读取权限。

```sh
rustup target add aarch64-apple-ios-sim aarch64-apple-ios
xcodebuild -project mobile/ios/SuiLeaf.xcodeproj -scheme SuiLeaf \
  -configuration Debug -destination 'generic/platform=iOS Simulator' \
  ARCHS=arm64 CODE_SIGNING_ALLOWED=NO build
xcodebuild -project mobile/ios/SuiLeaf.xcodeproj -scheme SuiLeaf \
  -configuration Debug -destination 'generic/platform=iOS' \
  CODE_SIGNING_ALLOWED=NO build
```

Intel Mac 需要 `x86_64-apple-ios` 目标和 `ARCHS=x86_64`。多架构模拟器包需要两个模拟器目标。[构建脚本](../../../mobile/ios/build-rust.sh) 按 SDK 和架构编译 `suileaf-bridge` 静态库，必要时用 `lipo` 合并模拟器架构。工程使用 [App.xcconfig](../../../mobile/ios/App.xcconfig) 配置签名和版本，不含开发团队凭据。未签名的设备构建只用于核对编译与链接。在设备安装前须在 Xcode 选择已授权的开发团队和签名配置。

Xcode 工程直接引用与 macOS 共用的 [Icon Composer 分层图标](../../../packaging/assets/SuiLeaf.icon)。资源编译器负责生成旧系统需要的平面图标。[AppIcon 备用资源](../../../mobile/ios/SuiLeaf/Assets.xcassets/AppIcon.appiconset) 来自[通用桌面 SVG](../../../packaging/assets/suileaf.svg)，保留同样的纸张与叶片，背景向外延展至不透明方形边缘。通用图标更新后用 `python3 -B mobile/ios/package-icon.py` 重新生成备用 PNG。

## 五、验证边界

用 `xcrun simctl list devices available` 查找隔离测试设备，设置 `SIM_ID` 为其标识。下列命令只针对测试宿主，勿在含真实笔记的设备上实施清理或覆盖安装。

```sh
xcodebuild -project mobile/ios/SuiLeaf.xcodeproj -scheme SuiLeaf \
  -configuration Debug -destination "platform=iOS Simulator,id=$SIM_ID" \
  -parallel-testing-enabled NO test
```

[测试源码](../../../mobile/ios/Tests) 涵盖桥接字串、加密库往返、会话撤销、未保存草稿、跨时区日期、中文编辑、Markdown 预览、表格规则、备份预检和同步状态。自动化使用合成数据与临时库，不连真实 S3。[页面测试](../../../mobile/ios/Tests/ScreenTests.swift) 将欢迎、解锁、写作主页、多级目录、图标选择器、日历、表格引用、收支账本、编辑器和设置视图保存到 Xcode 测试附件，供核对中文排版、深色模式与辅助字号。

未在实体设备运行。真机另测拼音组字中切换输入区、系统分享和文件提供方、动态字体、VoiceOver、生物识别变更、锁屏快照、后台回收、飞行模式恢复、长文及宽表的峰值内存与能耗。设备签名、商店分发和用户云端兼容性单独验收。
