//! 回收站、受保护的分支密码表单及版本对比的窗口布局。
use super::*;

// 同一套圆形底托用于行图标、空态和锁提示。轮廓与高光随图标尺寸缩放。
fn medallion(ui: &mut Ui<'_, '_>, r: Rect, icon: &str, tone: Color) {
    let dark = theme::dark();
    ui.fill(r, tone.alpha(if dark { 0.15 } else { 0.10 }), r.w / 2.);
    let rim = if ui.surface.increased_contrast {
        tone
    } else if dark {
        tone.alpha(0.26)
    } else {
        WHITE.alpha(0.88)
    };
    ui.border(r, rim, r.w / 2.);
    let inset = r.w * 0.24;
    ui.icon(r.inset(inset, inset), icon, tone);
}

impl Recovery {
    pub(super) fn list(&mut self, ui: &mut Ui<'_, '_>, a: Rect) {
        let n = self.items.len();
        ui.icon_button(
            Rect::new(a.right() - 36., a.y, 36., 36.),
            "recovery.refresh",
            "refresh",
            "刷新列表",
        );
        if n == 0 {
            let (icon, title, detail, color) = if !self.loaded {
                (
                    "alert",
                    "未能读取列表",
                    "请刷新重试，或检查笔记库是否已解锁。",
                    theme::red(),
                )
            } else if self.conflicts {
                (
                    "check",
                    "没有待处理的冲突",
                    "需要手动选择版本的记录会显示在这里。",
                    theme::accent(),
                )
            } else {
                (
                    "trash",
                    "回收站是空的",
                    "移入回收站的内容可在这里预览和恢复。",
                    theme::accent(),
                )
            };
            let x = a.x + a.w / 2.;
            let y = a.y + (a.h - 174.) * 0.43;
            medallion(ui, Rect::new(x - 39., y, 78., 78.), icon, color);
            ui.center(Rect::new(a.x, y + 94., a.w, 32.), title, 20., theme::ink());
            ui.center(
                Rect::new(a.x, y + 130., a.w, 24.),
                detail,
                14.,
                theme::muted(),
            );
            return;
        }
        let counter = if self.conflicts {
            format!("{n} 条记录需要核对")
        } else {
            format!("{n} 条记录可恢复")
        };
        ui.bold(
            Rect::new(a.x + 6., a.y, a.w - 64., 36.),
            &counter,
            16.,
            theme::ink(),
        );

        self.page_size = (((a.h - 112.) / ROW).floor() as usize).max(1);
        self.offset = self.offset.min(n.saturating_sub(self.page_size));
        let end = (self.offset + self.page_size).min(n);
        let group = Rect::new(a.x, a.y + 48., a.w, (end - self.offset) as f32 * ROW + 12.);
        ui.glass(group, 24.);
        for (row, item) in self.items[self.offset..end].iter().enumerate() {
            let r = Rect::new(
                group.x + 6.,
                group.y + 6. + ROW * row as f32,
                group.w - 12.,
                ROW,
            );
            if ui.hover(r) {
                ui.fill(r, theme::tint().alpha(0.65), 18.);
            }
            if row > 0 {
                ui.fill(
                    Rect::new(r.x + 70., r.y, r.w - 90., 1.),
                    theme::line().alpha(0.5),
                    0.,
                );
            }
            let icon = if item.locked {
                "lock"
            } else if self.conflicts {
                "conflicts"
            } else {
                "trash"
            };
            medallion(
                ui,
                Rect::new(r.x + 14., r.y + 15., 42., 42.),
                icon,
                theme::accent(),
            );
            let title = if self.conflicts {
                format!(
                    "{}    ·    {} 个待选版本",
                    item.kind_label(),
                    item.heads.len()
                )
            } else {
                item.kind_label().to_owned()
            };
            ui.bold(
                Rect::new(r.x + 70., r.y + 10., r.w - 206., 27.),
                &title,
                15.,
                theme::ink(),
            );
            ui.label(
                Rect::new(r.x + 70., r.y + 37., r.w - 206., 23.),
                &format!(
                    "记录 {}    ·    版本 {}",
                    short(&item.id),
                    short(&item.token)
                ),
                13.,
                theme::muted(),
            );
            let action = if item.locked {
                "解锁查看"
            } else if self.conflicts {
                "比较版本"
            } else {
                "预览并恢复"
            };
            let key = format!("recovery.entry.{}", self.offset + row);
            ui.pill(
                Rect::new(r.right() - 120., r.y + 19., 104., 34.),
                &key,
                action,
                ui.hover(r),
            );
            ui.hit(r, &key);
        }
        if n <= self.page_size {
            return;
        }
        let y = group.bottom() + 14.;
        ui.label(
            Rect::new(a.x + 8., y, a.w - 200., 34.),
            &format!("第 {} 至 {end} 项，共 {n} 项", self.offset + 1),
            13.,
            theme::muted(),
        );
        if self.offset > 0 {
            ui.button(
                Rect::new(a.right() - 176., y, 82., 34.),
                "recovery.previous",
                "上一页",
            );
        }
        if end < n {
            ui.button(
                Rect::new(a.right() - 82., y, 82., 34.),
                "recovery.next",
                "下一页",
            );
        }
    }

    fn unlock_form(&self, ui: &mut Ui<'_, '_>, a: Rect) {
        let Ok(item) = self.selected() else {
            return;
        };
        let separate = self.conflicts && !item.protected.is_empty();
        let h = if separate { 286. } else { 238. };
        let card = Rect::new(
            a.x + (a.w - 448.) / 2.,
            a.y + 46. + (a.h - h - 46.) * 0.40,
            448.,
            h,
        );
        ui.glass(card, 28.);
        let x = card.x + 30.;
        let y = card.y + 26.;
        let w = card.w - 60.;
        medallion(ui, Rect::new(x, y, 48., 48.), "lock", theme::accent());
        ui.bold(
            Rect::new(x + 62., y - 3., w - 62., 28.),
            if self.conflicts {
                "解锁并比较版本"
            } else {
                "查看受保护的历史版本"
            },
            18.,
            theme::ink(),
        );
        ui.label(
            Rect::new(x + 62., y + 25., w - 62., 24.),
            "请输入这条记录的独立密码。",
            14.,
            theme::muted(),
        );
        ui.field(Rect::new(x, y + 74., w, 44.), PASS, "单篇密码", true);
        ui.primary(
            Rect::new(x, y + 136., w, 42.),
            "recovery.unlock",
            "解锁并预览",
        );
        if separate {
            ui.pill(
                Rect::new(x + (w - 174.) / 2., y + 194., 174., 36.),
                "recovery.separate",
                "各版本密码不同",
                false,
            );
        }
    }

    fn branch_form(&self, ui: &mut Ui<'_, '_>, a: Rect) {
        let Ok(item) = self.selected() else {
            return;
        };
        let start = self.group * GROUP;
        let n = item.protected.len();
        let h = 268. + 52. * n.min(GROUP) as f32;
        let card = Rect::new(
            a.x + (a.w - 588.) / 2.,
            a.y + 46. + (a.h - h - 46.) * 0.36,
            588.,
            h,
        );
        ui.glass(card, 28.);
        let x = card.x + 26.;
        let y = card.y;
        let w = card.w - 52.;
        medallion(ui, Rect::new(x, y + 21., 48., 48.), "lock", theme::accent());
        ui.bold(
            Rect::new(x + 62., y + 17., w - 62., 28.),
            "分别解锁各版本",
            18.,
            theme::ink(),
        );
        let detail = match item.kind.as_str() {
            "asset" => "请与所属笔记使用相同的新密码。确认选择后才生效。",
            "note" => "若附件也有冲突，请先处理附件，再用同一新密码处理笔记。",
            _ => "预览不会修改密码。确认选择后，将使用新密码保护记录。",
        };
        ui.label(
            Rect::new(x + 62., y + 45., w - 62., 24.),
            detail,
            14.,
            theme::muted(),
        );
        let half = (w - 14.) / 2.;
        ui.field(
            Rect::new(x, y + 87., half, 42.),
            PASS,
            "新密码，至少 8 个字符",
            true,
        );
        ui.field(
            Rect::new(x + half + 14., y + 87., half, 42.),
            CONFIRM_PASS,
            "再次输入新密码",
            true,
        );
        ui.fill(Rect::new(x, y + 146., w, 1.), theme::line().alpha(0.55), 0.);
        ui.bold(
            Rect::new(x, y + 157., w - 164., 32.),
            &format!("原密码    ·    共 {n} 个加锁版本"),
            14.,
            theme::ink(),
        );
        if start > 0 {
            ui.pill(
                Rect::new(card.right() - 180., y + 157., 72., 32.),
                "recovery.prev-group",
                "上一组",
                false,
            );
        }
        if start + GROUP < n {
            ui.pill(
                Rect::new(card.right() - 98., y + 157., 72., 32.),
                "recovery.next-group",
                "下一组",
                false,
            );
        }
        for (row, c) in item.protected.iter().skip(start).take(GROUP).enumerate() {
            let top = y + 200. + row as f32 * 52.;
            ui.label(Rect::new(x, top, 210., 40.), &c.label, 14., theme::ink());
            ui.field(
                Rect::new(x + 218., top, w - 218., 40.),
                &branch_key(start + row),
                "该版本的原密码",
                true,
            );
        }
        let bottom = card.bottom() - 62.;
        ui.button(
            Rect::new(x, bottom, 144., 38.),
            "recovery.separate",
            "使用同一密码",
        );
        ui.primary(
            Rect::new(x + w - 162., bottom, 162., 38.),
            "recovery.unlock",
            "解锁并预览",
        );
    }

    pub(super) fn preview(&mut self, ui: &mut Ui<'_, '_>, a: Rect) {
        ui.button(Rect::new(a.x, a.y, 98., 36.), "recovery.back", "返回列表");
        let total = self.previews.len();
        if total == 0 {
            if self.separate {
                self.branch_form(ui, a);
            } else {
                self.unlock_form(ui, a);
            }
            return;
        }

        let count = if self.conflicts { 2 } else { 1 };
        let first = self.first;
        let title = if self.conflicts {
            format!("比较候选版本    ·    共 {total} 版")
        } else {
            format!("删除前的内容    ·    共 {total} 版")
        };
        ui.bold(
            Rect::new(a.x + 118., a.y, a.w - 310., 36.),
            &title,
            15.,
            theme::ink(),
        );
        if first > 0 {
            ui.button(
                Rect::new(a.right() - 176., a.y, 82., 36.),
                "recovery.newer",
                "上一版",
            );
        }
        if first + count < total {
            ui.button(
                Rect::new(a.right() - 82., a.y, 82., 36.),
                "recovery.older",
                "下一版",
            );
        }
        let gap = 16.;
        let w = if self.conflicts {
            (a.w - gap) / 2.
        } else {
            a.w
        };
        let visible = &mut self.previews[first..first + count];
        for v in visible.iter_mut() {
            v.wrap(w - 48., |text| ui.width(text, 14.));
        }
        let lines = visible.iter().map(|v| v.lines.len()).max().unwrap_or(0);
        // 只有超出一屏时才为同步滚动控件留出一行。
        let mut h = (a.h - 118.).max(156.);
        let capacity = |height: f32| ((height - 128.) / LINE_HEIGHT).floor() as usize;
        if lines > capacity(h) {
            h = (h - 42.).max(156.);
        }
        let rows = capacity(h);
        self.max_line = lines.saturating_sub(rows);
        self.line = self.line.min(self.max_line);
        for i in 0..count {
            let card = Rect::new(a.x + (w + gap) * i as f32, a.y + 52., w, h);
            self.version_card(ui, card, first + i, rows);
        }
        if self.max_line > 0 {
            let y = a.bottom() - 98.;
            ui.label(
                Rect::new(a.x + 8., y, a.w - 170., 32.),
                &format!(
                    "第 {} 至 {} 行    ·    共 {lines} 行",
                    self.line + 1,
                    (self.line + rows).min(lines)
                ),
                13.,
                theme::muted(),
            );
            ui.pill(
                Rect::new(a.right() - 144., y, 68., 32.),
                "recovery.up",
                "上滚",
                false,
            );
            ui.pill(
                Rect::new(a.right() - 68., y, 68., 32.),
                "recovery.down",
                "下滚",
                false,
            );
        }
        self.confirmation(ui, Rect::new(a.x, a.bottom() - 54., a.w, 54.));
    }

    fn version_card(&self, ui: &mut Ui<'_, '_>, card: Rect, index: usize, rows: usize) {
        let v = &self.previews[index];
        let side = index - self.first;
        let selected = self.confirm == Some(index);
        let tone = if v.deleted {
            theme::red()
        } else if self.conflicts && side == 1 {
            theme::gold()
        } else {
            theme::accent()
        };
        ui.glass(card, 23.);
        if selected {
            let border = if ui.surface.increased_contrast {
                tone
            } else {
                tone.alpha(0.85)
            };
            ui.border(card, border, 23.);
        }
        let x = card.x + 22.;
        let w = card.w - 44.;
        ui.bold(
            Rect::new(x, card.y + 13., w - 110., 30.),
            &format!("版本 {}", index + 1),
            16.,
            if v.deleted {
                theme::red()
            } else {
                theme::ink()
            },
        );
        ui.right(
            Rect::new(card.right() - 126., card.y + 13., 104., 30.),
            &short(&v.rev),
            13.,
            theme::muted(),
        );
        ui.fill(
            Rect::new(x, card.y + 50., w, 1.),
            theme::line().alpha(0.55),
            0.,
        );

        if v.deleted {
            // 对侧滚动时保留删除提示，防止把删除版本误判为空白笔记。
            let y = card.y + (card.h - 82.) * 0.5;
            medallion(
                ui,
                Rect::new(card.x + (card.w - 46.) * 0.5, y, 46., 46.),
                "trash",
                theme::red(),
            );
            ui.center(
                Rect::new(x, y + 54., w, 28.),
                v.body.as_str(),
                14.,
                theme::ink(),
            );
        } else {
            let y = card.y + 62.;
            if self.conflicts {
                let other = &self.previews[self.first + 1 - side];
                let contrast = ui.surface.increased_contrast;
                let fill = tone.alpha(match (theme::dark(), contrast) {
                    (true, true) => 0.19,
                    (true, false) => 0.13,
                    (false, true) => 0.16,
                    (false, false) => 0.09,
                });
                let marker = if contrast { tone } else { tone.alpha(0.7) };
                let differs = |row: usize| {
                    let line = self.line + row;
                    v.line(line)
                        .is_some_and(|t| !t.is_empty() && other.line(line) != Some(t))
                };
                // 相邻的不同内容使用一整片底色，保留正文行间距。
                let mut row = 0;
                while row < rows {
                    if !differs(row) {
                        row += 1;
                        continue;
                    }
                    let start = row;
                    while row < rows && differs(row) {
                        row += 1;
                    }
                    let band = Rect::new(
                        x - 8.,
                        y + start as f32 * LINE_HEIGHT,
                        w + 16.,
                        (row - start) as f32 * LINE_HEIGHT,
                    );
                    ui.fill(band, fill, 6.);
                    ui.fill(Rect::new(band.x, band.y + 2., 2., band.h - 4.), marker, 1.);
                }
            }
            for row in 0..rows {
                if let Some(text) = v.line(self.line + row) {
                    ui.label(
                        Rect::new(x, y + row as f32 * LINE_HEIGHT, w, LINE_HEIGHT),
                        text,
                        14.,
                        theme::ink(),
                    );
                }
            }
        }

        let action = Rect::new(card.right() - 154., card.bottom() - 54., 134., 36.);
        if self.confirm.is_none() {
            let label = if v.deleted {
                "保留删除状态"
            } else if self.conflicts {
                "保留这一版"
            } else {
                "恢复这一版"
            };
            let key = format!("recovery.pick.{index}");
            if v.deleted {
                ui.button(action, &key, label);
            } else {
                ui.pill(action, &key, label, true);
            }
        } else if selected {
            ui.icon(
                Rect::new(action.right() - 72., action.y + 8., 20., 20.),
                "check",
                tone,
            );
            ui.right(
                Rect::new(action.right() - 48., action.y, 44., action.h),
                "已选",
                14.,
                tone,
            );
        }
    }

    fn confirmation(&self, ui: &mut Ui<'_, '_>, r: Rect) {
        let Some(index) = self.confirm else {
            let text = if self.conflicts {
                "色块标记同一行的不同内容。请核对完整版本后再选择。"
            } else {
                "选择要恢复的内容后，再确认写入。"
            };
            ui.label(
                Rect::new(r.x + 8., r.y, r.w - 16., r.h),
                text,
                13.,
                theme::muted(),
            );
            return;
        };
        let deleted = self.previews[index].deleted;
        let msg = match (deleted, self.separate) {
            (true, true) => format!("按版本 {} 维持删除，恢复时需使用新密码。", index + 1),
            (false, true) => format!("使用版本 {} 作为当前内容，改用新密码保护。", index + 1),
            (true, false) => format!("选用版本 {} 并维持删除，仍可从回收站恢复。", index + 1),
            (false, false) => format!("使用版本 {} 作为当前内容，旧版保留在历史中。", index + 1),
        };
        ui.glass(r, 22.);
        ui.icon(
            Rect::new(r.x + 16., r.y + 17., 20., 20.),
            if deleted { "alert" } else { "check" },
            if deleted {
                theme::red()
            } else {
                theme::accent()
            },
        );
        ui.label(
            Rect::new(r.x + 46., r.y, r.w - 276., r.h),
            &msg,
            13.,
            if deleted { theme::red() } else { theme::ink() },
        );
        ui.button(
            Rect::new(r.right() - 210., r.y + 9., 78., 36.),
            "recovery.cancel",
            "取消",
        );
        ui.primary(
            Rect::new(r.right() - 122., r.y + 9., 112., 36.),
            "recovery.confirm",
            if self.conflicts {
                "确认选择"
            } else {
                "确认恢复"
            },
        );
    }
}
