//! 文档与笔记本图标浮层。只保存所选 Unicode 字素，图形由各设备的系统字体提供。
//! 编辑中的文档交还编辑器修改，其他文档须重新加载并核对修订后才能保存。

#[cfg(test)]
mod tests;
mod view;

use std::sync::LazyLock;

use anyhow::ensure;
use unicode_segmentation::UnicodeSegmentation;
use winit::keyboard::{Key, NamedKey};

use crate::context::IconRequest;
use crate::ui::*;

const QUERY: &str = "emoji.query";
const GROUPS: [&str; 8] = [
    "常用", "表情", "自然", "美食", "活动", "旅行", "物品", "符号",
];
const COLUMNS: usize = 9;
const ROWS: usize = 4;
const CAPACITY: usize = COLUMNS * ROWS;
const ROW_HEIGHT: f32 = 39.;
// 宿主将鼠标的一格滚动换算为 36 个逻辑像素。
const WHEEL_STEP: f32 = 36.;

struct Entry {
    group: &'static str,
    icon: &'static str,
    words: &'static str,
}

static CATALOG: LazyLock<Vec<Entry>> = LazyLock::new(|| {
    include_str!("../../../assets/emoji.tsv")
        .lines()
        .filter_map(|line| {
            let mut columns = line.splitn(3, '\t');
            Some(Entry {
                group: columns.next()?,
                icon: columns.next()?,
                words: columns.next()?,
            })
        })
        .collect()
});

fn results(group: usize, query: &str) -> Vec<usize> {
    // 表单支持粘贴长文本。限制每次对整个词表匹配的查询长度。
    let query = query.trim();
    if query.len() > 192 {
        return vec![];
    }
    let query = query.to_ascii_lowercase();
    let mut matches: Vec<_> = CATALOG
        .iter()
        .enumerate()
        .filter(|(_, entry)| {
            if query.is_empty() {
                return entry.group == GROUPS[group];
            }
            query.split_whitespace().all(|part| {
                entry.icon.contains(part)
                    || entry.group.contains(part)
                    || entry.words.contains(part)
            })
        })
        .map(|(index, _)| index)
        .collect();
    // 例如粘贴单人图标时，优先匹配本身，再列出含该字符的职业或家庭组合。
    if !query.is_ascii()
        && let Some(at) = matches.iter().position(|&i| CATALOG[i].icon == query)
    {
        matches[..=at].rotate_right(1);
    }
    matches
}

/// 旧笔记的图标可能包含多字或超长组合字符。只将首个短字素交给字体后端。
fn first_icon(value: &str) -> &str {
    if value.len() > 256 {
        return "";
    }
    value
        .trim()
        .graphemes(true)
        .next()
        .filter(|glyph| glyph.len() <= 64 && !glyph.chars().any(char::is_control))
        .unwrap_or("")
}

/// 在给定区域中居中显示一个字素。树、正文和选择器共用彩色表情字体与缩放规则。
pub fn paint(ui: &mut Ui<'_, '_>, rect: Rect, icon: &str) {
    let glyph = first_icon(icon);
    let size = rect.w.min(rect.h) * 0.8;
    if size >= 1. && !glyph.is_empty() {
        ui.center(rect, glyph, size, crate::theme::ink());
    }
}

#[derive(Default)]
pub struct Picker(Option<Menu>);

struct Menu {
    vault: String,
    origin_note: Option<String>,
    target: IconRequest,
    prior_focus: String,
    group: usize,
    matches: Vec<usize>,
    row: usize,
    residual: f32,
    drawn: bool,
}

impl Picker {
    pub fn is_open(&self) -> bool {
        self.0.is_some()
    }

    /// 显式笔记本与已保存的文档打开时复核修订。由路径推断的目录直到选择图标才创建记录。
    pub fn open_request(&mut self, ctx: &mut Ctx, target: IconRequest) -> Result<()> {
        self.cancel(ctx);
        ensure!(
            !ctx.busy() && ctx.status["unlocked"] == true,
            "请先解锁笔记库"
        );
        ensure!(
            target.id.is_empty() == target.rev.is_empty(),
            "条目已变化，请重新选择"
        );
        if let Some(path) = &target.notebook {
            ensure!(!path.is_empty(), "笔记本路径无效");
        } else {
            ensure!(
                ctx.open_note_id.is_none() || !target.id.is_empty(),
                "当前文档已切换"
            );
        }
        let vault = ctx.status["vaultId"].as_str().context("缺少笔记库标识")?;
        // 已选择的图标可能在几百项之后。再次点开时直接定位对应分类和行。
        let selected = CATALOG.iter().position(|entry| entry.icon == target.icon);
        let group = selected
            .and_then(|i| GROUPS.iter().position(|&name| name == CATALOG[i].group))
            .unwrap_or_default();
        let matches = results(group, "");
        let row = selected
            .and_then(|i| matches.iter().position(|&entry| entry == i))
            .map(|at| (at / COLUMNS).saturating_sub(1))
            .unwrap_or_default()
            .min(matches.len().div_ceil(COLUMNS).saturating_sub(ROWS));
        let menu = Menu {
            vault: vault.to_owned(),
            origin_note: ctx.open_note_id.clone(),
            target,
            prior_focus: ctx.form.active_id().to_owned(),
            group,
            matches,
            row,
            residual: 0.,
            drawn: false,
        };
        if !menu.target.id.is_empty() {
            menu.check(&ctx.call(json!({"op":"metadata","id":menu.target.id}))?)?;
        }
        ctx.set(QUERY, "");
        ctx.focus(QUERY);
        self.0 = Some(menu);
        Ok(())
    }

    /// 失焦、锁定或导航时立即移除浮层。原页面的表单值始终留在所属页面。
    pub fn cancel(&mut self, ctx: &mut Ctx) {
        if let Some(menu) = self.0.take() {
            let restore = ctx.focused(QUERY) && menu.active(ctx);
            ctx.set(QUERY, "");
            if ctx.focused(QUERY) {
                ctx.focus(if restore { &menu.prior_focus } else { "" });
            }
        }
    }

    /// 当前文档返回待提交图标，未打开的文档就地写回。取消与过期事件不触及正文。
    pub fn event(&mut self, ctx: &mut Ctx, input: Input) -> Result<Option<String>> {
        let Some(menu) = &mut self.0 else {
            return Ok(None);
        };
        if !menu.active(ctx) {
            self.cancel(ctx);
            bail!("文档或笔记库已切换，请重新选择图标");
        }
        ctx.redraw();
        let choice = match input {
            Input::Key(Key::Named(NamedKey::Escape), _) | Input::Down(..) => {
                self.cancel(ctx);
                return Ok(None);
            }
            Input::Key(Key::Named(NamedKey::PageDown), _) => menu.page(1),
            Input::Key(Key::Named(NamedKey::PageUp), _) => menu.page(-1),
            Input::Change(id) if id == QUERY => {
                menu.filter(ctx.field(QUERY));
                None
            }
            Input::Submit(id) if id == QUERY && !ctx.field(QUERY).trim().is_empty() => {
                menu.visible().first().map(|&index| CATALOG[index].icon)
            }
            Input::Scroll(_, _, _, delta) => {
                menu.residual += delta;
                let steps = (menu.residual / WHEEL_STEP).trunc() as isize;
                menu.residual -= steps as f32 * WHEEL_STEP;
                menu.scroll(steps);
                None
            }
            Input::Action(id) if id == "emoji.close" || id == "emoji.dismiss" => {
                self.cancel(ctx);
                return Ok(None);
            }
            Input::Action(id) if menu.drawn => menu.action(ctx, &id),
            _ => None,
        };
        let Some(icon) = choice else { return Ok(None) };
        let changed = icon != menu.target.icon;
        let result = if changed {
            menu.commit(ctx, icon)
        } else {
            Ok(None)
        };
        self.cancel(ctx);
        result
    }

    /// 最后绘制并接管本帧全部命中，避免点击穿透到下层文档或导航。
    pub fn draw(&mut self, ui: &mut Ui<'_, '_>, area: Rect) {
        if let Some(menu) = &mut self.0 {
            if menu.active(ui.ctx) {
                menu.draw(ui, area);
            } else {
                self.cancel(ui.ctx);
            }
        }
    }
}

impl Menu {
    fn active(&self, ctx: &Ctx) -> bool {
        ctx.status["unlocked"] == true
            && ctx.status["vaultId"] == self.vault
            && ctx.open_note_id == self.origin_note
    }

    fn current_document(&self) -> bool {
        self.target.notebook.is_none()
            && self.origin_note.as_deref().unwrap_or_default() == self.target.id
    }

    fn check(&self, item: &Value) -> Result<()> {
        let kind = if self.target.notebook.is_some() {
            "notebook"
        } else {
            "note"
        };
        ensure!(
            item["id"] == self.target.id
                && item["kind"] == kind
                && item["rev"] == self.target.rev
                && item["deleted"] == false
                && item["conflict"] != true
                && (item["locked"] == false || (self.current_document() && item["locked"] == true)),
            "条目版本或访问权限已变化，请重新打开后再更换图标"
        );
        Ok(())
    }

    fn commit(&self, ctx: &mut Ctx, icon: &str) -> Result<Option<String>> {
        let target = &self.target;
        if let Some(path) = &target.notebook {
            let saved = ctx.call(json!({
                "op":"setNotebookIcon", "vaultId":self.vault, "path":path,
                "rev":(!target.rev.is_empty()).then_some(&target.rev),
                "icon":(!icon.is_empty()).then_some(icon)
            }))?;
            ensure!(
                saved["kind"] == "notebook"
                    && saved["path"] == *path
                    && (target.id.is_empty() || saved["id"] == target.id)
                    && saved["icon"].as_str().unwrap_or_default() == icon,
                "未能确认图标，请刷新笔记树"
            );
            return Ok(None);
        }
        if self.current_document() {
            // 当前篇可有尚未保存的编辑或独立密码。仅编辑器拥有草稿及相应授权。
            if !target.id.is_empty() {
                self.check(&ctx.call(json!({"op":"metadata","id":target.id}))?)?;
            }
            return Ok(Some(icon.to_owned()));
        }
        let mut current = ctx.call(json!({"op":"get","id":target.id}))?;
        self.check(&current)?;
        // 核心 save 会剥离系统字段，保留正文、父级及其他未在侧栏展示的元数据。
        current["icon"] = json!(icon);
        let saved = ctx.call(json!({
            "op":"save","kind":"note","id":target.id,"rev":target.rev,"data":current
        }))?;
        ensure!(
            saved["id"] == target.id && saved["icon"] == icon,
            "未能确认图标，请刷新笔记树"
        );
        Ok(None)
    }

    fn visible(&self) -> &[usize] {
        let first = self.row * COLUMNS;
        &self.matches[first..(first + CAPACITY).min(self.matches.len())]
    }

    fn last_row(&self) -> usize {
        self.matches.len().div_ceil(COLUMNS).saturating_sub(ROWS)
    }

    fn filter(&mut self, query: &str) {
        self.matches = results(self.group, query);
        self.row = 0;
        self.residual = 0.;
        self.drawn = false;
    }

    fn scroll(&mut self, rows: isize) {
        let next = self.row.saturating_add_signed(rows).min(self.last_row());
        if next != self.row {
            self.row = next;
            self.drawn = false;
        }
    }

    fn page(&mut self, direction: isize) -> Option<&'static str> {
        self.scroll(direction * ROWS as isize);
        None
    }

    fn action(&mut self, ctx: &mut Ctx, id: &str) -> Option<&'static str> {
        match id {
            "emoji.default" => return Some(""),
            "emoji.prev" => return self.page(-1),
            "emoji.next" => return self.page(1),
            _ => {}
        }
        let (action, index) = id.split_once(':')?;
        let index = index.parse::<usize>().ok()?;
        match action {
            "emoji.group" if index < GROUPS.len() => {
                self.group = index;
                ctx.set(QUERY, "");
                self.filter("");
                ctx.focus(QUERY);
                None
            }
            "emoji.pick" if self.visible().contains(&index) => Some(CATALOG[index].icon),
            _ => None,
        }
    }
}
