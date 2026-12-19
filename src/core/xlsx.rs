//! Excel の .xlsx を、シートごとの CSV にして一時フォルダへ書き出す（読み込みは CSV と同じ流れ）。
//!
//! .xlsx は ZIP の中に XML が入ったもの。新しい部品を増やさないよう、ZIP は zip、XML は
//! ここの小さな読み取りで扱う。値と共有文字列だけを読み、式は計算済みの値を使う。
//! 日付の書式が付いたセルは「年/月/日 時:分:秒.ミリ秒」にする（Excel の日付は 1899/12/30 からの日数）。

use super::time::format_timestamp_full_into;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// 拡張子が .xlsx（マクロ付きの .xlsm も）か
pub fn is_xlsx(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("xlsx") || e.eq_ignore_ascii_case("xlsm"))
}

/// シートを CSV にして out_dir へ書き出し、書き出したファイルを返す。
/// ファイル名は「ブック.xlsx.csv」（シートが 2 枚以上なら「ブック.xlsx [シート名].csv」）。
/// 画面には末尾の .csv を除いて出す（sheet_display_name）
pub fn xlsx_to_csv(path: &Path, out_dir: &Path) -> Option<Vec<PathBuf>> {
    let f = std::fs::File::open(path).ok()?;
    let mut zip = zip::ZipArchive::new(std::io::BufReader::new(f)).ok()?;
    let mut read = |name: &str| -> Option<String> {
        let mut e = zip.by_name(name).ok()?;
        let mut s = String::new();
        e.read_to_string(&mut s).ok()?;
        Some(s)
    };
    let workbook = read("xl/workbook.xml")?;
    let rels = read("xl/_rels/workbook.xml.rels").unwrap_or_default();
    let strings = read("xl/sharedStrings.xml").map_or_else(Vec::new, |s| shared_strings(&s));
    let dates = read("xl/styles.xml").map_or_else(Vec::new, |s| date_styles(&s));
    let sheets = sheet_list(&workbook, &rels);
    let book = path.file_name()?.to_string_lossy().into_owned();
    let mut out = Vec::new();
    for (name, target) in &sheets {
        let Some(xml) = read(target) else { continue };
        let file = if sheets.len() == 1 {
            format!("{book}.csv")
        } else {
            format!("{book} [{}].csv", safe_name(name))
        };
        let dest = out_dir.join(file);
        let csv = sheet_to_csv(&xml, &strings, &dates);
        if std::fs::File::create(&dest)
            .and_then(|mut w| w.write_all(csv.as_bytes()))
            .is_ok()
        {
            out.push(dest);
        }
    }
    Some(out)
}

/// xlsx_to_csv が書き出したシートの CSV なら、画面に出す名前（末尾の .csv を除いた「ブック.xlsx [シート]」）
/// 画面を描くたびに呼ばれるので、小文字にした文字列は作らずに比べる
pub fn sheet_display_name(name: &str) -> Option<&str> {
    let ends = |s: &[u8], suffix: &str| {
        s.len() >= suffix.len()
            && s[s.len() - suffix.len()..].eq_ignore_ascii_case(suffix.as_bytes())
    };
    let bytes = name.as_bytes();
    if !ends(bytes, ".csv") {
        return None;
    }
    let rest = &bytes[..bytes.len() - 4];
    // 「ブック.xlsx」か「ブック.xlsx [シート]」
    let book = |ext: &str| {
        let e = ext.as_bytes();
        ends(rest, ext)
            || (rest.ends_with(b"]")
                && rest
                    .windows(e.len() + 2)
                    .any(|w| w[..e.len()].eq_ignore_ascii_case(e) && w[e.len()..] == *b" ["))
    };
    (book(".xlsx") || book(".xlsm")).then(|| &name[..rest.len()])
}

/// ファイル名に使えない文字を _ にする
fn safe_name(s: &str) -> String {
    s.chars()
        .map(|c| {
            if matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control() {
                '_'
            } else {
                c
            }
        })
        .collect::<String>()
        .trim_end_matches(['.', ' '])
        .to_string()
}

// ------------------------------------------------------------
// XML の読み取り（.xlsx に出てくる範囲だけ）
// ------------------------------------------------------------

/// XML の部品
#[derive(Debug, PartialEq)]
enum Tok<'a> {
    /// 開きタグ（名前は「x:」などの接頭辞を除く）、属性の並び、空要素（<a/>）か
    Open(&'a str, &'a str, bool),
    Close(&'a str),
    Text(&'a str),
}

/// XML を部品に分けて順に返す（宣言・コメント・CDATA の外の <? ?> <! > は読み飛ばす）
fn tokens(xml: &str) -> impl Iterator<Item = Tok<'_>> {
    let mut rest = xml;
    std::iter::from_fn(move || {
        loop {
            if rest.is_empty() {
                return None;
            }
            if !rest.starts_with('<') {
                let end = rest.find('<').unwrap_or(rest.len());
                let text = &rest[..end];
                rest = &rest[end..];
                return Some(Tok::Text(text));
            }
            if let Some(r) = rest.strip_prefix("<!--") {
                rest = r.find("-->").map_or("", |i| &r[i + 3..]);
                continue;
            }
            if let Some(r) = rest.strip_prefix("<![CDATA[") {
                let end = r.find("]]>").unwrap_or(r.len());
                let text = &r[..end];
                rest = r.get(end + 3..).unwrap_or("");
                return Some(Tok::Text(text));
            }
            let end = rest.find('>')?;
            let tag = &rest[1..end];
            rest = &rest[end + 1..];
            if tag.starts_with('?') || tag.starts_with('!') {
                continue;
            }
            if let Some(name) = tag.strip_prefix('/') {
                return Some(Tok::Close(local(name.trim())));
            }
            let (tag, empty) = match tag.strip_suffix('/') {
                Some(t) => (t, true),
                None => (tag, false),
            };
            let split = tag.find(char::is_whitespace).unwrap_or(tag.len());
            return Some(Tok::Open(local(&tag[..split]), &tag[split..], empty));
        }
    })
}

/// 「x:row」の「x:」を除いた名前
fn local(name: &str) -> &str {
    name.rsplit(':').next().unwrap_or(name)
}

/// 属性の値（「&amp;」などは戻す）
fn attr(attrs: &str, key: &str) -> Option<String> {
    let mut rest = attrs;
    while let Some(eq) = rest.find('=') {
        let name = rest[..eq].trim();
        let after = rest[eq + 1..].trim_start();
        let quote = after.chars().next()?;
        if quote != '"' && quote != '\'' {
            return None;
        }
        let body = &after[1..];
        let close = body.find(quote)?;
        if local(name) == key {
            return Some(unescape(&body[..close]));
        }
        rest = &body[close + 1..];
    }
    None
}

/// 文字参照を戻す（&lt; &gt; &amp; &quot; &apos; &#10; &#x41;）
fn unescape(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let Some(semi) = rest.find(';') else { break };
        let ent = &rest[1..semi];
        let c = match ent {
            "lt" => Some('<'),
            "gt" => Some('>'),
            "amp" => Some('&'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ => ent
                .strip_prefix("#x")
                .map(|h| u32::from_str_radix(h, 16))
                .or_else(|| ent.strip_prefix('#').map(str::parse))
                .and_then(Result::ok)
                .and_then(char::from_u32),
        };
        match c {
            Some(c) => {
                out.push(c);
                rest = &rest[semi + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

// ------------------------------------------------------------
// ブックの中身
// ------------------------------------------------------------

/// シートの (名前, ZIP の中のパス) を、ブックに並んだ順に
fn sheet_list(workbook: &str, rels: &str) -> Vec<(String, String)> {
    let mut targets = HashMap::new();
    for t in tokens(rels) {
        if let Tok::Open("Relationship", a, _) = t
            && let (Some(id), Some(target)) = (attr(a, "Id"), attr(a, "Target"))
        {
            // 「worksheets/sheet1.xml」は xl/ からの位置。「/xl/...」は ZIP の根から
            let path = match target.strip_prefix('/') {
                Some(abs) => abs.to_string(),
                None => format!("xl/{target}"),
            };
            targets.insert(id, path);
        }
    }
    let mut out = Vec::new();
    for (i, t) in tokens(workbook).enumerate() {
        if let Tok::Open("sheet", a, _) = t {
            let name = attr(a, "name").unwrap_or_else(|| format!("Sheet{}", i + 1));
            let target = attr(a, "id")
                .and_then(|id| targets.get(&id).cloned())
                .unwrap_or_else(|| format!("xl/worksheets/sheet{}.xml", out.len() + 1));
            out.push((name, target));
        }
    }
    out
}

/// 共有文字列の表（<si> ごとに、中の <t> をつないだもの。ふりがな <rPh> は除く）
fn shared_strings(xml: &str) -> Vec<String> {
    let mut out = Vec::new();
    let (mut cur, mut in_t, mut in_ph) = (String::new(), false, false);
    for t in tokens(xml) {
        match t {
            Tok::Open("si", _, true) => out.push(String::new()),
            Tok::Open("si", _, false) => cur.clear(),
            Tok::Close("si") => out.push(std::mem::take(&mut cur)),
            Tok::Open("rPh", _, false) => in_ph = true,
            Tok::Close("rPh") => in_ph = false,
            Tok::Open("t", _, false) => in_t = true,
            Tok::Close("t") => in_t = false,
            Tok::Text(s) if in_t && !in_ph => cur.push_str(&unescape(s)),
            _ => {}
        }
    }
    out
}

/// 書式の番号（cellXfs の順）ごとに、日付・時刻の書式か
fn date_styles(xml: &str) -> Vec<bool> {
    let mut custom: HashMap<u32, bool> = HashMap::new();
    let mut out = Vec::new();
    let mut in_xfs = false;
    for t in tokens(xml) {
        match t {
            Tok::Open("numFmt", a, _) => {
                if let (Some(id), Some(code)) = (attr(a, "numFmtId"), attr(a, "formatCode"))
                    && let Ok(id) = id.parse()
                {
                    custom.insert(id, is_date_code(&code));
                }
            }
            Tok::Open("cellXfs", _, false) => in_xfs = true,
            Tok::Close("cellXfs") => in_xfs = false,
            Tok::Open("xf", a, _) if in_xfs => {
                let id: u32 = attr(a, "numFmtId")
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(0);
                let date = custom
                    .get(&id)
                    .copied()
                    .unwrap_or(matches!(id, 14..=22 | 45..=47));
                out.push(date);
            }
            _ => {}
        }
    }
    out
}

/// 書式の文字列が日付・時刻か（"..." と [...] の中は見ない）
fn is_date_code(code: &str) -> bool {
    let mut quoted = false;
    let mut bracket = false;
    for c in code.chars() {
        match c {
            '"' => quoted = !quoted,
            '[' if !quoted => bracket = true,
            ']' if !quoted => bracket = false,
            _ if quoted || bracket => {}
            'y' | 'Y' | 'd' | 'D' | 'h' | 'H' | 's' | 'S' => return true,
            _ => {}
        }
    }
    false
}

/// Excel の列の数（A〜XFD）。これより右の列は壊れたファイルとして読まない
const MAX_COLUMNS: usize = 16384;

/// 「AB12」の列の位置（A が 0）。Excel の列の範囲を超えるものは None
fn column_of(cell: &str) -> Option<usize> {
    let letters = cell.bytes().take_while(u8::is_ascii_alphabetic);
    let mut n = 0usize;
    for b in letters {
        n = n * 26 + usize::from(b.to_ascii_uppercase() - b'A') + 1;
        // 先に上限で止めるので、桁があふれない
        if n > MAX_COLUMNS {
            return None;
        }
    }
    n.checked_sub(1)
}

/// Excel の日付（1899/12/30 からの日数）を「年/月/日 時:分:秒.ミリ秒」に
fn excel_date(serial: f64) -> Option<String> {
    let ms = ((serial - 25569.0) * 86_400_000.0).round();
    if !ms.is_finite() || ms < 0.0 {
        return None;
    }
    let mut out = Vec::new();
    format_timestamp_full_into(&mut out, ms);
    String::from_utf8(out).ok()
}

/// CSV の 1 欄。本アプリの CSV の読み取りは引用符の中の "" と改行を扱わないので、
/// " は ' に、改行は空白に置き換え、, を含むときだけ引用符でくくる
fn csv_field(s: &str, out: &mut String) {
    let s = s.replace('"', "'").replace(['\r', '\n'], " ");
    if s.contains(',') {
        out.push('"');
        out.push_str(&s);
        out.push('"');
    } else {
        out.push_str(&s);
    }
}
/// シートの XML を CSV にする。空の行は飛ばす
fn sheet_to_csv(xml: &str, strings: &[String], dates: &[bool]) -> String {
    let mut out = String::new();
    let mut row: Vec<String> = Vec::new();
    // 読んでいるセル：位置・型・書式、<v> か <t> の中か
    let (mut col, mut kind, mut style) = (0usize, String::new(), 0usize);
    let mut value = String::new();
    let mut in_value = false;
    let mut in_cell = false;
    let flush = |row: &mut Vec<String>, out: &mut String| {
        while row.last().is_some_and(String::is_empty) {
            row.pop();
        }
        if row.is_empty() {
            return;
        }
        for (i, v) in row.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            csv_field(v, out);
        }
        out.push_str("\r\n");
        row.clear();
    };
    for t in tokens(xml) {
        match t {
            Tok::Open("row", _, true) => {}
            Tok::Open("row", _, false) => row.clear(),
            Tok::Close("row") => flush(&mut row, &mut out),
            Tok::Open("c", a, empty) => {
                col = attr(a, "r")
                    .and_then(|r| column_of(&r))
                    .unwrap_or(row.len());
                kind = attr(a, "t").unwrap_or_default();
                style = attr(a, "s").and_then(|s| s.parse().ok()).unwrap_or(0);
                value.clear();
                in_cell = !empty;
            }
            Tok::Open("v" | "t", _, false) if in_cell => in_value = true,
            Tok::Close("v" | "t") => in_value = false,
            Tok::Text(s) if in_value => value.push_str(&unescape(s)),
            Tok::Close("c") if in_cell => {
                in_cell = false;
                let v = value.trim();
                let text = match kind.as_str() {
                    "s" => v
                        .parse::<usize>()
                        .ok()
                        .and_then(|i| strings.get(i).cloned())
                        .unwrap_or_default(),
                    "str" | "inlineStr" | "e" => value.clone(),
                    "b" => v.to_string(),
                    _ => match v.parse::<f64>() {
                        Ok(n) if dates.get(style).copied().unwrap_or(false) => {
                            excel_date(n).unwrap_or_else(|| v.to_string())
                        }
                        _ => v.to_string(),
                    },
                };
                if col >= row.len() {
                    row.resize(col + 1, String::new());
                }
                row[col] = text;
            }
            _ => {}
        }
    }
    flush(&mut row, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::data::LogData;
    use crate::core::parser::parse_files;
    use crate::core::time::parse_datetime_to_ms;
    use std::sync::atomic::AtomicBool;

    const WORKBOOK: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<workbook xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
<sheets><sheet name="記録" sheetId="1" r:id="rId1"/><sheet name="メモ/2" sheetId="2" r:id="rId2"/></sheets></workbook>"#;
    const RELS: &str = r#"<Relationships><Relationship Id="rId2" Target="worksheets/sheet2.xml"/>
<Relationship Id="rId1" Target="/xl/worksheets/sheet1.xml"/></Relationships>"#;
    const STRINGS: &str = r#"<sst><si><t>時刻</t></si><si><r><t>温</t></r><r><t xml:space="preserve">度 &amp; A</t></r><rPh><t>オンド</t></rPh></si><si/></sst>"#;
    const STYLES: &str = r#"<styleSheet><numFmts count="1"><numFmt numFmtId="164" formatCode="yyyy/mm/dd\ hh:mm:ss.000"/>
<numFmt numFmtId="165" formatCode="0.00&quot;h&quot;"/></numFmts>
<cellStyleXfs><xf numFmtId="14"/></cellStyleXfs>
<cellXfs count="4"><xf numFmtId="0"/><xf numFmtId="164"/><xf numFmtId="14"/><xf numFmtId="165"/></cellXfs></styleSheet>"#;
    const SHEET1: &str = r#"<worksheet><sheetData>
<row r="1"><c r="A1" t="s"><v>0</v></c><c r="C1" t="s"><v>1</v></c></row>
<row r="2"><c r="A2" s="1"><v>46023.5</v></c><c r="B2" t="inlineStr"><is><t>a,"b"</t></is></c><c r="C2" s="3"><v>21.5</v></c></row>
<row r="3"><c r="A3" s="1"><v>46023.500011574</v></c><c r="C3"><f>C2+1</f><v>22.5</v></c></row>
<row r="4"/>
</sheetData></worksheet>"#;

    #[test]
    fn sheet_becomes_csv() {
        let strings = shared_strings(STRINGS);
        assert_eq!(strings, vec!["時刻", "温度 & A", ""]);
        let dates = date_styles(STYLES);
        assert_eq!(dates, vec![false, true, true, false]);
        let csv = sheet_to_csv(SHEET1, &strings, &dates);
        assert_eq!(
            csv,
            "時刻,,温度 & A\r\n\
             2026/01/01 12:00:00.000,\"a,'b'\",21.5\r\n\
             2026/01/01 12:00:01.000,,22.5\r\n"
        );
        assert_eq!(
            sheet_list(WORKBOOK, RELS),
            vec![
                ("記録".to_string(), "xl/worksheets/sheet1.xml".to_string()),
                ("メモ/2".to_string(), "xl/worksheets/sheet2.xml".to_string()),
            ]
        );
    }

    #[test]
    fn small_pieces() {
        assert_eq!(column_of("A1"), Some(0));
        assert_eq!(column_of("AB12"), Some(27));
        assert_eq!(column_of("12"), None);
        assert_eq!(column_of("XFD1"), Some(16383));
        assert_eq!(column_of("XFE1"), None);
        assert_eq!(column_of("ZZZZZZZZZZZZZZZZZZZZ1"), None);
        assert_eq!(unescape("&lt;&#65;&#x42;&bogus;&"), "<AB&bogus;&");
        assert!(is_date_code("m/d/yy h:mm"));
        assert!(!is_date_code("0.00\"days\""));
        assert!(!is_date_code("[Red]0.0"));
        assert_eq!(safe_name("a/b:c. "), "a_b_c");
    }

    #[test]
    fn workbook_file_is_read_through_the_csv_parser() {
        let dir = std::env::temp_dir().join(format!("波形ビューア_xlsx_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let book = dir.join("ブック.xlsx");
        {
            let mut z = zip::ZipWriter::new(std::fs::File::create(&book).unwrap());
            let opt = zip::write::SimpleFileOptions::default();
            let empty = "<worksheet><sheetData/></worksheet>";
            for (name, body) in [
                ("xl/workbook.xml", WORKBOOK),
                ("xl/_rels/workbook.xml.rels", RELS),
                ("xl/sharedStrings.xml", STRINGS),
                ("xl/styles.xml", STYLES),
                ("xl/worksheets/sheet1.xml", SHEET1),
                ("xl/worksheets/sheet2.xml", empty),
            ] {
                z.start_file(name, opt).unwrap();
                z.write_all(body.as_bytes()).unwrap();
            }
            z.finish().unwrap();
        }
        let files = xlsx_to_csv(&book, &dir).unwrap();
        let names: Vec<String> = files
            .iter()
            .map(|f| f.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            names,
            vec!["ブック.xlsx [記録].csv", "ブック.xlsx [メモ_2].csv"]
        );
        assert_eq!(sheet_display_name(&names[0]), Some("ブック.xlsx [記録]"));
        assert_eq!(sheet_display_name("ブック.XLSM.csv"), Some("ブック.XLSM"));
        assert_eq!(sheet_display_name("data.csv"), None);
        assert_eq!(sheet_display_name("a [b].csv"), None);
        let path = files[0].to_string_lossy().into_owned();
        let d: LogData = parse_files(&[path], &AtomicBool::new(false))
            .unwrap()
            .unwrap();
        assert_eq!(d.names, vec!["温度 & A"]);
        assert_eq!(d.ts[0], parse_datetime_to_ms(b"2026/01/01 12:00:00"));
        assert_eq!(d.cols[0], vec![21.5, 22.5]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
