//! 动作标识只由宿主生成，菜单不保存用户输入、笔记标题和选区内容。
use super::Target;

#[derive(Clone, Default)]
pub(crate) struct Item {
    pub(super) icon: &'static str,
    pub(super) label: &'static str,
    pub(super) action: String,
    pub(super) shortcut: &'static str,
    pub(super) disabled: bool,
    pub(super) children: Vec<Item>,
}

impl Item {
    pub(crate) fn new(icon: &'static str, label: &'static str, action: impl Into<String>) -> Self {
        Self {
            icon,
            label,
            action: action.into(),
            ..Self::default()
        }
    }

    pub(crate) fn separator() -> Self {
        Self::default()
    }

    pub(crate) fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub(crate) fn shortcut(mut self, key: &'static str) -> Self {
        self.shortcut = key;
        self
    }

    fn group(icon: &'static str, label: &'static str, children: Vec<Item>) -> Self {
        Self {
            icon,
            label,
            children,
            ..Self::default()
        }
    }

    pub(super) fn enabled(&self) -> bool {
        !self.disabled && (!self.action.is_empty() || !self.children.is_empty())
    }
}

macro_rules! primary {
    ($key:literal) => {
        if cfg!(target_os = "macos") {
            concat!("⌘", $key)
        } else {
            concat!("Ctrl+", $key)
        }
    };
    (shift $key:literal) => {
        if cfg!(target_os = "macos") {
            concat!("⇧⌘", $key)
        } else {
            concat!("Ctrl+Shift+", $key)
        }
    };
}

pub(super) fn sidebar() -> Vec<Item> {
    vec![
        Item::new("write", "新建笔记", "$new").shortcut(primary!("N")),
        Item::new("folder-plus", "新建笔记本", "tree.create"),
        Item::separator(),
        Item::new("calendar", "今天的日记", "$today"),
        Item::new("search", "搜索笔记", "$search").shortcut(primary!("P")),
        Item::separator(),
        Item::new("settings", "设置", "$settings").shortcut(primary!(",")),
    ]
}

pub(super) fn clipboard(selected: bool, nonempty: bool, copyable: bool) -> Vec<Item> {
    let mut items = Vec::new();
    if copyable {
        items.push(
            Item::new("cut", "剪切", "editor:cut")
                .shortcut(primary!("X"))
                .disabled(!selected),
        );
        items.push(
            Item::new("copy", "复制", "editor:copy")
                .shortcut(primary!("C"))
                .disabled(!selected),
        );
    }
    items.push(Item::new("paste", "粘贴", "editor:paste").shortcut(primary!("V")));
    items.push(
        Item::new("select-all", "全选", "editor:selectAll")
            .shortcut(primary!("A"))
            .disabled(!nonempty),
    );
    items
}

fn table_actions(context: crate::editor::TableContext) -> [Item; 3] {
    let mut groups = [
        Item::group(
            "table",
            "当前表格",
            vec![
                Item::new("filter", "筛选与合计", "editor:filterTable")
                    .shortcut(primary!(shift "F")),
                Item::new("chevron-up", "按本列升序", "editor:sortAsc"),
                Item::new("chevron-down", "按本列降序", "editor:sortDesc"),
                Item::separator(),
                Item::new("text", "格内换行", "editor:breakCell"),
                Item::new("close", "清空单元格内容", "editor:clearCells"),
                Item::separator(),
                Item::new("trash", "删除整张表格", "editor:deleteTable"),
            ],
        ),
        Item::group(
            "columns",
            "行与列",
            vec![
                Item::new("plus", "在上方插入行", "editor:rowAbove"),
                Item::new("plus", "在下方插入行", "editor:row"),
                Item::new("plus", "在左侧插入列", "editor:columnLeft"),
                Item::new("plus", "在右侧插入列", "editor:column"),
                Item::separator(),
                Item::new("chevron-up", "上移本行", "editor:moveRowUp"),
                Item::new("chevron-down", "下移本行", "editor:moveRowDown"),
                Item::new("arrow-left", "左移本列", "editor:moveColumnLeft"),
                Item::new("arrow-right", "右移本列", "editor:moveColumnRight"),
                Item::separator(),
                Item::new("trash", "删除本行", "editor:deleteRow"),
                Item::new("trash", "删除本列", "editor:deleteColumn"),
            ],
        ),
        Item::group(
            "sliders",
            "列宽与对齐",
            vec![
                Item::new("chevron-right", "加宽本列", "editor:widenColumn"),
                Item::new("chevron-left", "缩窄本列", "editor:narrowColumn"),
                Item::new("refresh", "恢复整表自动列宽", "editor:resetWidths"),
                Item::separator(),
                Item::new("arrow-left", "本列左对齐", "editor:alignLeft"),
                Item::new("text", "本列居中", "editor:alignCenter"),
                Item::new("arrow-right", "本列右对齐", "editor:alignRight"),
            ],
        ),
    ];
    for item in groups.iter_mut().flat_map(|group| &mut group.children) {
        if let Some(name) = item.action.strip_prefix("editor:") {
            item.disabled = !context.allows(name);
        }
    }
    groups
}

impl Target {
    pub(super) fn items(self) -> Vec<Item> {
        match self {
            Target::Editor {
                selected,
                nonempty,
                source,
                table,
                undo,
                redo,
            } => {
                let mut rows = clipboard(selected, nonempty, true);
                rows.extend([
                    Item::separator(),
                    Item::new("undo", "撤销", "editor:undo")
                        .shortcut(primary!("Z"))
                        .disabled(!undo),
                    Item::new("redo", "重做", "editor:redo")
                        .shortcut(primary!(shift "Z"))
                        .disabled(!redo),
                    Item::separator(),
                ]);
                if let Some(context) = table {
                    rows.extend(table_actions(context));
                }
                rows.extend([
                    Item::group(
                        "text",
                        "格式",
                        vec![
                            Item::new("bold", "加粗", "editor:bold").shortcut(primary!("B")),
                            Item::new("italic", "斜体", "editor:italic").shortcut(primary!("I")),
                            Item::separator(),
                            Item::new("heading", "二级标题", "editor:h2").shortcut(primary!("2")),
                            Item::new("check-circle", "待办事项", "editor:task")
                                .shortcut(primary!(shift "9")),
                            Item::separator(),
                            Item::new("sliders", "更多排版…", "editor:format"),
                        ],
                    ),
                    Item::group(
                        "plus",
                        "插入",
                        vec![
                            Item::new("link", "链接", "editor:link").shortcut(primary!("K")),
                            Item::new("notes", "引用笔记", "editor:reference"),
                            Item::new("table", "表格", "editor:table"),
                            Item::separator(),
                            Item::new("more", "更多内容…", "editor:insert"),
                        ],
                    ),
                    Item::separator(),
                    Item::new("search", "篇内查找", "editor:find")
                        .shortcut(primary!("F"))
                        .disabled(!nonempty),
                    Item::new(
                        "code",
                        if source {
                            "即时排版"
                        } else {
                            "Markdown 源码"
                        },
                        "editor:source",
                    )
                    .shortcut(primary!("E")),
                ]);
                rows
            }
            Target::TableCard { stamp } => vec![
                Item::new("table", "打开数据表", format!("editor:openCard:{stamp}")),
                Item::new(
                    "close",
                    "仅移除此处引用",
                    format!("editor:unlinkCard:{stamp}"),
                ),
            ],
            Target::Note {
                saved,
                protected,
                favorite,
            } => {
                let mut rows = vec![
                    Item::new("pen", "重命名", "editTitle"),
                    Item::new("palette", "更换图标", "pickIcon"),
                    Item::new("info", "笔记信息", "details"),
                    if favorite {
                        Item::new("bookmark-fill", "取消收藏", "favorite")
                    } else {
                        Item::new("bookmark", "收藏笔记", "favorite")
                    },
                ];
                if saved {
                    if !protected {
                        rows.push(Item::new("arrow-right", "移动到…", "document.move"));
                    }
                    rows.extend([
                        Item::separator(),
                        Item::new("outline", "文章大纲", "outline"),
                        Item::new("clip", "本篇附件", "attachments"),
                    ]);
                    if !protected {
                        rows.push(Item::new("link", "双向链接", "backlinks"));
                    }
                    rows.push(Item::new("history", "历史版本", "history"));
                }
                rows.push(Item::separator());
                rows.push(Item::new(
                    "lock",
                    if protected {
                        "管理单篇密码"
                    } else {
                        "为本篇加锁"
                    },
                    "protectPage",
                ));
                if protected {
                    rows.push(Item::new("shield", "立即锁定本篇", "relock"));
                }
                if saved {
                    // 仅打开确认页，此处绝不发送 confirmDelete。
                    rows.push(Item::new("trash", "移入回收站…", "delete"));
                }
                rows
            }
        }
    }
}
