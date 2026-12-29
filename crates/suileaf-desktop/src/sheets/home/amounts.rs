//! 保留共享引擎输出的小数及符号。分组和缩放仅用于显示，不经过浮点金额转换。

use super::*;
use plinth_render::Faux;

fn money(currency: &str, value: &str) -> String {
    let symbol = match currency {
        "CNY" => "¥",
        "USD" => "$",
        "EUR" => "€",
        "GBP" => "£",
        "JPY" => "¥",
        _ => currency,
    };
    let value = forms::money(value);
    format!("{symbol} {value}")
}

fn figure(ui: &mut Ui, r: Rect, label: &str, max: f32, ink: Color) -> bool {
    let normal = ui.f.measure(FontKind::Mono, max, label);
    let size = (max * (r.w / normal.max(1.)).min(1.)).floor();
    if size < 12. {
        ui.label(r, "悬停查看金额", 13., theme::muted());
        return false;
    }
    let metrics = ui.f.metrics(FontKind::Mono, size);
    let baseline = r.y + (r.h + metrics.ascent - metrics.descent) * 0.5;
    ui.f.text_faux(
        FontKind::Mono,
        Faux {
            bold: max > 16.,
            ..Faux::default()
        },
        size,
        r.x,
        baseline,
        label,
        ink,
        r,
    );
    true
}

impl Sheets {
    pub(super) fn draw_amounts(&self, ui: &mut Ui, area: Rect, code: &str) {
        let selected = &self.result["ledger"];
        let all = &self.result["ledgerTotals"];
        let filtered = !list(&self.view["filters"]).is_empty();
        let gap = 14.;
        let width = (area.w - 2. * gap) / 3.;
        let mut hover = None;
        for (i, (key, title, icon, color)) in [
            ("income", "收入", "arrow-down-left", income()),
            ("expense", "支出", "arrow-up-right", expense()),
            (
                "balance",
                "结余",
                "scale",
                Color::hex(if theme::dark() { 0x94ceff } else { 0x2675ad }),
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let r = Rect::new(area.x + i as f32 * (width + gap), area.y, width, area.h);
            ui.glass(r, 21.);
            ui.fill(r.inset(1., 1.), color.alpha(0.027), 20.);
            let icon_r = Rect::new(r.x + 17., r.y + 14., 26., 26.);
            ui.fill(icon_r, color.alpha(0.105), 13.);
            ui.icon(icon_r.inset(5., 5.), icon, color);
            ui.bold(
                Rect::new(icon_r.right() + 8., icon_r.y, r.w - 64., icon_r.h),
                title,
                13.,
                theme::ink().alpha(0.78),
            );
            let amount = money(code, summary(selected, code, key));
            let number = Rect::new(r.x + 19., r.y + 43., r.w - 37., 38.);
            if !figure(ui, number, &amount, 25., theme::ink()) && ui.hover(number) {
                hover = Some((number, amount));
            }
            if filtered {
                ui.label(
                    Rect::new(number.x, r.y + 80., 31., 22.),
                    "全表",
                    12.,
                    theme::muted(),
                );
                let secondary = Rect::new(number.x + 32., r.y + 80., number.w - 32., 22.);
                let full = money(code, summary(all, code, key));
                if !figure(ui, secondary, &full, 12., theme::muted()) && ui.hover(secondary) {
                    hover = Some((secondary, full));
                }
            }
        }
        if let Some((r, amount)) = hover {
            let width = (ui.f.measure(FontKind::Mono, 14., &amount) + 38.).min(area.w);
            let tip = Rect::new(r.x.min(area.right() - width), r.y - 36., width, 36.);
            ui.fill(tip, theme::ink(), 14.);
            figure(ui, tip.inset(14., 0.), &amount, 14., theme::bg());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_preserves_precision_and_negative_balance() {
        assert_eq!(forms::money("-10003.2800"), "-10,003.2800");
        assert_eq!(forms::money("0.00001"), "0.00001");
        assert_eq!(
            money("CNY", "1200000000000000000.20"),
            "¥ 1,200,000,000,000,000,000.20"
        );
        assert_eq!(money("HKD", "120.00"), "HKD 120.00");
    }
}
