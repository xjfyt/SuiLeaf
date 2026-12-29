//! 回收站与冲突版本共用只读预览。列表保留快照令牌，写入使用最初核对过的令牌。

mod paint;

use crate::theme;
use crate::ui::*;
use std::collections::BTreeMap;
use unicode_segmentation::UnicodeSegmentation;
use zeroize::{Zeroize, Zeroizing};

const PASS: &str = "recovery.pass";
const CONFIRM_PASS: &str = "recovery.confirm-pass";
const GROUP: usize = 3;

fn branch_key(index: usize) -> String {
    format!("recovery.branch.{index}")
}

const LINE_HEIGHT: f32 = 22.;
const ROW: f32 = 72.;

#[derive(Default)]
pub(super) struct Recovery {
    pending: Option<(String, Task)>,
    secret: Zeroizing<String>,
    passwords: BTreeMap<String, Zeroizing<String>>,
    separate: bool,
    group: usize,
    loaded: bool,
    conflicts: bool,
    items: Vec<Item>,
    offset: usize,
    page_size: usize,
    active: Option<usize>,
    previews: Vec<Version>,
    first: usize,
    confirm: Option<usize>,
    line: usize,
    max_line: usize,
}

struct Item {
    id: String,
    kind: String,
    token: String,
    locked: bool,
    heads: Vec<String>,
    protected: Vec<Credential>,
}

struct Credential {
    rev: String,
    label: String,
}

fn field(v: &Value, key: &str) -> Result<String> {
    v[key]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .context("版本信息不完整，请刷新")
}

fn short(s: &str) -> String {
    s.strip_prefix("conflict-")
        .unwrap_or(s)
        .chars()
        .take(8)
        .collect()
}

impl Item {
    fn parse(v: &Value, conflicts: bool) -> Result<Self> {
        let id = field(v, "id")?;
        let mut locked = v["locked"] == true;
        let mut heads = Vec::new();
        let mut protected = Vec::new();
        if conflicts {
            for choice in v["choices"].as_array().context("未找到可比较的版本")? {
                if choice["id"] != id {
                    bail!("候选版本与当前记录不符，请刷新");
                }
                let rev = field(choice, "rev")?;
                if heads.contains(&rev) {
                    bail!("版本信息重复，请刷新");
                }
                if choice["locked"] == true {
                    locked = true;
                    protected.push(Credential {
                        label: format!("版本 {}    ·    {}", heads.len() + 1, short(&rev)),
                        rev: rev.clone(),
                    });
                }
                heads.push(rev);
            }
            if heads.len() < 2 {
                bail!("冲突已变更，请刷新");
            }
            // 附件或表格记录可能继承上层保护。所属记录只参与授权，不进入可选版本列表。
            if let Some(owners) = v.get("ownerChoices") {
                for owner in owners.as_array().context("所属记录信息不完整，请刷新")? {
                    let rev = field(owner, "rev")?;
                    if field(owner, "id")? == id
                        || owner["locked"] != true
                        || heads.contains(&rev)
                        || protected.iter().any(|c| c.rev == rev)
                    {
                        bail!("所属版本信息不符，请刷新");
                    }
                    let kind = match owner["kind"].as_str() {
                        Some("note") => "所属笔记",
                        Some("table") => "所属数据表",
                        _ => "所属记录",
                    };
                    locked = true;
                    protected.push(Credential {
                        label: format!("{kind} 版本 {}", short(&rev)),
                        rev,
                    });
                }
            }
        } else if v["deleted"] != true || v["conflict"] == true {
            bail!("回收站记录已变更，请刷新");
        }
        Ok(Self {
            id,
            kind: field(v, "kind")?,
            token: field(v, "rev")?,
            locked,
            heads,
            protected,
        })
    }

    fn kind_label(&self) -> &'static str {
        match self.kind.as_str() {
            "note" => "笔记",
            "notebook" => "笔记本",
            "table" => "数据表",
            "row" => "表格记录",
            "asset" => "附件",
            _ => "记录",
        }
    }

    fn write_request(&self, choice: &Version) -> Result<Value> {
        if self.heads.is_empty() {
            if choice.deleted {
                bail!("请选择删除前的版本");
            }
            Ok(json!({"op":"restore","id":self.id,"rev":self.token,"targetRev":choice.rev}))
        } else {
            if !self.heads.contains(&choice.rev) {
                bail!("该版本不在冲突列表中，请刷新");
            }
            // 外层令牌涵盖所有冲突分支。候选修订号仅用作 chosenRev。
            Ok(json!({"op":"resolve","id":self.id,"rev":self.token,"chosenRev":choice.rev}))
        }
    }

    fn preview_request(&self, index: usize) -> Result<Value> {
        if self.heads.is_empty() {
            return Ok(json!({"op":"history","id":self.id}));
        }
        let rev = self.heads.get(index).context("请刷新后重新选择版本")?;
        Ok(json!({"op":"getRevision","id":self.id,"rev":rev}))
    }

    fn candidate(&self, index: usize, v: &Value) -> Result<Version> {
        let rev = self.heads.get(index).context("请刷新后重新选择版本")?;
        if v["id"] != self.id
            || v["kind"] != self.kind
            || v["rev"] != *rev
            || (v["locked"] == true) != self.protected.iter().any(|c| c.rev == *rev)
        {
            bail!("候选版本已变更，请刷新再查看");
        }
        Version::new(v)
    }

    fn versions(&self, history: &Value) -> Result<Vec<Version>> {
        let all = history.as_array().context("无法读取版本列表")?;
        let mut versions = Vec::new();
        // 历史只用于回收站。旧删除标记仍可能存在，必须核对最新版本。
        if !self.heads.is_empty()
            || all
                .first()
                .is_none_or(|v| v["rev"] != self.token || v["deleted"] != true)
        {
            bail!("回收站记录已变更，请刷新");
        }
        for v in all {
            if v["id"] != self.id || v["kind"] != self.kind {
                bail!("记录已变更，请刷新再查看");
            }
            if !self.locked && v["locked"] == true {
                bail!("记录的保护状态已变更，请刷新");
            }
            if v["deleted"] != true {
                versions.push(Version::new(v)?);
            }
        }
        if versions.is_empty() {
            bail!("没有可恢复的版本");
        }
        Ok(versions)
    }
}

/// 即使已授权，也不缓存附件内容或复制编码后的图片。
struct Version {
    rev: String,
    deleted: bool,
    body: Zeroizing<String>,
    lines: Vec<std::ops::Range<usize>>,
    width: f32,
}

impl Version {
    fn new(v: &Value) -> Result<Self> {
        let deleted = v["deleted"] == true;
        let mut body = Zeroizing::new(String::new());
        if deleted {
            body.push_str("这一版已移入回收站。");
        } else {
            // 通过单一映射保留常用字段顺序，再逐项展示自定义列。
            const LABELS: &[(&str, &str)] = &[
                ("title", "标题"),
                ("icon", "图标"),
                ("date", "日期"),
                ("path", "目录"),
                ("name", "文件名"),
                ("direction", "收支"),
                ("amount", "金额"),
                ("currency", "币种"),
                ("category", "分类"),
                ("memo", "备注"),
                ("tags", "标签"),
                ("favorite", "收藏"),
                ("columns", "列"),
                ("views", "视图"),
                ("noteId", "来源笔记"),
                ("tableId", "数据表"),
                ("createdAt", "创建时间"),
                ("updatedAt", "修改时间"),
            ];
            let fields = v.as_object().context("无法读取记录内容")?;
            let mut push = |label: &str, value: &Value| {
                if value.is_null() || value == "" {
                    return;
                }
                body.push_str(label);
                body.push_str("  ");
                match value.as_str() {
                    Some("income") if label == "收支" => body.push_str("收入"),
                    Some("expense") if label == "收支" => body.push_str("支出"),
                    Some(s) => body.push_str(s),
                    None => body.push_str(&value.to_string()),
                }
                body.push('\n');
            };
            for &(key, label) in LABELS {
                if let Some(value) = fields.get(key) {
                    push(label, value);
                }
            }
            for (key, value) in fields {
                if matches!(
                    key.as_str(),
                    "id" | "rev" | "locked" | "kind" | "deleted" | "conflict" | "base64" | "body"
                ) || LABELS.iter().any(|&(k, _)| k == key.as_str())
                {
                    continue;
                }
                push(key, value);
            }
            if let Some(text) = v["body"].as_str() {
                body.push('\n');
                body.push_str(text);
            }
            if v["kind"] == "asset" {
                body.push_str("附件内容不在此显示。");
            }
            if body.trim().is_empty() {
                body.push_str("空白记录");
            }
        }
        Ok(Self {
            rev: field(v, "rev")?,
            deleted,
            body,
            lines: vec![],
            width: 0.,
        })
    }

    // 只缓存分行范围。改变可用宽度时按字素簇重新计算，避免截断表情和组合字符。
    fn wrap(&mut self, width: f32, mut measure: impl FnMut(&str) -> f32) {
        if self.width == width {
            return;
        }
        self.width = width;
        self.lines.clear();
        let mut start = 0;
        let mut used = 0.;
        let mut widths = std::collections::HashMap::new();
        for (i, g) in self.body.grapheme_indices(true) {
            if matches!(g, "\n" | "\r" | "\r\n") {
                self.lines.push(start..i);
                start = i + g.len();
                used = 0.;
                continue;
            }
            let advance = if let Some(&w) = widths.get(g) {
                w
            } else {
                let w = measure(g);
                if widths.len() < 2048 {
                    widths.insert(g, w);
                }
                w
            };
            if used + advance > width && i > start {
                self.lines.push(start..i);
                start = i;
                used = 0.;
            }
            used += advance;
        }
        self.lines.push(start..self.body.len());
    }

    fn line(&self, idx: usize) -> Option<&str> {
        self.lines.get(idx).map(|r| &self.body[r.clone()])
    }
}

// 历史响应可能包含已解锁正文或附件。只让预览持有必要的可清除文本。
fn wipe(value: &mut Value) {
    match value {
        Value::String(s) => s.zeroize(),
        Value::Object(map) => map.values_mut().for_each(wipe),
        Value::Array(list) => list.iter_mut().for_each(wipe),
        _ => {}
    }
}

enum Task {
    List,
    Preview,
    Write,
}

impl Recovery {
    pub(super) fn previewing(&self) -> bool {
        self.active.is_some()
    }

    fn begin(&mut self, ctx: &mut Ctx, task: Task, req: Value) -> Result<()> {
        let token = format!("recovery.{}", uuid::Uuid::new_v4());
        ctx.start(&token, req)?;
        self.pending = Some((token, task));
        Ok(())
    }

    fn back(&mut self, ctx: &mut Ctx) {
        self.active = None;
        self.previews.clear();
        self.first = 0;
        self.line = 0;
        self.max_line = 0;
        self.confirm = None;
        self.separate = false;
        self.clear_secrets(ctx);
    }

    fn clear_secrets(&mut self, ctx: &mut Ctx) {
        self.secret = Zeroizing::default();
        self.passwords.clear();
        self.group = 0;
        ctx.clear_fields();
    }

    fn reload(&mut self, ctx: &mut Ctx) -> Result<()> {
        self.back(ctx);
        self.loaded = false;
        self.items.clear();
        let request = if self.conflicts {
            json!({"op":"conflicts"})
        } else {
            json!({"op":"list","deletedOnly":true})
        };
        self.begin(ctx, Task::List, request)
    }

    fn selected(&self) -> Result<&Item> {
        self.active
            .and_then(|i| self.items.get(i))
            .context("请重新选择记录")
    }

    fn authorize(&self, req: &mut Value) -> Result<()> {
        if !self.selected()?.locked {
            return Ok(());
        }
        if self.secret.is_empty() {
            bail!("请重新验证单篇密码");
        }
        req["password"] = json!(self.secret.as_str());
        if !self.passwords.is_empty() {
            req["passwords"] = Value::Object(
                self.passwords
                    .iter()
                    .map(|(rev, pass)| (rev.clone(), json!(pass.as_str())))
                    .collect(),
            );
        }
        Ok(())
    }

    fn load_preview(&mut self, ctx: &mut Ctx) -> Result<()> {
        if !self.previews.is_empty() {
            return Ok(());
        }
        let item = self.selected()?;
        if item.locked {
            if ctx.field(PASS).is_empty() {
                ctx.focus(PASS);
                bail!(if self.separate {
                    "请设置处理后使用的新密码"
                } else {
                    "请输入单篇密码"
                });
            }
            let mut passwords = BTreeMap::new();
            if self.separate {
                if ctx.field(PASS).chars().count() < 8 {
                    ctx.focus(PASS);
                    bail!("新密码至少需要 8 个字符");
                }
                if ctx.field(PASS) != ctx.field(CONFIRM_PASS) {
                    ctx.focus(CONFIRM_PASS);
                    bail!("两次输入的新密码不一致");
                }
                for (row, credential) in item.protected.iter().enumerate() {
                    let key = branch_key(row);
                    let password = ctx.field(&key);
                    if password.is_empty() {
                        let message = format!("请输入「{}」的原密码", credential.label);
                        self.group = row / GROUP;
                        ctx.focus(&key);
                        bail!(message);
                    }
                    passwords.insert(credential.rev.clone(), Zeroizing::new(password.to_owned()));
                }
            }
            self.secret = Zeroizing::new(ctx.field(PASS).to_owned());
            self.passwords = passwords;
            ctx.clear_fields();
        }
        if let Err(error) = self.read_next(ctx) {
            self.back(ctx);
            return Err(error);
        }
        Ok(())
    }

    fn read_next(&mut self, ctx: &mut Ctx) -> Result<()> {
        let mut req = self.selected()?.preview_request(self.previews.len())?;
        self.authorize(&mut req)?;
        self.begin(ctx, Task::Preview, req)
    }

    fn accept_preview(&mut self, ctx: &mut Ctx, v: &Value) -> Result<()> {
        let item = self.selected()?;
        if self.conflicts {
            let total = item.heads.len();
            let version = item.candidate(self.previews.len(), v)?;
            self.previews.push(version);
            // 逐个读取当前候选，全部校验后才开放比较与裁决。
            if self.previews.len() < total {
                self.read_next(ctx)?;
            }
        } else {
            self.previews = item.versions(v)?;
        }
        Ok(())
    }

    fn apply(&mut self, ctx: &mut Ctx) -> Result<()> {
        let item = self.selected()?;
        let version = self
            .confirm
            .and_then(|i| self.previews.get(i))
            .context("请先选择版本")?;
        let mut req = item.write_request(version)?;
        self.authorize(&mut req)?;
        self.begin(ctx, Task::Write, req)
    }

    fn complete(&mut self, ctx: &mut Ctx, token: &str, result: Result<Value>) -> Result<()> {
        if self.pending.as_ref().is_none_or(|(id, _)| id != token) {
            if let Ok(mut ignored) = result {
                wipe(&mut ignored);
            }
            return Ok(());
        }
        let Some((_, task)) = self.pending.take() else {
            return Ok(());
        };
        match task {
            Task::List => {
                let mut data = result?;
                let list = data.as_array().context("无法读取记录，请刷新")?;
                let items = list
                    .iter()
                    .filter(|v| self.conflicts || (v["deleted"] == true && v["conflict"] != true))
                    .map(|v| Item::parse(v, self.conflicts))
                    .collect::<Result<_>>();
                wipe(&mut data);
                self.items = items?;
                self.loaded = true;
            }
            Task::Preview => {
                let parsed = result.and_then(|mut v| {
                    let parsed = self.accept_preview(ctx, &v);
                    wipe(&mut v);
                    parsed
                });
                if parsed.is_err() {
                    self.previews.clear();
                    self.clear_secrets(ctx);
                    if self.selected()?.locked {
                        ctx.focus(PASS);
                    } else {
                        self.back(ctx);
                    }
                }
                parsed?;
            }
            Task::Write => {
                self.back(ctx);
                let mut reply = result?;
                wipe(&mut reply);
                ctx.toast(if self.conflicts {
                    "冲突已处理，旧版本仍可在历史中查看"
                } else {
                    "已恢复所选版本"
                });
                self.reload(ctx)?;
            }
        }
        Ok(())
    }

    fn action(&mut self, ctx: &mut Ctx, id: &str) -> Result<()> {
        match id {
            "refresh" => self.reload(ctx)?,
            "back" => self.back(ctx),
            "previous" => self.offset = self.offset.saturating_sub(self.page_size),
            "next" => {
                self.offset = (self.offset + self.page_size).min(self.items.len().saturating_sub(1))
            }
            "unlock" => self.load_preview(ctx)?,
            "separate"
                if self.conflicts
                    && self.previews.is_empty()
                    && !self.selected()?.protected.is_empty() =>
            {
                self.separate = !self.separate;
                self.clear_secrets(ctx);
                ctx.focus(PASS);
            }
            "prev-group" | "next-group" if self.separate => {
                let last = self.selected()?.protected.len().saturating_sub(1) / GROUP;
                self.group = if id == "prev-group" {
                    self.group.saturating_sub(1)
                } else {
                    (self.group + 1).min(last)
                };
                ctx.focus("");
            }
            "cancel" => self.confirm = None,
            "confirm" => self.apply(ctx)?,
            "older" | "newer" => {
                let max = self
                    .previews
                    .len()
                    .saturating_sub(if self.conflicts { 2 } else { 1 });
                self.first = if id == "older" {
                    (self.first + 1).min(max)
                } else {
                    self.first.saturating_sub(1)
                };
                self.confirm = None;
                self.line = 0;
            }
            "up" => self.line = self.line.saturating_sub(6),
            "down" => self.line = (self.line + 6).min(self.max_line),
            _ => {
                if let Some(i) = id
                    .strip_prefix("entry.")
                    .and_then(|s| s.parse::<usize>().ok())
                {
                    self.back(ctx);
                    let locked = self.items.get(i).context("请刷新后重新选择")?.locked;
                    self.active = Some(i);
                    if locked {
                        ctx.focus(PASS);
                    } else {
                        self.load_preview(ctx)?;
                    }
                } else if let Some(i) = id
                    .strip_prefix("pick.")
                    .and_then(|s| s.parse::<usize>().ok())
                    && self.previews.get(i).is_some()
                    && (i == self.first || self.conflicts && i == self.first + 1)
                {
                    self.confirm = Some(i);
                }
            }
        }
        Ok(())
    }
}

impl Panel for Recovery {
    fn enter(&mut self, ctx: &mut Ctx, route: Route) -> Result<()> {
        *self = Self {
            conflicts: route == Route::Conflicts,
            ..Default::default()
        };
        self.reload(ctx)
    }

    fn leave(&mut self, ctx: &mut Ctx) -> Result<()> {
        self.back(ctx);
        *self = Self::default();
        Ok(())
    }

    fn draw(&mut self, ui: &mut Ui<'_, '_>, area: Rect) {
        if let Some((_, task)) = &self.pending {
            let card = Rect::new(
                area.x + (area.w - 218.) / 2.,
                area.y + (area.h - 60.) / 2.,
                218.,
                60.,
            );
            ui.glass(card, 30.);
            ui.icon(
                Rect::new(card.x + 24., card.y + 19., 22., 22.),
                "refresh",
                theme::accent(),
            );
            ui.label(
                Rect::new(card.x + 58., card.y, card.w - 70., card.h),
                match task {
                    Task::List => "正在读取记录…",
                    Task::Preview => "正在读取版本…",
                    Task::Write => "正在保存选择…",
                },
                14.,
                theme::muted(),
            );
        } else if self.active.is_some() {
            self.preview(ui, area);
        } else {
            self.list(ui, area);
        }
    }

    fn event(&mut self, ctx: &mut Ctx, input: Input) -> Result<()> {
        use winit::keyboard::{Key, NamedKey};
        match input {
            Input::Done(token, result) => self.complete(ctx, &token, result)?,
            _ if self.pending.is_some() => {}
            Input::Action(action) => {
                if let Some(key) = action.strip_prefix("recovery.") {
                    self.action(ctx, key)?;
                }
            }
            Input::Submit(id)
                if self.previews.is_empty()
                    && self.active.is_some()
                    && (id == PASS || id == CONFIRM_PASS || id.starts_with("recovery.branch.")) =>
            {
                if !self.separate {
                    self.load_preview(ctx)?;
                } else if id == PASS {
                    ctx.focus(CONFIRM_PASS);
                } else {
                    let next = id
                        .strip_prefix("recovery.branch.")
                        .and_then(|n| n.parse::<usize>().ok())
                        .map_or(0, |i| i.saturating_add(1));
                    if next < self.selected()?.protected.len() {
                        self.group = next / GROUP;
                        ctx.focus(&branch_key(next));
                    } else {
                        self.load_preview(ctx)?;
                    }
                }
            }
            Input::Key(Key::Named(NamedKey::Escape), _) if self.active.is_some() => {
                if self.confirm.take().is_none() {
                    self.back(ctx);
                }
            }
            Input::Scroll(_, _, _, dy) if dy != 0. => {
                let factor = if self.active.is_some() {
                    LINE_HEIGHT
                } else {
                    ROW
                };
                let step = (dy.abs() / factor).round().clamp(1., 24.) as usize;
                let (at, max) = if self.active.is_some() {
                    (&mut self.line, self.max_line)
                } else {
                    (
                        &mut self.offset,
                        self.items.len().saturating_sub(self.page_size),
                    )
                };
                *at = if dy > 0. {
                    at.saturating_add(step).min(max)
                } else {
                    at.saturating_sub(step)
                };
            }
            _ => {}
        }
        Ok(())
    }
}

#[cfg(test)]
mod compact;

#[cfg(test)]
mod tests;
