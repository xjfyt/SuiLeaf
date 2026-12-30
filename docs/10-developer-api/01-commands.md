# 共享命令与数据合同

> **维护提示** — 变更请求、响应、默认值、权限或错误行为时，与原生宿主和隔离回归同步更新。
> **最后验证** — 2026-12-30（macOS 共享服务本机访问、多级文档、目录折叠、日记模板、双向链接与思源导入合成回归）
> **对应实现** — [分派](../../crates/suileaf-core/src/lib.rs) · [本机访问](../../crates/suileaf-core/src/admission.rs) · [业务记录](../../crates/suileaf-core/src/records.rs) · [写作与引用](../../crates/suileaf-core/src/writing/mod.rs) · [导入导出](../../crates/suileaf-core/src/transfer.rs)

## 一、调用约定

Rust 宿主用绝对目录创建 `Service::new(dir)`，通过 `Service::call` 传入含 `op` 的 JSON 对象。调用方持有独占的可变访问权。结果为 JSON 值或错误。手机端的响应封装见[桥接说明](02-native-bridge.md)。命令只允许由受信任的原生宿主产生。未知操作失败。正文、表格、附件和远端同步结果均为数据，不能请求执行命令。

参数名后的问号表示可选。时间为 ISO 8601，日记归属日期采用 YYYY-MM-DD。所有写入后的本地确认均以方法成功返回为准。返回数据只供已授权的当前会话使用，切换页面或锁定后不得应用过期回执。

## 二、库和身份

| 操作 | 参数 | 返回与约束 |
| --- | --- | --- |
| status | 无 | exists、unlocked、syncing、pending、conflicts、configured、autoSync、autoOpen、hasPassword、canRestore 和 vaultId。解锁后附 lastSync、syncError 和本机连接修订 syncRevision |
| openLocal | 无 | 仅关闭状态且同步已停止时使用。首次在空目录建库并直接打开。已设密码且未授权的库维持关闭。读取返回状态的 unlocked 判断是否成功进入 |
| verifyLocal | vaultId? | 对已打开的库重新核验本机授权，成功返回状态。适用于隐私遮挡期间保留未保存草稿的会话 |
| setPassword | newPassword、password?、vaultId? | 新密码至少八个字符。首次设密返回状态和一次性 recoveryCode。已有密码须传原 password，改密后原恢复码有效。设密或改密均关闭直接打开 |
| allowLocal、requirePassword | password、vaultId? | 验证当前库密码后，分别开启或关闭本机直接打开，返回状态。原密码、恢复码和云端库头不变 |
| prepareRestore | vaultId? | 用户明确选择恢复时保留默认空白库及其访问文件，成功关闭会话并返回状态。仅当 canRestore 为真且复核通过时执行 |
| appearance、setAppearance | 写入需 mode 和 accent | 锁定时也可用。返回模式 system、light 或 abyss 与强调色 blue、teal、violet 或 rose。默认 system 和 blue，仅本机有效 |
| create | password | 仅限新库，密码至少八个字符。返回一次性的显示字段 recoveryCode，妥善保管 |
| unlock、verifyPassword | password | 解锁返回状态。验证要求已打开库，成功返回空对象 |
| recover | code、newPassword | 使用库恢复码更换本机主密码并解锁。独立密码不受影响 |
| lock | 无 | 取消同步，关闭当前会话并返回锁定状态。若仍有网络调用，短时间内拒绝重新打开 |

锁定时，能读取库头便提供 vaultId，否则为 null。它只用于选择本机凭据。autoOpen 和 hasPassword 是进入页面的提示，凭据缺失时按需输入密码处理。宿主只能依据实际解锁或重新验证的成功结果显示内容。自动进入失败时保留原始目录和访问文件，不得自动重建。lock 关闭会话，不会撤销已授权的直接打开。

已打开时，autoOpen 表示本机有直接打开的授权，hasPassword 表示已有可用于换机的密码。两者可同时为真。调用表中接受 vaultId 的命令时应传入当前库标识，服务拒绝标识不符的请求。设置访问方式和准备恢复均须等待后台同步退出。首次返回的 recoveryCode 只交给用户保管，不进入普通状态缓存或日志。

系统身份验证由宿主在设密并关闭直接打开后单独启用。按库标识从系统安全存储取得经用户验证的凭据，再使用 unlock 或 verifyPassword 核验。授权取消、凭据失效或系统不可用时保留密码入口。文档内容和同步设置不能代替身份验证。

默认空白库只有在没有修订记录及本机数据库设置时才可能返回 canRestore。宿主先确认没有未保存草稿，再显式调用 prepareRestore。服务在独占租约下复核条件，将原件保留在私有父目录的独立 `.empty-*` 目录，绝不覆盖已有目标。成功后按正常流程调用 restoreBackup 或 bootstrap。要放弃恢复可用 openLocal 新建空白库。prepareRestore 失败时服务尽可能保留或重新验证原会话，若原库已移走或无法验证，服务维持关闭。宿主须再次读取 status，无法读取时按锁定处理，禁止继续沿用旧页面上的解锁状态。

未设密码时可在本机编辑、导入和明文导出。backup、configure、setAutoSync 和 sync 需要先设定密码，避免生成无法在其他设备恢复的数据。相关用例见[访问命令回归](../../crates/suileaf-core/tests/access.rs)和[存储说明](../04-modules/01-storage.md)。

## 三、版本与记录

保存请求示例使用合成内容。

```json
{"op":"save","kind":"note","data":{"title":"周末","date":"2030-03-02","body":"## 今日\n\n散步。","tags":["户外"]}}
```

返回对象包含 id、kind、rev、deleted 和 locked。再次保存须在请求顶层带回 id、rev。data 是完整业务内容，更新时保留未编辑的扩展字段。笔记正文为 body，目录为 path，收藏为 favorite。附件使用 name 和 base64，单件新增限制 16 MiB。引用格式包括 `asset://标识`、`[[标识|名称]]` 和 `![[table:标识]]`。

| 操作 | 参数 | 行为 |
| --- | --- | --- |
| notebooks、createNotebook | 列举无需参数，创建传 path | 返回显式笔记本数组或新建记录。空本保留，旧文档隐式路径按 note.path 和 table.path 另行分组 |
| setNotebookIcon | path、rev、icon、vaultId? | rev 传显式笔记本的当前修订，隐式分组须传 null。icon 传单个 Unicode 表情，恢复默认传 null。返回笔记本当前记录。建议携带打开选择器时的 vaultId，过期会话不写入 |
| renameNotebook | path、newPath、rev | 核验原路径和版本，事务内移动可读子项。updated 含笔记本本身，skippedLocked、skippedConflicts、skippedDeleted 均为全库跳过计数 |
| sidebar | 可选 includeExpansion | 单一快照返回 notes、tables、notebooks。传入 true 时另含本机的 expansion 字典。内建 ledger 只由 tables 命令提供给笔记组件。独立锁与冲突不返回标题或路径。可读笔记本可带 icon，笔记还可带 parentId。标题为空或等于日期时，firstLine 可含最多 72 字摘要 |
| setTreeExpanded | vaultId、key、expanded | 仅保存当前库在本机的一个分支状态。expanded 为布尔值，true 表示展开。库已切换、目标不可用或保存失败时返回错误 |
| ancestors | id、path? | id 为直接父文档，返回根至该父项的导航摘要数组。可选 path 限制所属笔记本，无法访问的上级不进入结果 |
| list | kind?、deletedOnly? | 当前记录数组。独立锁、冲突、删除和附件仅显示受限元数据 |
| metadata | id | 读取最新修订和保护状态，不返回正文 |
| overview | includeBooks? | 笔记以及其他类型中锁定或已删除的记录，适合移动首页 |
| get、getRevision | id、password?，指定版本另传 rev、passwords? | 单个对象。独立锁必须验证单篇密码 |
| save | kind、data、id?、rev?、password?、parentRev?、diaryTree?、vaultId?、templateId?、templateRev? | note、row、table 或 asset。传入 vaultId 时必须符合当前库。新记录可省略 id，缺少 rev 时不会覆盖已有对象。模板首次保存另见下文 |
| dailyTemplate | vaultId、date? | 返回本机模板的 id、rev、title、body。仅在提供日期且当天尚无可读日记时填充正文 |
| setDailyTemplate | vaultId、id、rev、expectedId?、expectedRev? | 设置或清除本机模板。校验用户选择的来源修订，返回新设置的摘要，body 为空 |
| linkSuggestions | vaultId、query、today、excludeId? | 返回至多 40 个导航候选。today 是宿主本地日期，query 是双左方括号后的文字，最多 1024 个 UTF-8 字节 |
| createDailyLink | vaultId、date | 用户选中新建日期后才调用。复用唯一可读日记，缺失时新建，多篇时要求重新选择 |
| resolveNoteLink | vaultId、target | 按稳定标识、唯一标题或路径解析单个可读目标。target 不含外层括号和别名，最多 4096 个 UTF-8 字节。缺失、重名、越界或无权限时拒绝 |
| noteLinks | vaultId、id、rev | 当前可读笔记的 incoming 与 outgoing 导航记录数组。来源修订已变更时拒绝，重复引用同一目标只列一次 |
| quickFind | vaultId、query、scope? | 快速搜索可读笔记。query 最多 1024 个 UTF-8 字节，空串返回该范围中最近修改的 80 篇。输入关键词后按标题、位置或标签、正文排序，同级内最近修改优先。scope 为 all、notes（无日期）、journal（有日期）或 favorite，默认 all。返回 id、rev、kind、title、date、path、updatedAt、icon、favorite 和可选内容的短摘 snippet，不返回正文或历史。选择前须重新核对当前库与修订 |
| search | query、date?、path?、tag? | 可读笔记数组，支持子目录、标签和日期联合筛选 |
| today | date | entries 同日多篇，anniversaries 往年同月同日。查询不建空文档 |
| moveTree | vaultId、treeToken、source、target?、position | 校验目录快照后调整同级顺序或移动分支，返回 updated、skippedLocked、skippedConflicts |
| trashPlan | vaultId、kind、id、rev、path | 预览可见范围，返回 token、ids、notes、notebooks、tables 及全库 skippedLocked、skippedConflicts |
| trashTree | 同 trashPlan，另传 token | 在写事务中重建并核对预览。全部移入回收站后返回预览字段及本次 undo 数组 |
| undoTrash | vaultId、items | items 须为原顺序、完整的 undo 数组。核对删除版本与目标位置后整批恢复，成功返回空对象 |
| delete、history | id、password?，删除另传 rev | 软删除返回空对象。历史返回版本数组 |
| restore | id、rev、targetRev?、password? | 不指定目标可恢复回收站，指定目标产生新的当前版本 |
| protect | id、rev、oldPassword?、newPassword? | 保护笔记与关联内容。去除保护须验证原密码并省略新密码 |
| conflicts、resolve | 列举无需参数。解决需要 id、rev、chosenRev、password?、passwords? | 冲突对象的 rev 是整组候选的令牌。chosenRev 取自 choices 中的成员 |

当多个候选版本在不同设备采用了不同密码，getRevision 和 resolve 可在 passwords 对象中按修订号分别传入旧密码。其余分支沿用 password。若裁决结果需要保护，password 同时是最终保护密码。凭据只用于本次命令。如果冲突涉及加锁的所属笔记，ownerChoices 返回需要核验的所属修订摘要。先处理关联记录，再处理所属笔记，最终使用相同的保护密码。

### 1、新建或修改子文档

以下请求的父文档标识和修订号仅用于演示。实际调用应在当前库的同一会话中取得。

```json
{"op":"save","kind":"note","parentRev":"parent-revision","data":{"parentId":"parent-id","title":"花期","body":"今天开花了","icon":"🌻"}}
```

首次在上级文档下保存或改挂时，传入上级 `id` 到 `data.parentId`，其修订号放在请求顶层 `parentRev`。省略 `data.path` 时继承所属笔记本。已有文档还必须携带自己的 `id` 和 `rev`。普通编辑保持原父项，无需再传 `parentRev`。省略 `parentId` 或 `icon` 会保留旧值，传入空串或 null 可主动移除。单独更改子文档所属笔记本时，须显式解除父项或选择新笔记本内的有效目标。

`setNotebookIcon` 核对路径、当前修订和可见范围。更换图标时不接受文件名、网址或思源编码文本。隐式目录首次设置图标会原子创建显式笔记本，返回 `id`、`kind`、`path`、`icon` 和 `rev`。恢复默认图标后省略 `icon`，不会删除已有笔记本。隐式目录的 `rev` 和 `icon` 都传 null 时不写入，仅返回 `kind`、`path` 和空的 `rev`。同步前请先[更新其他设备](../04-modules/01-storage.md)。

`sidebar` 的 treeToken 绑定当前库、可见修订和设备内排序。可读笔记的 treeOrder 只用于同级升序，bookOrder 给出显式和隐式笔记本的路径顺序。旧版 `overview` 仍返回数组，传入 `includeBooks: true` 时改为对象，包含 notes、notebooks、bookOrder 和 treeToken。页面列表继续使用各自的时间和搜索顺序。

移动时 source 和 target 均传 kind、id、rev、path。kind 取 note 或 notebook。隐式目录作为目标时 id 与 rev 传空串。position 取 before、after 或 inside，前两者要求同类条目，放到根时用 inside 和仅含 kind 为 root 的目标。reset 不需要 target，清除来源同级的手动顺序。仅移动显式本或可读笔记。回收接口允许隐式目录作为来源，路径和范围仍须完整复核。

`expansion` 只返回已保存且当前可见的分支和分组偏好。分组键为 `notebooks`、`recent`、`favorites`。父文档用 `note:<id>`，显式笔记本用 `book:<id>`，仅由路径推导的目录用 `path:<完整路径>`。缺少的键使用宿主默认值。折叠不改变 treeToken、文档修订或待同步数量。

`sidebar` 和 `overview` 只展示能够确认的父子关系。不可访问的父项不会让可见子文档消失。旧思源导入可能在 `path` 里包含祖先标题，目录会把它转换为所属笔记本。可核实原路径时，`storedPath` 保留旧存储值。`sourcePath` 是原始导入层级。不要用导航快照覆盖原记录。编辑前始终通过 `get` 读取完整对象，核对修订后仅修改所需内容。

### 2、首次保存日记

```json
{"op":"save","kind":"note","diaryTree":true,"data":{"date":"2032-03-25","title":"25日","body":"第一朵迎春花。"}}
```

`diaryTree` 仅用于新日记。首写时不要附带 `rev`、父文档或其他笔记本路径。返回值含已有或新建的月文档标识 `parentId` 和笔记本 `path`。后续自动保存必须更新本地草稿及排队快照，带回 `id` 和 `rev` 并去掉 `diaryTree`。需要续写时先调用 `today` 选择同日笔记，不主动搬迁已有记录。年份和月份本身不附日期，保护边界见[多级文档存储](../04-modules/01-storage.md)。

### 3、从普通笔记生成日记草稿

`setDailyTemplate` 只在本机保存来源笔记标识。用户选择时提供该笔记的最新 `id`、`rev`，同时传入两个 null 才会清除。可用 `expectedId` 和 `expectedRev` 核对打开菜单时的旧选择，空字符串表示当时尚无可用模板。编辑来源笔记后，新草稿使用最新版本。来源已删除、单独加锁、存在冲突或包含关联附件、数据表时暂停套用。来源恢复可读且内容符合要求后可继续使用。

`dailyTemplate` 返回四个字符串。未启用或来源失效时四项均为空。省略日期仅查摘要。提供日期时，服务在同一快照核对来源和当天可读日记，不建文档。模板仅复制 Markdown 正文，包括普通表格与笔记链接，不复制标签、目录、保护设置和记录身份。`{{date}}` 和 `{{weekday}}` 分别替换成所选日期和中文星期，其他文字原样保留。

宿主只在未编辑的新日记里填入非空模板。首次保存时，除正常字段外，须在请求顶层同时带回 `vaultId`、`templateId` 和 `templateRev`。服务重新核对模板身份、可读性和修订，并检查最终日期是否已被占用。来源或日期变化导致校验失败时保留草稿，不要自动去掉校验字段重试。保存成功后只按普通笔记的 `id`、`rev` 继续编辑。更换模板、首次保存模板草稿和创建日期链接均须等待同步结束。

### 4、日期补全和双向链接

```json
{"op":"linkSuggestions","vaultId":"sample-vault","today":"2025-01-01","query":"上周五","excludeId":"source-note"}
```

输入时只查询。空词按最近修改排序，其他词匹配标题、路径或日期。支持「昨天」「上周五」「9月25日」和完整年月日。每周从周一开始，省略年份时采用 today 的年份。以上示例优先列出 2024-12-27 的日记。没有可读日记时才出现 `create: true` 的候选。只因排除当前文档而为空时不会建议重复创建。第一次查询读取可见目录，连续输入仅复用本会话同一修订下的导航字段，不缓存正文。

所有导航记录均含 `kind`、`id`、`rev`、`title`、`icon`、`path`、`date`、`create` 和 `markdown`，不含笔记正文。待创建候选的 id、rev 和 markdown 是空字符串。用户明确选择新日期后才调用 `createDailyLink`，新建时套用当时可用的日记模板。选择已有目标则使用 `resolveNoteLink` 按 ID 核对修订。确认编辑会话、来源笔记、选区及输入内容均未变化后，插入返回的 `[[标识|名称]]`。日期词不会在阅读时重新计算。

`noteLinks` 按当前修订正文解析 Wiki 和 Markdown 链接，识别稳定标识、`note://标识`、`suileaf://note/标识`、唯一标题和带可见上级的路径，可附 `.md` 或 `#标题`。只建立文档级引用，不索引图片、附件、表格组件、代码、文档属性或本篇内部锚点。不会打开文件或发起外部请求。独立锁、回收站和冲突记录均不参与导航。合成用例见[日记和链接回归](../../crates/suileaf-core/tests/writing.rs)。

## 四、表格、文件和同步

| 操作 | 参数 | 返回与约束 |
| --- | --- | --- |
| tables | 无 | 内建 ledger 及可用自定义表。表定义和行分别使用 save，行通过 tableId 引用表 |
| query | tableId、view? | 筛选行、分组、汇总及错误，具体字段见[数据表](../04-modules/02-tables.md) |
| csvPreview、csvImport | text、导入时可附 title | 首行列名，识别 CSV/TSV。预览返回列和行，导入返回新建行数和表定义 |
| csvExport | tableId、view? | CSV text、count、排除项和错误。输出遵从筛选范围与所选列 |
| importPreview、import | path、format，导入附 fingerprint | format 为 siyuan 或 markdown。确认预检报告后带回指纹，来源变化时拒绝。导入返回 imported、skipped、report |
| backup、export | path | 指定不存在的备份文件或明文目录，均返回结果报告。同步中暂缓 |
| restoreBackup | path、password，或 path、code、newPassword | 从归档恢复到尚不存在的目录并打开 |
| syncConfig、configure、clearSync | 设置时传 config，设置与清除可在顶层传 vaultId、syncRevision | 读取不含凭据。更改目标必须提供新凭据。传入标识时检查当前库和连接修订，未连接时修订为 null。清除只影响本机 |
| setAutoSync | vaultId、syncRevision、autoSync | 使用当前解锁库的标识、当前已连接配置的修订和布尔开关，拒绝额外字段。仅改变本机前台调度，保留凭据和上次确认时间。返回含新修订的 status，宿主按新状态调度 tick |
| probe、bootstrap | config，新设备另传 password | 检验条件写或从远端建立本机库。后者启动异步同步 |
| sync、tick | 无 | 手动发起或前台自动调度，返回当前状态。轮询 status 检查结果 |

连接修订只在本机有效，每次保存连接或切换自动同步后更新。旧版本已连接的设备首次读取时修订为 `legacy`。宿主使用最新状态返回的字符串，禁止自行拼接或猜测。配置字段见[配置说明](../03-config/01-privacy.md)。自动同步失败时进行限频重试。修改保护范围、合并冲突和变更目标前须等待同步结束。外部宿主只显示脱敏错误，不得打印请求、响应或原始网络错误。
