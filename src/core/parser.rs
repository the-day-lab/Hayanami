//! CSV（カンマ区切り）と TSV（タブ区切り）の読み込み。区切りは拡張子で決める。
//! 表の開始位置（前置きの行は読み飛ばす）と見出し行は自動で判定する。
//! 左の列から見て最初の日付の列を横軸にする。日付の列がなければ、横軸は行番号になる。

use super::data::LogData;
use super::text::{self, decode, eq_ignore_case, lines, split_csv, split_tsv, strip_bom};
use super::time::{parse_datetime_to_ms, row_to_ts};
use std::io::Read;
use std::sync::atomic::{AtomicBool, Ordering};

/// 読み込みの対象にする拡張子
pub const EXTENSIONS: [&str; 2] = ["csv", "tsv"];

/// 表の開始位置を探すときに調べる行数
const SCAN_LINES: usize = 100;

/// 表の形
struct Layout {
    /// 見出し行の位置（空行を除いた何行目か。見出しがなければ None）
    header: Option<usize>,
    /// データの最初の行の位置
    data: usize,
}

fn is_blank(line: &[u8]) -> bool {
    line.iter().all(u8::is_ascii_whitespace)
}

fn split(line: &[u8], tab: bool) -> Vec<&[u8]> {
    if tab {
        split_tsv(line)
    } else {
        split_csv(line)
    }
}

/// 数値として読めるか（空欄は数値ではない）
fn number(field: &[u8]) -> Option<f64> {
    std::str::from_utf8(field).ok()?.trim().parse().ok()
}

/// 日付として読めるか。「年/月/日」「年-月-日」に、時刻（時:分 か 時:分:秒.ミリ秒）が続いてもよい。
/// 日付と時刻の間は空白か T
fn datetime(field: &[u8]) -> Option<f64> {
    let mut f = std::str::from_utf8(field).ok()?.trim().to_string();
    if f.get(10..11) == Some("T") {
        f.replace_range(10..11, " ");
    }
    // 4 桁の年で始まらないものは日付とみなさない（ただの数値や型番を拾わないため）
    let b = f.as_bytes();
    if b.len() < 8 || !b[..4].iter().all(u8::is_ascii_digit) || !matches!(b[4], b'/' | b'-') {
        return None;
    }
    match f.matches(':').count() {
        0 if !f.contains(' ') => f += " 00:00:00",
        1 => f += ":00",
        _ => {}
    }
    let ms = parse_datetime_to_ms(f.as_bytes());
    (ms != 0.0).then_some(ms)
}

/// 値の半分より多くが数値か日付なら、データの行とみなす
fn is_data_row(fields: &[&[u8]]) -> bool {
    let filled = fields.iter().filter(|f| !f.is_empty()).count();
    let values = fields
        .iter()
        .filter(|f| number(f).is_some() || datetime(f).is_some())
        .count();
    values > 0 && values * 2 >= filled
}

/// 先頭の行から表の形を決める。表が見つからなければ None
fn detect_layout(rows: &[&[u8]], tab: bool) -> Option<Layout> {
    let head = &rows[..rows.len().min(SCAN_LINES)];
    let fields: Vec<Vec<&[u8]>> = head.iter().map(|l| split(l, tab)).collect();
    // 同じ列数のデータ行が続く最初の場所（最後の 1 行だけの場合はそれを採る）
    let data = (0..fields.len()).find(|&i| {
        is_data_row(&fields[i])
            && fields
                .get(i + 1)
                .is_none_or(|n| n.len() == fields[i].len() && is_data_row(n))
    })?;
    let header = data
        .checked_sub(1)
        .filter(|&h| fields[h].len() == fields[data].len());
    Some(Layout { header, data })
}

/// 拡張子から区切りを決める（TSV ならタブ＝true）。対象外の拡張子は None
fn delimiter_is_tab(path: &str) -> Option<bool> {
    let ext = std::path::Path::new(path).extension()?.to_str()?;
    let found = EXTENSIONS.iter().find(|x| ext.eq_ignore_ascii_case(x))?;
    Some(*found == "tsv")
}

/// 読み込める表のファイルか（拡張子と先頭 64KB で判定）
pub fn is_loadable(path: &str) -> bool {
    let Some(tab) = delimiter_is_tab(path) else {
        return false;
    };
    let Ok(f) = std::fs::File::open(path) else {
        return false;
    };
    let mut head = Vec::new();
    if f.take(1 << 16).read_to_end(&mut head).is_err() {
        return false;
    }
    // 途中で切れた最後の行は使わない
    if head.len() == 1 << 16
        && let Some(end) = head.iter().rposition(|&c| c == b'\n')
    {
        head.truncate(end);
    }
    let rows: Vec<&[u8]> = lines(strip_bom(&head)).filter(|l| !is_blank(l)).collect();
    detect_layout(&rows, tab).is_some()
}

/// 読み込み中の表
#[derive(Default)]
struct Table {
    names: Vec<String>,
    ts: Vec<f64>,
    cols: Vec<Vec<f64>>,
    row_axis: bool,
}

/// 1 ファイルを読んで表へ追加する
fn read_file(path: &str, t: &mut Table, cancel: &AtomicBool) {
    let Some(tab) = delimiter_is_tab(path) else {
        return;
    };
    let Ok(buf) = std::fs::read(path) else {
        return;
    };
    let rows: Vec<&[u8]> = lines(strip_bom(&buf)).filter(|l| !is_blank(l)).collect();
    let Some(layout) = detect_layout(&rows, tab) else {
        return;
    };
    let header = layout
        .header
        .map(|h| split(rows[h], tab))
        .unwrap_or_default();
    let sample = split(rows[layout.data], tab);
    // 本アプリが行番号軸のデータを出力したファイルは、1 列目が行番号
    let row_column = header
        .first()
        .is_some_and(|h| eq_ignore_case(h, "行番号") || *h == text::encode_cp932("行番号"));
    let time_column = (0..sample.len()).find(|&i| datetime(sample[i]).is_some());
    // 値の列：日付以外で、最初のデータが数値か空欄のもの
    let keep: Vec<usize> = (0..sample.len())
        .filter(|&i| Some(i) != time_column && !(row_column && i == 0))
        .filter(|&i| sample[i].is_empty() || number(sample[i]).is_some())
        .collect();
    let names: Vec<String> = keep
        .iter()
        .map(|&i| match header.get(i) {
            Some(h) if !h.is_empty() => decode(h),
            _ => format!("列{}", i + 1),
        })
        .collect();
    if t.names.is_empty() {
        t.names = names.clone();
        t.cols = vec![Vec::new(); names.len()];
        t.row_axis = time_column.is_none();
    } else if t.row_axis != time_column.is_none() {
        return; // 横軸の種類が違うファイルは続きとして扱えない
    }
    // 2 本目以降は列名で対応づける
    let source: Vec<Option<usize>> = t
        .names
        .iter()
        .map(|n| names.iter().position(|x| x == n).map(|p| keep[p]))
        .collect();
    for (n, line) in rows[layout.data..].iter().enumerate() {
        if n & 0xFFF == 0 && cancel.load(Ordering::Relaxed) {
            return;
        }
        let fields = split(line, tab);
        let ts = match time_column {
            Some(c) => match fields.get(c).and_then(|f| datetime(f)) {
                Some(ms) => ms,
                None => continue,
            },
            None => row_to_ts(t.ts.len() + 1),
        };
        t.ts.push(ts);
        for (col, src) in t.cols.iter_mut().zip(&source) {
            col.push(
                src.and_then(|s| fields.get(s))
                    .and_then(|f| number(f))
                    .unwrap_or(f64::NAN),
            );
        }
    }
}

/// 時刻が昇順でなければ並べ替える（描画・検索は昇順が前提）
fn sort_by_time(t: &mut Table) {
    if t.ts.is_sorted() {
        return;
    }
    let mut order: Vec<usize> = (0..t.ts.len()).collect();
    order.sort_by(|&a, &b| t.ts[a].total_cmp(&t.ts[b]));
    t.ts = order.iter().map(|&i| t.ts[i]).collect();
    for col in &mut t.cols {
        *col = order.iter().map(|&i| col[i]).collect();
    }
}

/// 同じシリーズのファイルをまとめて読む。1 行も読めなければ None
pub fn parse_files(paths: &[String], cancel: &AtomicBool) -> Option<LogData> {
    let first = paths.first()?;
    let mut t = Table::default();
    for p in paths {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        read_file(p, &mut t, cancel);
    }
    if t.ts.is_empty() || t.names.is_empty() {
        return None;
    }
    sort_by_time(&mut t);
    Some(LogData::new(first.clone(), t.ts, t.cols, t.names))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn load(name: &str, content: &str) -> Option<LogData> {
        let d = std::env::temp_dir().join(format!("波形ビューア_テスト_{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join(name);
        std::fs::write(&p, content).unwrap();
        let p = p.to_string_lossy().into_owned();
        let loadable = is_loadable(&p);
        let data = parse_files(&[p], &AtomicBool::new(false));
        assert_eq!(loadable, data.is_some(), "{name}");
        data
    }

    #[test]
    fn datetime_column_anywhere() {
        let d = load(
            "a.csv",
            "v,time,w,memo\n1,2026/01/02 00:00:00.250,3,x\n2,2026-01-02T00:00:00.500,,y\n",
        )
        .unwrap();
        assert_eq!(d.names, vec!["v", "w"]);
        assert!(!d.is_row_axis());
        assert_eq!(d.ts[1] - d.ts[0], 250.0);
        assert!(d.cols[1][1].is_nan());
    }

    #[test]
    fn preamble_and_tab_without_datetime() {
        let d = load("b.tsv", "report\nuser: x\n\na\tb\n1\t2\n3\t4\n").unwrap();
        assert_eq!(d.names, vec!["a", "b"]);
        assert!(d.is_row_axis());
        assert_eq!(d.ts, vec![row_to_ts(1), row_to_ts(2)]);
    }

    #[test]
    fn no_header_and_unsorted_time() {
        let d = load("c.csv", "1,2\n3,4\n").unwrap();
        assert_eq!(d.names, vec!["列1", "列2"]);
        let d = load(
            "d.csv",
            "t,v\n2026/01/01 00:00:01,2\n2026/01/01 00:00:00,1\n",
        )
        .unwrap();
        assert_eq!(d.cols[0], vec![1.0, 2.0]);
    }

    #[test]
    fn exported_row_numbers_and_text_files() {
        let d = load("e.csv", "\"行番号\",\"v\"\n\"1\",\"5\"\n\"2\",\"6\"\n").unwrap();
        assert_eq!(d.names, vec!["v"]);
        // 対象は csv と tsv だけ
        assert!(load("f.txt", "1,2\n3,4\n").is_none());
    }

    #[test]
    fn leftmost_date_column_wins() {
        let d = load(
            "g.csv",
            "n,day,stamp\n1,2026/01/01,2030/05/05 12:00:00\n2,2026/01/02,2030/05/05 12:00:01\n",
        )
        .unwrap();
        assert_eq!(d.names, vec!["n"]);
        assert_eq!(d.ts[1] - d.ts[0], 86_400_000.0);
    }
}
