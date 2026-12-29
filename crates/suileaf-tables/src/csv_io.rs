//! Text-only interchange. Import never evaluates formulas or infers numbers.

use std::borrow::Cow;
use std::collections::HashSet;

use anyhow::{Context, Result, bail, ensure};
use csv::{QuoteStyle, ReaderBuilder, Terminator, WriterBuilder};
use serde_json::{Map, Value, json};

const MAX_BYTES: usize = 16 * 1024 * 1024;
const MAX_COLUMNS: usize = 512;
const MAX_ROWS: usize = 100_000;
const MAX_CELLS: usize = 1_000_000;

fn within_limits(width: usize, height: usize) -> Result<()> {
    ensure!((1..=MAX_COLUMNS).contains(&width), "表格列数须为 1 至 512");
    ensure!(
        height <= MAX_ROWS && width * height <= MAX_CELLS,
        "表格超过 10 万行或 100 万格"
    );
    Ok(())
}

fn delimiter(text: &str) -> u8 {
    // A tab in the unquoted header wins, even if a TSV title contains commas.
    let mut quoted = false;
    for byte in text.trim_start_matches(['\n', '\r']).bytes() {
        match byte {
            b'"' => quoted = !quoted,
            b'\t' if !quoted => return b'\t',
            b'\r' | b'\n' if !quoted => break,
            _ => {}
        }
    }
    b','
}

// csv::Reader is intentionally permissive about stray and unterminated quotes.
// Check these before allocating a record, including the maximum width.
fn validate(text: &str, sep: u8) -> Result<()> {
    let (mut start, mut quoted, mut closed) = (true, false, false);
    let mut width = 1;
    let mut bytes = text.bytes().peekable();
    while let Some(b) = bytes.next() {
        if quoted {
            if b == b'"' && bytes.next_if_eq(&b'"').is_none() {
                quoted = false;
                closed = true;
            }
        } else if b == sep || matches!(b, b'\n' | b'\r') {
            width = if b == sep { width + 1 } else { 1 };
            ensure!(width <= MAX_COLUMNS, "表格超过 512 列");
            start = true;
            closed = false;
        } else {
            ensure!(!closed, "结束引号后需要分隔符或换行");
            if b == b'"' {
                ensure!(start, "字段内的双引号须成对转义");
                quoted = true;
            }
            start = false;
        }
    }
    ensure!(!quoted, "表格字段引号未闭合");
    Ok(())
}

/// Parse a UTF-8 CSV or TSV with a header. Synthetic columns are c1, c2, ...
/// The caller supplies stable row IDs only when committing the import.
pub fn parse_csv(input: &str) -> Result<Value> {
    ensure!(input.len() <= MAX_BYTES, "导入文件超过 16 MiB");
    ensure!(!input.contains('\0'), "表格含有 NUL 字符");
    let text = input.strip_prefix('\u{feff}').unwrap_or(input);
    let sep = delimiter(text);
    validate(text, sep)?;
    let mut reader = ReaderBuilder::new()
        .delimiter(sep)
        .from_reader(text.as_bytes());
    let header = reader.headers().context("无法读取表头")?;
    within_limits(header.len(), 0)?;
    let mut names = HashSet::new();
    let mut columns = Vec::new();
    let mut keys = Vec::new();
    for (i, name) in header.iter().enumerate() {
        ensure!(
            !name.trim().is_empty() && names.insert(name.trim()),
            "第 {} 列名称为空或重复",
            i + 1
        );
        let key = format!("c{}", i + 1);
        columns.push(json!({"id":key,"name":name,"kind":"text"}));
        keys.push(key);
    }
    let mut rows = Vec::new();
    for (idx, record) in reader.records().enumerate() {
        within_limits(keys.len(), idx + 1)?;
        let record = record.with_context(|| format!("第 {} 条数据格式或列数有误", idx + 1))?;
        let row: Map<_, _> = keys
            .iter()
            .cloned()
            .zip(record.iter().map(Value::from))
            .collect();
        rows.push(Value::Object(row));
    }
    let mut result = Map::new();
    result.insert("columns".into(), Value::Array(columns));
    result.insert("rows".into(), Value::Array(rows));
    Ok(Value::Object(result))
}

fn signed_decimal(s: &str) -> bool {
    let Some(rest) = s.strip_prefix(['+', '-']) else {
        return false;
    };
    let (whole, fraction) = rest.split_once('.').unwrap_or((rest, ""));
    (!whole.is_empty() || !fraction.is_empty())
        && whole
            .bytes()
            .chain(fraction.bytes())
            .all(|b| b.is_ascii_digit())
}

fn printable(value: &Value) -> Result<Cow<'_, str>> {
    let s = match value {
        Value::Null => return Ok(Cow::Borrowed("")),
        Value::String(s) => s.as_str(),
        _ => return Ok(Cow::Owned(serde_json::to_string(value)?)),
    };
    ensure!(!s.contains('\0'), "表格含有 NUL 字符");
    let prefix =
        s.trim_start_matches(|c: char| c.is_whitespace() || c.is_control() || c == '\u{feff}');
    if s.starts_with(['\t', '\n', '\r'])
        || (prefix.starts_with(['=', '+', '-', '@', '＝', '＋', '－', '＠'])
            && !signed_decimal(prefix))
    {
        return Ok(Cow::Owned(format!("'{s}")));
    }
    Ok(Cow::Borrowed(s))
}

fn export(table: &Value, rows: &[Value], sep: u8) -> Result<String> {
    ensure!(
        table["locked"] != true && table["deleted"] != true && table["conflict"] != true,
        "数据表不可导出"
    );
    let cols = table["columns"].as_array().context("缺少表格定义")?;
    within_limits(cols.len(), rows.len())?;
    let mut ids = HashSet::new();
    let mut names = HashSet::new();
    let mut safe_names = HashSet::new();
    let mut fields = Vec::new();
    for (i, col) in cols.iter().enumerate() {
        let id = col["id"].as_str().context("缺少列标识")?;
        let name = col["name"].as_str().context("缺少列名")?;
        ensure!(
            !id.trim().is_empty() && ids.insert(id),
            "第 {} 列标识无效",
            i + 1
        );
        ensure!(
            !name.trim().is_empty() && names.insert(name.trim()),
            "第 {} 列名称为空或重复",
            i + 1
        );
        ensure!(
            safe_names.insert(printable(&col["name"])?.trim().to_owned()),
            "第 {} 列转义后重名",
            i + 1
        );
        fields.push((id, &col["name"]));
    }
    let mut writer = WriterBuilder::new()
        .delimiter(sep)
        .quote_style(QuoteStyle::Always)
        .terminator(Terminator::CRLF)
        .from_writer(Vec::new());
    let mut size = 0;
    for row in std::iter::once(None).chain(rows.iter().map(Some)) {
        if let Some(r) = row {
            ensure!(r.is_object(), "导出行格式错误");
            ensure!(
                r["locked"] != true && r["deleted"] != true && r["conflict"] != true,
                "请先排除锁定、删除或冲突行"
            );
            ensure!(
                r["tableId"].is_null() || r["tableId"] == table["id"],
                "导出行不属于所选数据表"
            );
        }
        for &(id, name) in &fields {
            let cell = printable(row.map_or(name, |r| &r[id]))?;
            // Two surrounding quotes, delimiter, and one extra byte per embedded quote.
            size += cell.len() + 3 + cell.bytes().filter(|&b| b == b'"').count();
            ensure!(size < MAX_BYTES, "导出文件超过 16 MiB");
            writer.write_field(cell.as_bytes())?;
        }
        size += 1; // CRLF replaces the last delimiter.
        writer.write_record(std::iter::empty::<&str>())?;
    }
    let Ok(bytes) = writer.into_inner() else {
        bail!("写入表格失败")
    };
    Ok(String::from_utf8(bytes)?)
}

/// Export in schema order, quoting all fields and escaping formula-like text.
pub fn export_csv(table: &Value, rows: &[Value]) -> Result<String> {
    export(table, rows, b',')
}

/// Export tab-separated records with the same safety rules as CSV.
pub fn export_tsv(table: &Value, rows: &[Value]) -> Result<String> {
    export(table, rows, b'\t')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_text_and_schema_order() -> Result<()> {
        let parsed = parse_csv(
            "\u{feff}金额\t说明,备注\t编码\r\n-1.2300\t\"一,\n\"\"二\"\"\"\t0001\n0\t  \t",
        )?;
        assert_eq!(parsed["columns"][1]["name"], "说明,备注");
        assert_eq!(
            parsed["rows"][0],
            json!({"c1":"-1.2300","c2":"一,\n\"二\"","c3":"0001"})
        );
        assert_eq!(parsed["rows"][1], json!({"c1":"0","c2":"  ","c3":""}));
        for &sep in b",\t" {
            let text = export(&parsed, parsed["rows"].as_array().unwrap(), sep)?;
            assert_eq!(parse_csv(&text)?, parsed);
        }
        Ok(())
    }

    #[test]
    fn safe_output_and_private_columns() -> Result<()> {
        let table = json!({"columns":[{"id":"b","name":"=1"},{"id":"a","name":"值"}]});
        let rows = vec![
            json!({"a":"-2.00","b":"\t@X","x":"private"}),
            json!({"a":"  ＝Y","b":"+1+2"}),
        ];
        let text = export_csv(&table, &rows)?;
        assert!(!text.contains("private"));
        let out = parse_csv(&text)?;
        assert_eq!(out["columns"][0]["name"], "'=1");
        assert_eq!(out["rows"][0], json!({"c1":"'\t@X","c2":"-2.00"}));
        assert_eq!(out["rows"][1], json!({"c1":"'+1+2","c2":"'  ＝Y"}));
        assert!(export_csv(&table, &[json!({"locked":true,"a":"unreadable"})]).is_err());
        let collision = json!({"columns":[{"id":"x","name":"=A"},{"id":"y","name":"'=A"}]});
        assert!(export_csv(&collision, &[]).is_err());
        Ok(())
    }

    #[test]
    fn rejects_entire_invalid_batch() {
        for input in [
            "",
            "a,a",
            "a,",
            "a,b\n1",
            "a\n\"x",
            "a\n\"b\"c",
            "a\nb\"c",
            "a\n\0",
        ] {
            assert!(parse_csv(input).is_err());
        }
        assert!(parse_csv(&",".repeat(512)).is_err());
        assert!(within_limits(11, 100_000).is_err());
        assert!(within_limits(10, 100_000).is_ok());
        assert!(within_limits(1, 100_001).is_err());
    }
}
