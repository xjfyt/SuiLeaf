//! 文档图标只解释静态 Unicode，不执行动态参数或解析外部资源。
use regex::Regex;
use serde_json::Value;
use std::sync::LazyLock;

/// 解码思源的十六进制码位序列，也接受来源已保存的单个 Unicode 表情。
/// 旧版导入保留了编码文本，可在读取时经此函数得到相同的展示结果。
/// 空串、去除空白后超过 128 字节的值、无效码位及外部资源均返回 None。
pub fn siyuan_emoji(value: &str) -> Option<String> {
    // 只允许一个图形、连接序列、旗帜或键帽。不要把任意 ASCII 标识、
    // 文件名、URL 或含控制字符的文本误当成可渲染的图标。
    static EMOJI: LazyLock<Option<Regex>> = LazyLock::new(|| {
        Regex::new(concat!(
            r"\A(?:\p{Regional_Indicator}{2}",
            r"|[#*0-9]\u{FE0F}?\u{20E3}",
            r"|\u{1F3F4}[\u{E0030}-\u{E0039}\u{E0061}-\u{E007A}]+\u{E007F}",
            r"|\p{Extended_Pictographic}\u{FE0F}?\p{Emoji_Modifier}?",
            r"(?:\u{200D}\p{Extended_Pictographic}\u{FE0F}?\p{Emoji_Modifier}?)*",
            r")\z"
        ))
        .ok()
    });
    let value = value.trim();
    if value.is_empty() || value.len() > 128 {
        return None;
    }
    let emoji = if value.is_ascii() {
        value
            .split('-')
            .map(|part| {
                if !(1..=6).contains(&part.len()) || !part.bytes().all(|b| b.is_ascii_hexdigit()) {
                    return None;
                }
                char::from_u32(u32::from_str_radix(part, 16).ok()?)
            })
            .collect::<Option<String>>()?
    } else {
        value.to_owned()
    };
    EMOJI.as_ref()?.is_match(&emoji).then_some(emoji)
}

/// 仅在来源指定了图标而无法映射时返回 false。原始值不作渲染用途。
pub(super) fn apply(target: &mut Value, source: &Value) -> bool {
    let Some(raw) = source.as_str().filter(|s| !s.trim().is_empty()) else {
        return true;
    };
    target["sourceIcon"] = raw.into();
    if let Some(icon) = siyuan_emoji(raw) {
        target["icon"] = icon.into();
        true
    } else {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_flags_joined_emoji_keycaps_and_variation_selectors() {
        for (encoded, glyph) in [
            (" 1f331 ", "🌱"),
            ("2764-FE0F", "❤️"),
            ("1F1E8-1F1F3", "🇨🇳"),
            ("1f469-1f3fb-200d-1f33e", "👩🏻‍🌾"),
            ("0031-fe0f-20e3", "1️⃣"),
            (
                "1f3f4-e0067-e0062-e0065-e006e-e0067-e007f",
                "🏴\u{e0067}\u{e0062}\u{e0065}\u{e006e}\u{e0067}\u{e007f}",
            ),
        ] {
            assert_eq!(siyuan_emoji(encoded).as_deref(), Some(glyph));
            assert_eq!(siyuan_emoji(glyph).as_deref(), Some(glyph));
        }
    }

    #[test]
    fn rejects_non_emoji_and_malformed_sequences() {
        for value in [
            "",
            "1",
            "20",
            "D800",
            "110000",
            "1f331-",
            "1f331-200d",
            "+1f331",
            "1f331-0A",
            "🍂🍁",
            "a.svg",
            "../图标.png",
            "🕐/🕐",
            "api/icon/getDynamicIcon?type=1",
            "https://example.invalid/icon.svg",
        ] {
            assert!(siyuan_emoji(value).is_none(), "{value}");
        }
    }
}
