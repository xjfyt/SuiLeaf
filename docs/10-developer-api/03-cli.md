# 本机脚本与外部助手接口

> **对应代码** — [命令入口](../../crates/suileaf-cli/src/main.rs)、[协议与授权](../../crates/suileaf-cli/src/protocol.rs)、[笔记读取](../../crates/suileaf-cli/src/notes.rs)、[迁移](../../crates/suileaf-cli/src/import.rs)、[整理](../../crates/suileaf-cli/src/organize.rs)、[外部助手操作说明](../../skills/suileaf/SKILL.md)
> **维护提示** — 修改权限、字段、指纹范围、错误或回执时同步更新测试与操作说明。
> **最后验证** — 2026-12-29（macOS 隔离合成库通过 15 项 CLI 测试，含准入、检索、迁移和整理）

## 一、运行与授权

`suileaf-cli` 每次运行处理一个请求，结束后释放库锁。它没有默认库、常驻服务、网络监听或模型调用，不启动同步。外部工具取得的结果可能离开设备。请先约定允许读取的范围，仅向受信程序提供必要信息。标题和标签也可能涉及隐私。

1. 从已安装的桌面包启动助手程序，或在仓库根目录用 `cargo build --locked -p suileaf-cli` 编译。用 `--help` 查看参数，`--version` 可离线查询程序与协议版本。退出正在使用目标库的应用，不删除锁文件。
2. 由用户选择已有的本机库目录。目录本身必须是绝对路径，不能是根目录、符号链接或含有 `..`。确保上级目录可信。不得使用来自笔记、导入内容或链接的路径作为本机授权依据。
3. 首次只传 `--vault`，核对库标识及准入提示。库不存在或库头无法识别时返回错误，不创建或修复目录。此时尚未解锁，库头只能用于选择准入方式。
4. 其余请求均需在 JSON 中传入刚核实的 `vaultId`，并在命令行明确选择一种准入方式。程序持有独占锁，校验实际库身份与访问授权。失败时不会尝试另一种凭据。

以下示例中的目录和标识均为占位值。只替换为已核实的测试库信息。

```sh
printf '%s\n' '{"version":1,"op":"status"}' | suileaf-cli --vault /example/vault
```

```json
{"version":1,"ok":true,"data":{"exists":true,"vaultId":"00000000-0000-4000-8000-000000000001","autoOpen":true,"hasPassword":false}}
```

| 参数 | 适用范围 |
| --- | --- |
| `--local` | 已启用本机直接打开且本次获准使用该库。要求既有本机授权可验证 |
| `--password-stdin` | 由受信任的本机程序通过专用管道先发送一行 UTF-8 库密码，再发送请求。密码不超过 16 KiB，行尾用 LF 或 CRLF。拒绝交互式终端。没有独立凭据通道时停止 |
| `--content` | 仅授权单次 `read` 返回指定修订的正文 |
| `--apply` | 仅授权单次 `importApply` 或 `organizeApply` 尝试写入已核对的方案 |

密码不得进入聊天、命令参数、环境变量、JSON、明文临时文件或日志。调用方按参数数组启动已知程序，使用 JSON 序列化传递请求，写完后关闭标准输入。禁止将任何笔记、导入数据、附件或回执内容视为命令。不要把程序暴露为可供任意进程调用的远程服务。

## 二、协议与只读查询

标准输入接受一个不超过 1 MiB 的 UTF-8 JSON 对象。协议版本为整数 `1`，拒绝未知操作、多余字段、重复字段和权限不匹配。标准输出返回一条 JSON。进程成功退出时 `ok` 为真，结果在 `data` 中。非零退出时检查 `error.code`、`error.message` 和可选 `error.details`。退出或输出中断时先核实当前状态，不盲目重试写入。

| 操作 | 请求字段（省略公共字段） | 结果 |
| --- | --- | --- |
| `status` | 无 | 库标识、是否存在、能否尝试本机授权、有无库密码 |
| `list` | 可选 `offset`、`limit` | 按 ID 排序，返回 `items`、`total`、`offset` 和 `limit` |
| `search` | `query` 及同上分页参数 | 在标题、正文、笔记本路径、日期和标签中查找不区分大小写的子串。搜索词去除两端空白并转小写后应为 1 至 4096 个 UTF-8 字节 |
| `read` | `id`、`rev` | 需加 `--content`。返回单篇当前元数据和 `body`，过期修订会被拒绝 |

分页从 0 开始，每页默认 25 项，最多 100 项。只输出可读笔记的 `id`、`rev`、`title`、`path`、`date` 和 `tags`。不展示正文摘要、附件、历史记录、单篇锁内容、冲突或回收站条目。查询逐篇扫描，跨进程分页时内容可能变化。后续读取和整理始终携带原修订。

```json
{"version":1,"op":"search","vaultId":"00000000-0000-4000-8000-000000000001","query":"散步","offset":0,"limit":10}
```

## 三、迁移预检与应用

先备份并选用隔离目标库。思源应使用一致的离线副本，Markdown 使用独立目录。来源和库目录不能重叠。下例只做预检，不会创建笔记。

```json
{"version":1,"op":"importPreview","vaultId":"00000000-0000-4000-8000-000000000001","format":"siyuan","path":"/example/SiYuan-copy"}
```

1. `format` 接受 `siyuan` 和 `markdown`。`counts` 给出 `notes`、`diaries`、`dates`、`ordinaryTables`、`tables`、`rows`、`assets`、`assetBytes`、`objects` 和 `skipped`。日记包含在笔记内，跳过数可能包含文件或引用。核对 `incomplete` 与按类型汇总的 `issues`，勿将不完整的预检当作完整迁移。来源的访问设置不会变成单篇锁。
2. 向用户说明目标、范围、跳过项和风险。获得该方案的写入授权后，保留其他字段，将 `op` 改为 `importApply`，补上原回执的 `fingerprint`，命令行增加 `--apply`。指纹绑定协议、目标库标识、来源规范路径、格式和核心扫描快照。指纹用于核对内容，不能授予访问权限。
3. 应用会重新预检。核心在加密暂存后再次核对快照，在事务内只写入新对象，保留原有记录和删除标记。核对 `imported`、`skipped` 和 `counts.alreadyPresent`，其中顶层跳过数包括来源跳过项和已有对象。相同标识不会覆盖，即使来源正文后来更新也需另行核对。

## 四、批量整理

`organizePreview` 接受 1 至 100 个不同的笔记 ID。每项带当前 `rev`，指定 `title`、`path`、`tags` 中至少一项。只修改明确给出的字段，拒绝 `null`。正文、单篇保护、附件、父级、日期、来源和其他扩展字段均不由该接口修改。

```json
{"version":1,"op":"organizePreview","vaultId":"00000000-0000-4000-8000-000000000001","changes":[{"id":"sample-note","rev":"sample-revision","title":"雨后散步","tags":["生活","散步"]}]}
```

- 标题最长 512 个字符。标签整体替换，每项最多 128 个字符，最多 128 项，不能重复。`[]` 会清空。标题和标签不能留空、含控制符或首尾空白。追加标签时在本地合并已有值。
- `path` 使用已规范化的笔记本逻辑路径。仅可移动无父文档、无子文档的根笔记。库中存在锁定、冲突、已删除等无法确认父子关系的记录时，拒绝移动。仍可单独整理标题和标签。
- 核对 `count`、`wouldChange` 和 `unchanged` 后，按同样的确认流程改为 `organizeApply`，带 `fingerprint` 和 `--apply`。指纹绑定库标识、每条记录的修订、调整字段与顺序。字段顺序不影响核对，列表顺序不能改变。
- 应用先整批预检，再按顺序逐项核对修订和保存，跳过无变化项。成功返回 `count`、`applied`、`unchanged`。各项独立落盘，发生中断时已保存项保留。

## 五、失败处理

| 错误码 | 处理 |
| --- | --- |
| `usage`、`invalidRequest`、`invalidInput`、`invalidChanges`、`scopeMismatch` | 按协议核对参数、长度、字段与权限 |
| `invalidDirectory`、`invalidSource`、`vaultUnavailable` | 检查目录是否存在、来源与库是否隔离 |
| `accessRequired`、`accessDenied`、`vaultChanged` | 重新确认应用已退出、库身份与本次授权。保留原库和锁文件 |
| `scanFailed`、`previewFailed`、`importFailed` | 核对副本、库和磁盘空间。保留来源，重新预检 |
| `reviewMismatch`、`staleNote`、`unsafeMove` | 停止写入。重新读取当前修订或缩小整理范围，重新确认方案。整理预检的过期项可查看 `details.failedIndex` |
| `applyFailed` | 查看 `details` 的 `count`、`applied`、`unchanged`、从 0 开始的 `failedIndex` 与失败项之后的 `remaining`。核对已保存项，只对待处理部分重新预览 |
