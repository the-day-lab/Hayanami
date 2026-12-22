//! CSV（カンマ区切り）と TSV（タブ区切り）の読み込み。区切りは拡張子で決める。
//! .csv のうち、どの行にも同じ数の ; があるものはセミコロン区切り（小数点はカンマ）として読む。
//! 表の開始位置（前置きの行は読み飛ばす）と見出し行は自動で判定する。
//! 左の列から見て最初の日付の列を横軸にする。日付の列がなければ、見出しが unix・epoch などの
//! UNIX 時刻の列を横軸にする（現地時刻にする）。どちらもなければ、横軸は行番号になる。
//! 日付は「年/月/日」のほか、年が最後の「月/日/年」「日/月/年」も読む。

use super::data::{LogData, sort_by_time};
use super::memory::{self, MemoryShortage};
use super::text::{
    self, decode, eq_ignore_case, lines, split_csv_by, split_csv_by_into, split_tsv,
    split_tsv_into, strip_bom,
};
use super::time::{day_first_by_default, parse_datetime_to_ms, row_to_ts};
use crate::tr;
use std::borrow::Cow;
use std::fs::File;
use std::io::{self, Read};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

/// 読み込みの対象にする拡張子
pub const EXTENSIONS: [&str; 2] = ["csv", "tsv"];

/// 表の開始位置を探すときに調べる行数
const SCAN_LINES: usize = 100;

/// 並列で読むとき、1 スレッドに受け持たせる行数の下限（小さいファイルはスレッドを増やさない）
const MIN_ROWS_PER_THREAD: usize = 2000;

/// ファイルを一度に読む大きさ。全体を読み込まず、この単位で読んでは数値に変換する
const BLOCK_BYTES: usize = 256 << 20;

/// 読み込みの指定（データ整理の「読み込み設定」）。既定は全部自動（ドロップしたときと同じ）
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ReadOptions {
    /// 見出し行（ファイルの何行目か、1 から。Some(0) は見出しなし。None は自動で判定）
    pub header: Option<usize>,
    /// 何行目からデータとして読むか（ファイルの行番号、1 から。None は自動＝見出しの次の数値の行から）
    pub first_row: Option<usize>,
    /// 何行目まで読むか（ファイルの行番号、1 から。None は最後まで）
    pub last_row: Option<usize>,
    /// 何列目から何列目まで値の列として読むか（1 から。None は端まで）。
    /// 横軸にする日付の列は、範囲の外にあっても横軸に使う
    pub first_col: Option<usize>,
    pub last_col: Option<usize>,
    /// 横軸を行番号にする（偽なら自動＝日付の列か UNIX 時刻の列、なければ行番号）
    pub row_axis: bool,
}

impl ReadOptions {
    /// 行番号で指定した見出し行（自動・見出しなしは None）
    pub fn header_line(&self) -> Option<usize> {
        self.header.filter(|&h| h > 0)
    }

    /// i 列目（0 から）が読む列の範囲に入るか
    pub fn col_in_range(&self, i: usize) -> bool {
        self.first_col.is_none_or(|a| i + 1 >= a) && self.last_col.is_none_or(|b| i < b)
    }
}

/// ファイルの行番号 line（1 から）の行、それが空行ならその次の行が、rows の何番目か。
/// numbers は rows のそれぞれのファイルでの行番号（0 から、小さい順）
fn row_at(numbers: &[usize], line: usize) -> Option<usize> {
    let i = numbers.partition_point(|&n| n + 1 < line);
    (i < numbers.len()).then_some(i)
}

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

/// 区切りと小数点
#[derive(Debug, Clone, Copy, PartialEq)]
struct Format {
    /// 区切りの文字（, ; タブ）
    sep: u8,
}

impl Format {
    /// 区切りがセミコロンなら、値の中のカンマは小数点（1,5 は 1.5。1.234,5 は 1234.5）
    fn decimal_comma(self) -> bool {
        self.sep == b';'
    }

    /// 数値として読めるか（空欄は数値ではない）
    fn number(self, field: &[u8]) -> Option<f64> {
        if self.decimal_comma() && field.contains(&b',') {
            let s: Vec<u8> = field
                .iter()
                .filter(|&&c| c != b'.')
                .map(|&c| if c == b',' { b'.' } else { c })
                .collect();
            return number(&s);
        }
        number(field)
    }
}

/// 引用符の外にある sep の数
fn count_outside_quotes(line: &[u8], sep: u8) -> usize {
    let mut quoted = false;
    let mut n = 0;
    for &c in line {
        if c == b'"' {
            quoted = !quoted;
        } else if c == sep && !quoted {
            n += 1;
        }
    }
    n
}

/// 拡張子と先頭の行から区切りを決める。.csv で、最後の行から同じ数（1 つ以上）の ; を含む行が
/// 2 行以上続けば（1 行だけのファイルならその行が）セミコロン区切り（小数点がカンマの地域の CSV）。
/// 前置きの行は数が違ってよいので、後ろから数える
fn sniff(rows: &[&[u8]], tab: bool) -> Format {
    if tab {
        return Format { sep: b'\t' };
    }
    let head = &rows[..rows.len().min(SCAN_LINES)];
    let count = |l: &&[u8]| count_outside_quotes(l, b';');
    let semicolon = head.last().is_some_and(|last| {
        let n = count(last);
        let run = head.iter().rev().take_while(|l| count(l) == n).count();
        n > 0 && run >= head.len().min(2)
    });
    Format {
        sep: if semicolon { b';' } else { b',' },
    }
}
fn split(line: &[u8], f: Format) -> Vec<&[u8]> {
    match f.sep {
        b'\t' => split_tsv(line),
        sep => split_csv_by(line, sep),
    }
}

/// 数値として読めるか（空欄は数値ではない）
fn number(field: &[u8]) -> Option<f64> {
    std::str::from_utf8(field).ok()?.trim().parse().ok()
}

/// 日付として読めるか。「年/月/日」「年-月-日」に、時刻（時:分 か 時:分:秒.ミリ秒）が続いてもよい。
/// 日付と時刻の間は空白か T
fn datetime(field: &[u8]) -> Option<f64> {
    let text = std::str::from_utf8(field).ok()?.trim();
    // 4 桁の年で始まらないものは日付とみなさない（ただの数値や型番を拾わないため）
    let b = text.as_bytes();
    if b.len() < 8 || !b[..4].iter().all(u8::is_ascii_digit) || !matches!(b[4], b'/' | b'-') {
        return None;
    }
    // 行ごとに呼ぶので、書き換えが要るときだけ複製する
    let mut f = Cow::Borrowed(text);
    if f.get(10..11) == Some("T") {
        f.to_mut().replace_range(10..11, " ");
    }
    // 小数点がカンマの地域の秒（12:00:00,5）
    if let Some(i) = f.find(',') {
        f.to_mut().replace_range(i..=i, ".");
    }
    match f.matches(':').count() {
        0 if !f.contains(' ') => f.to_mut().push_str(" 00:00:00"),
        1 => f.to_mut().push_str(":00"),
        _ => {}
    }
    let ms = parse_datetime_to_ms(f.as_bytes());
    (ms != 0.0).then_some(ms)
}

/// 年が最後の日付（「月/日/年」「日/月/年」。区切りは / - .）の、前の 2 つの数と年より後ろ
fn year_last_parts(text: &str) -> Option<(u32, u32, &str, &str)> {
    let b = text.as_bytes();
    let digits = |from: usize| b[from..].iter().take_while(|c| c.is_ascii_digit()).count();
    let n1 = digits(0);
    let sep = *b.get(n1)?;
    if !(1..=2).contains(&n1) || !matches!(sep, b'/' | b'-' | b'.') {
        return None;
    }
    let n2 = digits(n1 + 1);
    let at = n1 + 1 + n2;
    if !(1..=2).contains(&n2) || b.get(at) != Some(&sep) || digits(at + 1) != 4 {
        return None;
    }
    let a = text[..n1].parse().ok()?;
    let c = text[n1 + 1..at].parse().ok()?;
    Some((a, c, &text[at + 1..at + 5], &text[at + 5..]))
}

/// 年が最後の日付を読む。day_first なら「日/月/年」、偽なら「月/日/年」
fn year_last(field: &[u8], day_first: bool) -> Option<f64> {
    let text = std::str::from_utf8(field).ok()?.trim();
    let (a, b, year, rest) = year_last_parts(text)?;
    let (mon, day) = if day_first { (b, a) } else { (a, b) };
    if !(1..=12).contains(&mon) || !(1..=31).contains(&day) {
        return None;
    }
    let rest = rest.strip_prefix(['T', ' ']).unwrap_or(rest);
    datetime(
        format!("{year}/{mon:02}/{day:02} {rest}")
            .trim_end()
            .as_bytes(),
    )
}

/// どれかの形の日付として読めるか（表の判定用。並びは問わない）
fn any_datetime(field: &[u8]) -> bool {
    datetime(field).is_some()
        || year_last(field, false).is_some()
        || year_last(field, true).is_some()
}

/// 横軸にする列の読み方
#[derive(Debug, Clone, Copy, PartialEq)]
enum TimeKind {
    /// 日付の文字列。年が最後の日付なら、日が先か
    Date { day_first: bool },
    /// UNIX 時刻の数値。値に掛けてミリ秒にする倍率と、現地時刻へのずれ（ミリ秒）
    Unix { scale: f64, offset: f64 },
}

impl TimeKind {
    fn read(self, field: &[u8]) -> Option<f64> {
        match self {
            TimeKind::Date { day_first } => datetime(field).or_else(|| year_last(field, day_first)),
            TimeKind::Unix { scale, offset } => number(field)
                .map(|v| v * scale + offset)
                .filter(|ms| *ms > 0.0),
        }
    }
}

/// 年が最後の日付の並び。12 より大きい数が前にあれば「日/月/年」、後ろにあれば「月/日/年」。
/// どちらとも決められなければ、設定に従う
fn date_order(fields: impl Iterator<Item = Vec<u8>>) -> bool {
    for f in fields {
        let Ok(text) = std::str::from_utf8(&f) else {
            continue;
        };
        if let Some((a, b, _, _)) = year_last_parts(text.trim()) {
            if a > 12 {
                return true;
            }
            if b > 12 {
                return false;
            }
        }
    }
    day_first_by_default()
}

/// UNIX 時刻の列の見出しか（unix・epoch・posix を含むか、timestamp）
fn is_unix_header(h: &[u8]) -> bool {
    let h = String::from_utf8_lossy(h).trim().to_ascii_lowercase();
    ["unix", "epoch", "posix"].iter().any(|k| h.contains(k)) || h == "timestamp"
}

/// UNIX 時刻の値の大きさから単位を決め、ミリ秒にする倍率を返す（秒・ミリ秒・マイクロ秒・ナノ秒）
fn unix_scale(v: f64) -> Option<f64> {
    match v {
        v if v >= 1e17 => Some(1e-6),
        v if v >= 1e14 => Some(1e-3),
        v if v >= 1e11 => Some(1.0),
        v if v >= 1e8 => Some(1000.0),
        _ => None,
    }
}

/// UNIX 時刻（ミリ秒）の時点での、現地時刻と UTC の差（ミリ秒）
fn local_offset_ms(ms: f64) -> f64 {
    use chrono::{Local, Offset, TimeZone};
    Local
        .timestamp_millis_opt(ms as i64)
        .single()
        .map_or(0.0, |t| {
            f64::from(t.offset().fix().local_minus_utc()) * 1000.0
        })
}

/// 値の半分より多くが数値か日付なら、データの行とみなす
fn is_data_row(fields: &[&[u8]], f: Format) -> bool {
    let filled = fields.iter().filter(|f| !f.is_empty()).count();
    let values = fields
        .iter()
        .filter(|x| f.number(x).is_some() || any_datetime(x))
        .count();
    values > 0 && values * 2 >= filled
}

/// 先頭の行から表の形を決める。表が見つからなければ None
fn detect_layout(rows: &[&[u8]], f: Format) -> Option<Layout> {
    let head = &rows[..rows.len().min(SCAN_LINES)];
    let fields: Vec<Vec<&[u8]>> = head.iter().map(|l| split(l, f)).collect();
    // 同じ列数のデータ行が続く最初の場所（最後の 1 行だけの場合はそれを採る）
    let data = (0..fields.len()).find(|&i| {
        is_data_row(&fields[i], f)
            && fields
                .get(i + 1)
                .is_none_or(|n| n.len() == fields[i].len() && is_data_row(n, f))
    })?;
    let header = data
        .checked_sub(1)
        .filter(|&h| fields[h].len() == fields[data].len());
    Some(Layout { header, data })
}

/// 見出し行と読み始めの行の指定に従って表の形を決める。numbers は rows のそれぞれのファイルでの行番号（0 から）。
/// 読み始めを指定しなければ、見出しの次からの最初のデータ行をデータの始まりにする（単位の行などを飛ばす）。
/// 指定した行が空行なら、その次の行を使う
fn layout_with(rows: &[&[u8]], numbers: &[usize], f: Format, opts: &ReadOptions) -> Option<Layout> {
    let first = match opts.first_row {
        Some(line) => Some(row_at(numbers, line)?),
        None => None,
    };
    if let Some(line) = opts.header_line() {
        let h = row_at(numbers, line)?;
        let data = match first {
            Some(d) => d,
            None => (h + 1..rows.len()).find(|&i| is_data_row(&split(rows[i], f), f))?,
        };
        return (data > h).then_some(Layout {
            header: Some(h),
            data,
        });
    }
    let mut layout = match (detect_layout(rows, f), first) {
        (Some(l), None) => l,
        // 自動で見つけた見出しは、読み始めより前にあるときだけ使う
        (Some(l), Some(data)) => Layout {
            header: l.header.filter(|&h| h < data),
            data,
        },
        (None, Some(data)) => Layout { header: None, data },
        (None, None) => return None,
    };
    if opts.header == Some(0) {
        layout.header = None;
    }
    Some(layout)
}

/// 空でない行と、そのファイルでの行番号（0 から。with_numbers のときだけ）。base はチャンクの先頭の行番号。
/// last_row（1 から）より後ろの行は採らない。チャンクの行数と、last_row に届いたかも返す
fn numbered_rows(
    chunk: &[u8],
    base: usize,
    last_row: Option<usize>,
    with_numbers: bool,
) -> (Vec<&[u8]>, Vec<usize>, usize, bool) {
    let (mut rows, mut numbers) = (Vec::new(), Vec::new());
    let mut n = 0;
    for line in lines(chunk) {
        if last_row.is_some_and(|last| base + n >= last) {
            return (rows, numbers, n, true);
        }
        if !is_blank(line) {
            rows.push(line);
            if with_numbers {
                numbers.push(base + n);
            }
        }
        n += 1;
    }
    (rows, numbers, n, false)
}

/// 読み込み設定の窓で見せる、ファイルの先頭の様子
pub struct Preview {
    /// 先頭の行を区切りで分けたもの（空行は空。行番号は位置 + 1）
    pub cells: Vec<Vec<String>>,
    /// 自動で判定した見出し行とデータの始まり（ファイルの行番号、1 から）
    pub auto_header: Option<usize>,
    pub auto_data: Option<usize>,
}

impl Preview {
    /// 自動で判定したデータの最初の行の列数
    pub fn columns(&self) -> usize {
        self.auto_data
            .and_then(|r| self.cells.get(r - 1))
            .map_or(0, Vec::len)
    }
}

/// ファイルの先頭を、max_lines 行か max_bytes に届くまで読む。
/// ファイルの終わりまで読めたとき以外は、途中で切れた最後の行を捨てる。BOM は付いたまま
fn read_head(path: &str, max_lines: usize, max_bytes: usize) -> Option<Vec<u8>> {
    let mut file = File::open(path).ok()?;
    let mut head = Vec::new();
    let mut part = vec![0; (1 << 16).min(max_bytes)];
    let mut newlines = 0;
    let mut eof = false;
    while head.len() < max_bytes && newlines < max_lines {
        let n = file
            .read(&mut part[..(max_bytes - head.len()).min(1 << 16)])
            .ok()?;
        if n == 0 {
            eof = true;
            break;
        }
        newlines += part[..n].iter().filter(|&&c| c == b'\n').count();
        head.extend_from_slice(&part[..n]);
    }
    if !eof && let Some(end) = head.iter().rposition(|&c| c == b'\n') {
        head.truncate(end);
    }
    Some(head)
}

/// 先頭の表示で読む大きさの上限
const PREVIEW_BYTES: usize = 8 << 20;

/// ファイルの先頭 max 行を読み、自動判定の結果と合わせて返す。読めなければ None
pub fn preview(path: &str, max: usize) -> Option<Preview> {
    let tab = delimiter_is_tab(path)?;
    // max 行に届くまで読む（列が多いと 1 行が数 KB になるため、決まった大きさでは行が足りない）。
    // 1 行がとても長いファイルで読みすぎないよう、PREVIEW_BYTES で打ち切る
    let head = read_head(path, max, PREVIEW_BYTES)?;
    let head = strip_bom(&head);
    let (rows, numbers, _, _) = numbered_rows(head, 0, None, true);
    let f = sniff(&rows, tab);
    let layout = detect_layout(&rows, f);
    Some(Preview {
        cells: lines(head)
            .take(max)
            .map(|l| {
                if is_blank(l) {
                    Vec::new()
                } else {
                    split(l, f).into_iter().map(decode).collect()
                }
            })
            .collect(),
        auto_header: layout
            .as_ref()
            .and_then(|l| l.header)
            .map(|h| numbers[h] + 1),
        auto_data: layout.map(|l| numbers[l.data] + 1),
    })
}

/// 対象の拡張子なら、その拡張子（小文字）
pub fn table_extension(path: &Path) -> Option<&'static str> {
    let ext = path.extension()?;
    EXTENSIONS
        .iter()
        .copied()
        .find(|x| ext.eq_ignore_ascii_case(x))
}

/// 拡張子から区切りを決める（TSV ならタブ＝true）。対象外の拡張子は None
fn delimiter_is_tab(path: &str) -> Option<bool> {
    table_extension(Path::new(path)).map(|ext| ext == "tsv")
}

/// 読み込める表のファイルか（拡張子と先頭 64KB で判定）
pub fn is_loadable(path: &str) -> bool {
    let Some(tab) = delimiter_is_tab(path) else {
        return false;
    };
    let Some(head) = read_head(path, usize::MAX, 1 << 16) else {
        return false;
    };
    let rows: Vec<&[u8]> = lines(strip_bom(&head)).filter(|l| !is_blank(l)).collect();
    detect_layout(&rows, sniff(&rows, tab)).is_some()
}

/// 読み込み中の表
#[derive(Default)]
struct Table {
    names: Vec<String>,
    ts: Vec<f64>,
    cols: Vec<Vec<f64>>,
    row_axis: bool,
    /// 読めた行数。ts と cols は先に多めに確保するので、長さはこれより大きいことがある
    rows: usize,
    /// 全ファイルの合計の大きさと、読み終えた大きさ（行数の見積もりに使う）
    total_bytes: u64,
    done_bytes: u64,
    /// 空きメモリの指定（試験用。None なら実際の空きを調べる）
    available: Option<u64>,
}

/// buf が target の大きさになるまで続きを読む。ファイルの終わりに達したら true
fn fill(file: &mut File, buf: &mut Vec<u8>, target: usize) -> io::Result<bool> {
    let want = target.saturating_sub(buf.len());
    buf.reserve(want);
    let got = file.take(want as u64).read_to_end(buf)?;
    Ok(got < want)
}

/// 空でない行が、表の開始位置を決められる数だけ揃っているか
fn has_head(chunk: &[u8]) -> bool {
    lines(chunk)
        .filter(|l| !is_blank(l))
        .nth(SCAN_LINES)
        .is_some()
}

/// 1 ファイルを block バイトずつ読んで表へ追加する
fn read_file(
    path: &str,
    t: &mut Table,
    block: usize,
    opts: &ReadOptions,
    cancel: &AtomicBool,
) -> Result<(), MemoryShortage> {
    let Some(tab) = delimiter_is_tab(path) else {
        return Ok(());
    };
    let Ok(mut file) = File::open(path) else {
        return Ok(());
    };
    let rows_before = t.rows;
    let mut columns: Option<Columns> = None;
    // 小さいファイルには、その大きさぶんだけ確保する
    let block = file.metadata().map_or(block, |m| {
        block.min(usize::try_from(m.len()).map_or(block, |n| n.saturating_add(1)))
    });
    let mut buf = Vec::new();
    let mut target = block;
    // 次のチャンクの先頭の行番号
    let mut line_base = 0;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Ok(());
        }
        let Ok(eof) = fill(&mut file, &mut buf, target) else {
            t.rows = rows_before; // 途中で読めなくなったファイルは使わない
            return Ok(());
        };
        // 行の途中で切れないよう、最後の改行までを処理して残りは次へ回す
        let end = if eof {
            Some(buf.len())
        } else {
            buf.iter().rposition(|&c| c == b'\n').map(|i| i + 1)
        };
        let Some(end) = end.filter(|&end| eof || columns.is_some() || has_head(&buf[..end])) else {
            target = buf.len() + block;
            continue;
        };
        let mut chunk = &buf[..end];
        if columns.is_none() {
            chunk = strip_bom(chunk);
        }
        // 行番号は表の形を決める最初のチャンクでだけ使う
        let (rows, numbers, n, limit) =
            numbered_rows(chunk, line_base, opts.last_row, columns.is_none());
        line_base += n;
        let mut data = &rows[..];
        if columns.is_none() {
            // 見出しを指定したら、それより前の行は区切りの判定に使わない
            let from = opts
                .header_line()
                .and_then(|h| row_at(&numbers, h))
                .unwrap_or(0);
            let f = sniff(&rows[from..], tab);
            let Some(layout) = layout_with(&rows, &numbers, f, opts) else {
                return Ok(());
            };
            let Some(c) = start_table(&rows, &layout, f, opts, t) else {
                return Ok(());
            };
            columns = Some(c);
            data = &rows[layout.data..];
        }
        if let Some(columns) = &mut columns {
            append_rows(data, columns, end, t, cancel)?;
        }
        t.done_bytes += end as u64;
        if eof || limit {
            return Ok(());
        }
        buf.drain(..end);
        target = block;
    }
}

/// 見出しとデータの最初の行から、列の読み方を決める。続きとして扱えないファイルは None
/// 列の範囲（opts の first_col〜last_col）を指定したら、その外の列は値の列にしない
fn start_table(
    rows: &[&[u8]],
    layout: &Layout,
    f: Format,
    opts: &ReadOptions,
    t: &mut Table,
) -> Option<Columns> {
    let header = layout.header.map(|h| split(rows[h], f)).unwrap_or_default();
    let sample = split(rows[layout.data], f);
    // 本アプリが行番号軸のデータを出力したファイルは、1 列目が行番号
    // 表示言語が違っても読めるよう、日本語版と英語版の両方の見出しを認める
    let row_column = header.first().is_some_and(|h| {
        eq_ignore_case(h, "行番号")
            || **h == *text::encode_cp932("行番号")
            || eq_ignore_case(h, "Row No.")
    });
    let time_column = if opts.row_axis {
        None
    } else {
        time_column(rows, layout, &header, &sample, f)
    };
    // 値の列：日付以外で、最初のデータが数値か空欄のもの
    let keep: Vec<usize> = (0..sample.len())
        .filter(|&i| Some(i) != time_column.map(|(c, _)| c) && !(row_column && i == 0))
        .filter(|&i| sample[i].is_empty() || f.number(sample[i]).is_some())
        .filter(|&i| opts.col_in_range(i))
        .collect();
    let names: Vec<String> = keep
        .iter()
        .map(|&i| match header.get(i) {
            Some(h) if !h.is_empty() => decode(h),
            _ => tr!(format!("列{}", i + 1), format!("Col{}", i + 1)),
        })
        .collect();
    if t.names.is_empty() {
        t.names = names.clone();
        // 先に読んだファイルに値の列がなかったときは、その行を欠損にする
        t.cols = vec![vec![f64::NAN; t.rows]; names.len()];
        t.row_axis = time_column.is_none();
    } else if t.row_axis != time_column.is_none() {
        return None; // 横軸の種類が違うファイルは続きとして扱えない
    }
    // 2 本目以降は列名で対応づける（同じ名前の列は、左から何番目かで対応づける）
    let source: Vec<Option<usize>> = t
        .names
        .iter()
        .enumerate()
        .map(|(k, n)| {
            let nth = t.names[..k].iter().filter(|x| *x == n).count();
            let mut same = names.iter().zip(&keep).filter(|(x, _)| *x == n);
            same.nth(nth).map(|(_, &i)| i)
        })
        .collect();
    Some(Columns {
        format: f,
        time: time_column,
        source,
        first_row: t.rows + 1,
    })
}

/// 横軸にする列と読み方。左から見て最初の日付の列、なければ UNIX 時刻の列
fn time_column(
    rows: &[&[u8]],
    layout: &Layout,
    header: &[&[u8]],
    sample: &[&[u8]],
    f: Format,
) -> Option<(usize, TimeKind)> {
    if let Some(c) = (0..sample.len()).find(|&i| any_datetime(sample[i])) {
        let head = rows[layout.data..].iter().take(SCAN_LINES);
        let fields = head.filter_map(|l| split(l, f).get(c).map(|x| x.to_vec()));
        return Some((
            c,
            TimeKind::Date {
                day_first: date_order(fields),
            },
        ));
    }
    let c = (0..sample.len()).find(|&i| header.get(i).is_some_and(|h| is_unix_header(h)))?;
    let v = number(sample[c])?;
    let scale = unix_scale(v)?;
    Some((
        c,
        TimeKind::Unix {
            scale,
            offset: local_offset_ms(v * scale),
        },
    ))
}

/// データ行の読み方
struct Columns {
    format: Format,
    /// 横軸の列（なければ横軸は行番号）
    time: Option<(usize, TimeKind)>,
    /// 表の列ごとの、ファイル側の列の位置
    source: Vec<Option<usize>>,
    /// 次に読む行の行番号（行番号軸のときに使う）
    first_row: usize,
}

/// 受け持ちの行を読み、出力先の先頭から詰めて書く。書いた行数を返す
fn parse_chunk(
    rows: &[&[u8]],
    first_row: usize,
    columns: &Columns,
    ts: &mut [f64],
    cols: &mut [&mut [f64]],
    cancel: &AtomicBool,
) -> usize {
    let mut fields = Vec::new();
    let mut count = 0;
    for (n, line) in rows.iter().enumerate() {
        if n & 0xFFF == 0 && cancel.load(Ordering::Relaxed) {
            break;
        }
        match columns.format.sep {
            b'\t' => split_tsv_into(line, &mut fields),
            sep => split_csv_by_into(line, sep, &mut fields),
        }
        ts[count] = match columns.time {
            Some((c, kind)) => match fields.get(c).and_then(|f| kind.read(f)) {
                Some(ms) => ms,
                None => continue,
            },
            None => row_to_ts(first_row + n),
        };
        for (col, src) in cols.iter_mut().zip(&columns.source) {
            col[count] = src
                .and_then(|s| fields.get(s))
                .and_then(|f| columns.format.number(f))
                .unwrap_or(f64::NAN);
        }
        count += 1;
    }
    count
}

/// 長さを len まで伸ばす。最初の確保は 0 埋めにする（実際の割り当てが書き込み時になり速い）
fn grow(v: &mut Vec<f64>, len: usize) {
    if v.capacity() == 0 {
        *v = vec![0.0; len];
    } else if v.len() < len {
        v.resize(len, 0.0);
    }
}

/// rows を分担して並列に読み、表の末尾へ追加する。bytes は rows の元の大きさ
fn append_rows(
    rows: &[&[u8]],
    columns: &mut Columns,
    bytes: usize,
    t: &mut Table,
    cancel: &AtomicBool,
) -> Result<(), MemoryShortage> {
    if rows.is_empty() {
        return Ok(());
    }
    let base = t.rows;
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    let size = rows.len().div_ceil(threads).max(MIN_ROWS_PER_THREAD);

    // 場所が足りなければ、残りのファイルの大きさから全体の行数を見積もってまとめて確保する
    // （少しずつ伸ばすと、確保し直しのたびにメモリを余分に使う）
    let mut len = t.ts.len();
    if len < base + rows.len() {
        let left = t.total_bytes.saturating_sub(t.done_bytes) as f64;
        let estimate = (left / bytes.max(1) as f64 * rows.len() as f64 * 1.02) as usize;
        len = base + estimate.max(rows.len());
        let values = (len - t.ts.len()) as u64 * (t.cols.len() as u64 + 1);
        let available = t.available.unwrap_or_else(memory::available);
        memory::check(values * size_of::<f64>() as u64, available)?;
    }
    grow(&mut t.ts, len);
    let mut parts: Vec<Vec<&mut [f64]>> = rows.chunks(size).map(|_| Vec::new()).collect();
    for col in &mut t.cols {
        grow(col, len);
        for (part, slice) in parts.iter_mut().zip(col[base..].chunks_mut(size)) {
            part.push(slice);
        }
    }
    let first = columns.first_row;
    let shared: &Columns = columns;
    let counts: Vec<usize> = std::thread::scope(|scope| {
        let handles: Vec<_> = rows
            .chunks(size)
            .zip(t.ts[base..].chunks_mut(size))
            .zip(parts)
            .enumerate()
            .map(|(i, ((chunk, ts), mut cols))| {
                let first_row = first + i * size;
                scope.spawn(move || parse_chunk(chunk, first_row, shared, ts, &mut cols, cancel))
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap_or(0)).collect()
    });
    columns.first_row += rows.len();

    // 読み飛ばした行があると区切りの間が空くので、前へ詰める
    let mut end = base;
    for (i, &count) in counts.iter().enumerate() {
        let from = base + i * size;
        if from != end {
            t.ts.copy_within(from..from + count, end);
            for col in &mut t.cols {
                col.copy_within(from..from + count, end);
            }
        }
        end += count;
    }
    t.rows = end;
    Ok(())
}

/// 多めに確保した分を切り詰める
fn trim(t: &mut Table) {
    for v in t.cols.iter_mut().chain(std::iter::once(&mut t.ts)) {
        v.truncate(t.rows);
        // 見積もりが大きく外れたときだけ、余った領域を返す
        if v.capacity() > t.rows + t.rows / 4 {
            v.shrink_to_fit();
        }
    }
}

/// 同じシリーズのファイルをまとめて読む。1 行も読めなければ Ok(None)。
/// 空きメモリに収まらない見込みなら、確保する前に中止して Err を返す
pub fn parse_files(
    paths: &[String],
    cancel: &AtomicBool,
) -> Result<Option<LogData>, MemoryShortage> {
    parse_files_with(paths, &ReadOptions::default(), cancel)
}

/// parse_files に読み込みの指定を付けたもの（指定は各ファイルに同じように当てる）
pub fn parse_files_with(
    paths: &[String],
    opts: &ReadOptions,
    cancel: &AtomicBool,
) -> Result<Option<LogData>, MemoryShortage> {
    parse_blocks(paths, BLOCK_BYTES, None, opts, cancel)
}

fn parse_blocks(
    paths: &[String],
    block: usize,
    available: Option<u64>,
    opts: &ReadOptions,
    cancel: &AtomicBool,
) -> Result<Option<LogData>, MemoryShortage> {
    let Some(first) = paths.first() else {
        return Ok(None);
    };
    let mut t = Table {
        available,
        total_bytes: paths
            .iter()
            .filter_map(|p| std::fs::metadata(p).ok())
            .map(|m| m.len())
            .sum(),
        ..Table::default()
    };
    // 行の指定（見出し行・読む行）は 1 本目のファイルにだけ使う。連番の 2 本目からは前置きの
    // ないことが多く、同じ行番号を当てるとデータの行を見出しにしてしまうため。
    // 見出しなし・列の範囲は表の形の指定なので、どのファイルにも使う
    let rest = ReadOptions {
        header: opts.header.filter(|&h| h == 0),
        first_row: None,
        last_row: None,
        ..*opts
    };
    for (i, p) in paths.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        read_file(p, &mut t, block, if i == 0 { opts } else { &rest }, cancel)?;
    }
    trim(&mut t);
    if t.ts.is_empty() || t.names.is_empty() {
        return Ok(None);
    }
    sort_by_time(&mut t.ts, &mut t.cols);
    Ok(Some(LogData::new(first.clone(), t.ts, t.cols, t.names)))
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
        let data = parse_files(&[p], &AtomicBool::new(false)).unwrap();
        assert_eq!(loadable, data.is_some(), "{name}");
        data
    }

    #[test]
    fn first_file_without_values_leaves_blanks() {
        let d = std::env::temp_dir().join(format!("波形ビューア_欠損_{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let (p1, p2) = (d.join("s_1.csv"), d.join("s_2.csv"));
        std::fs::write(&p1, "time,state\n2026/01/01 00:00:00,abc\n").unwrap();
        std::fs::write(&p2, "time,v\n2026/01/01 00:00:01,5\n").unwrap();
        let paths = [p1, p2].map(|p| p.to_string_lossy().into_owned());
        let got = parse_files(&paths, &AtomicBool::new(false))
            .unwrap()
            .unwrap();
        assert_eq!(got.count(), 2);
        assert!(got.cols[0][0].is_nan(), "{}", got.cols[0][0]);
        assert_eq!(got.cols[0][1], 5.0);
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
    fn dates_with_the_year_last() {
        let at = |s: &str| parse_datetime_to_ms(s.as_bytes());
        // 13 以上の日が前にあるので「日/月/年」と決まる（04.05 は 5 月 4 日）
        let d = load(
            "dmy.csv",
            "date,v\n04.05.2026 10:00,1\n25.05.2026 10:00:30.5,2\n",
        )
        .unwrap();
        assert_eq!(
            d.ts,
            vec![at("2026/05/04 10:00:00"), at("2026/05/25 10:00:30.500")]
        );
        // 13 以上の日が後ろにあるので「月/日/年」
        let d = load("mdy.csv", "date,v\n04/05/2026,1\n12/31/2026T23:59:59,2\n").unwrap();
        assert_eq!(
            d.ts,
            vec![at("2026/04/05 00:00:00"), at("2026/12/31 23:59:59")]
        );
        // 決められないときは設定に従う（既定は「月/日/年」）
        let d = load("ambiguous.csv", "date,v\n04-05-2026 01:02:03,1\n").unwrap();
        assert_eq!(d.ts, vec![at("2026/04/05 01:02:03")]);
        // 年が 4 桁でないもの・月や日がありえないものは日付ではない
        assert!(!any_datetime(b"04/05/26"));
        assert!(!any_datetime(b"40/40/2026"));
        assert!(!any_datetime(b"1.5"));
    }

    #[test]
    fn semicolon_separated_with_decimal_comma() {
        let at = |s: &str| parse_datetime_to_ms(s.as_bytes());
        let d = load(
            "eu.csv",
            "Messung;Gerät A\nZeit;Temp;Druck\n31.01.2026 10:00:00,5;21,5;1.013,25\n\
             31.01.2026 10:00:01;-0,25;1013\n",
        )
        .unwrap();
        assert_eq!(d.names, vec!["Temp", "Druck"]);
        assert_eq!(d.ts[0], at("2026/01/31 10:00:00.500"));
        assert_eq!(d.cols[0], vec![21.5, -0.25]);
        assert_eq!(d.cols[1], vec![1013.25, 1013.0]);
        // カンマ区切りの CSV は今までどおり（; を含む文字の列があっても）
        let d = load(
            "us.csv",
            "time,v,memo\n2026/01/31 10:00:00,1.5,a;b\n2026/01/31 10:00:01,2,c\n",
        )
        .unwrap();
        assert_eq!(d.cols[0], vec![1.5, 2.0]);
    }

    #[test]
    fn unix_time_column_by_header() {
        // 2026/01/01 00:00:00 UTC
        let s = 1_767_225_600.0;
        let offset = local_offset_ms(s * 1000.0);
        for (text, next) in [
            ("1767225600", "1767225601.5"),
            ("1767225600000", "1767225601500"),
            ("1767225600000000", "1767225601500000"),
        ] {
            let d = load("unix.csv", &format!("Unix Time,v\n{text},1\n{next},2\n")).unwrap();
            assert_eq!(d.names, vec!["v"], "{text}");
            assert!(!d.is_row_axis());
            assert_eq!(d.ts[0], s * 1000.0 + offset, "{text}");
            assert!((d.ts[1] - d.ts[0] - 1500.0).abs() < 1.0, "{text}");
        }
        // 見出しが違う数値の列は横軸にしない
        let d = load("plain.csv", "count,v\n1767225600,1\n").unwrap();
        assert!(d.is_row_axis());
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
    fn many_rows_keep_order_across_threads() {
        // 日時が読めない行を混ぜる（区切りの間を詰める処理の確認）
        let mut text = String::from("time,v\n");
        let n = 100_000;
        for i in 0..n {
            if i % 7 == 3 {
                text += "-,0\n";
            } else {
                let (m, s) = (i / 60_000, (i / 1000) % 60);
                text += &format!("2026/01/01 00:{m:02}:{s:02}.{:03},{i}\n", i % 1000);
            }
        }
        let d = load("h.csv", &text).unwrap();
        let want: Vec<f64> = (0..n).filter(|i| i % 7 != 3).map(f64::from).collect();
        assert_eq!(d.cols[0], want);
        assert_eq!(d.count(), want.len());
        assert!(d.ts.is_sorted());

        let text: String = (0..n).map(|i| format!("{i}\n")).collect();
        let d = load("i.csv", &text).unwrap();
        assert_eq!(d.count(), n as usize);
        assert!((0..d.count()).all(|i| d.ts[i] == row_to_ts(i + 1) && d.cols[0][i] == i as f64));
    }

    #[test]
    fn small_blocks_give_the_same_result() {
        let d = std::env::temp_dir().join(format!("波形ビューア_分割_{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        // BOM・前置き・空行・CRLF・読み飛ばす行・最後の改行なし・複数ファイル
        let mut a = String::from("\u{feff}report\r\n\r\ntime,v,w\r\n");
        for i in 0..300 {
            a += &format!(
                "2026/01/01 00:{:02}:{:02},{i},{}\r\n",
                i / 60,
                i % 60,
                i * 1000
            );
            if i % 50 == 0 {
                a += "-,0,0\r\n\r\n";
            }
        }
        let b = "time,w,v\n2026/01/02 00:00:00,2,1\n2026/01/02 00:00:01,4,3";
        let rows: String = (0..500).map(|i| format!("{i}\n")).collect();
        for (files, count) in [
            (vec![("a.csv", a.as_str()), ("b.csv", b)], 302),
            (vec![("c.csv", rows.as_str()), ("d.csv", "7\n8")], 502),
        ] {
            let paths: Vec<String> = files
                .iter()
                .map(|(name, text)| {
                    let p = d.join(name);
                    std::fs::write(&p, text).unwrap();
                    p.to_string_lossy().into_owned()
                })
                .collect();
            let cancel = AtomicBool::new(false);
            let want = parse_files(&paths, &cancel).unwrap().unwrap();
            assert_eq!(want.count(), count);
            for block in [1, 7, 64, 1000, 4096] {
                let got = parse_blocks(&paths, block, None, &ReadOptions::default(), &cancel)
                    .unwrap()
                    .unwrap();
                assert_eq!(got.names, want.names, "{block}");
                assert_eq!(got.ts, want.ts, "{block}");
                assert_eq!(got.cols, want.cols, "{block}");
            }
        }
    }

    #[test]
    fn stops_before_running_out_of_memory() {
        let d = std::env::temp_dir().join(format!("波形ビューア_不足_{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join("big.csv");
        // 1000 列 × 1 万行（値の保持に約 80MB）
        std::fs::write(&p, format!("{}\n", "1,".repeat(1000)).repeat(10_000)).unwrap();
        let paths = [p.to_string_lossy().into_owned()];
        let cancel = AtomicBool::new(false);
        let short = parse_blocks(
            &paths,
            BLOCK_BYTES,
            Some(0),
            &ReadOptions::default(),
            &cancel,
        );
        assert!(short.is_err());
        let ok = parse_blocks(
            &paths,
            BLOCK_BYTES,
            Some(u64::MAX),
            &ReadOptions::default(),
            &cancel,
        );
        assert_eq!(ok.unwrap().unwrap().count(), 10_000);
        let _ = std::fs::remove_dir_all(&d);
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

    #[test]
    fn same_column_names_keep_their_own_values() {
        let d = load("j.csv", "v,v\n1,2\n3,4\n").unwrap();
        assert_eq!(d.cols, vec![vec![1.0, 3.0], vec![2.0, 4.0]]);
    }

    fn load_with(name: &str, content: &str, opts: ReadOptions) -> Option<LogData> {
        let d = std::env::temp_dir().join(format!("波形ビューア_設定_{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join(name);
        std::fs::write(&p, content).unwrap();
        let p = p.to_string_lossy().into_owned();
        parse_files_with(&[p], &opts, &AtomicBool::new(false)).unwrap()
    }

    #[test]
    fn read_options_header_rows_and_columns() {
        let text = "memo\n\nname,a,b,c\nunit,V,A,W\n1,10,20,30\n2,11,21,31\n3,12,22,32\n";
        // 自動では単位の行が見出しになる
        let d = load_with("o.csv", text, ReadOptions::default()).unwrap();
        assert_eq!(d.names, vec!["unit", "V", "A", "W"]);
        // 見出しを 3 行目（空行も数える）に。単位の行は飛ばしてデータから読む
        let opts = ReadOptions {
            header: Some(3),
            ..ReadOptions::default()
        };
        let d = load_with("o.csv", text, opts).unwrap();
        assert_eq!(d.names, vec!["name", "a", "b", "c"]);
        assert_eq!(d.cols[1], vec![10.0, 11.0, 12.0]);
        // 6 行目まで・2 列目まで
        let opts = ReadOptions {
            header: Some(3),
            last_row: Some(6),
            last_col: Some(2),
            ..ReadOptions::default()
        };
        let d = load_with("o.csv", text, opts).unwrap();
        assert_eq!(d.names, vec!["name", "a"]);
        assert_eq!(d.cols[1], vec![10.0, 11.0]);
        // 見出しなし：列名は番号になる
        let opts = ReadOptions {
            header: Some(0),
            ..ReadOptions::default()
        };
        let d = load_with("o.csv", text, opts).unwrap();
        assert_eq!(d.names[0], tr!("列1", "Col1"));
        // 6〜6 行目だけ（見出しは 3 行目）
        let opts = ReadOptions {
            header: Some(3),
            first_row: Some(6),
            last_row: Some(6),
            ..ReadOptions::default()
        };
        let d = load_with("o.csv", text, opts).unwrap();
        assert_eq!(d.cols[1], vec![11.0]);
        // 見出しは自動のまま 7 行目から（自動の見出し＝5 行目の単位の行はそのまま使う）
        let opts = ReadOptions {
            first_row: Some(7),
            ..ReadOptions::default()
        };
        let d = load_with("o.csv", text, opts).unwrap();
        assert_eq!(d.names, vec!["unit", "V", "A", "W"]);
        assert_eq!(d.cols[1], vec![12.0]);
        // 3〜4 列目だけ（横軸の日付の列はないので行番号）
        let opts = ReadOptions {
            header: Some(3),
            first_col: Some(3),
            last_col: Some(4),
            ..ReadOptions::default()
        };
        let d = load_with("o.csv", text, opts).unwrap();
        assert_eq!(d.names, vec!["b", "c"]);
        // 日付の列は範囲の外でも横軸に使う
        let dated = "time,a,b\n2026/01/01 00:00:00,1,2\n2026/01/01 00:00:01,3,4\n";
        let opts = ReadOptions {
            first_col: Some(3),
            ..ReadOptions::default()
        };
        let d = load_with("t.csv", dated, opts).unwrap();
        assert_eq!(d.names, vec!["b"]);
        assert!(!d.is_row_axis());
        assert_eq!(d.cols[0], vec![2.0, 4.0]);
        // 横軸を行番号に（日付の列は文字なので値の列にもならない）
        let opts = ReadOptions {
            row_axis: true,
            ..ReadOptions::default()
        };
        let d = load_with("t.csv", dated, opts).unwrap();
        assert!(d.is_row_axis());
        assert_eq!(d.names, vec!["a", "b"]);
        assert_eq!(d.cols[1], vec![2.0, 4.0]);
        // 見出しの行がファイルより後ろなら読めない
        let opts = ReadOptions {
            header: Some(99),
            ..ReadOptions::default()
        };
        assert!(load_with("o.csv", text, opts).is_none());
    }

    #[test]
    fn line_settings_apply_to_the_first_file_only() {
        let d = std::env::temp_dir().join(format!("波形ビューア_連番_{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let (p1, p2) = (d.join("log_001.csv"), d.join("log_002.csv"));
        std::fs::write(&p1, "memo\nmemo\nn,v\n1,10\n2,20\n").unwrap();
        std::fs::write(&p2, "n,v\n3,30\n4,40\n").unwrap();
        let paths = [p1, p2].map(|p| p.to_string_lossy().into_owned());
        let opts = ReadOptions {
            header: Some(3),
            ..ReadOptions::default()
        };
        let got = parse_files_with(&paths, &opts, &AtomicBool::new(false))
            .unwrap()
            .unwrap();
        assert_eq!(got.names, vec!["n", "v"]);
        assert_eq!(got.cols[1], vec![10.0, 20.0, 30.0, 40.0]);
    }

    #[test]
    fn preview_shows_auto_layout() {
        let d = std::env::temp_dir().join(format!("波形ビューア_先頭_{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join("p.csv");
        std::fs::write(&p, "memo\r\n\r\ntime,v\r\n2026/01/01 00:00:00,\"1\"\r\n").unwrap();
        let pv = preview(&p.to_string_lossy(), 10).unwrap();
        let want: Vec<Vec<&str>> = vec![
            vec!["memo"],
            vec![],
            vec!["time", "v"],
            vec!["2026/01/01 00:00:00", "1"],
        ];
        assert_eq!(pv.cells, want);
        assert_eq!(
            (pv.auto_header, pv.auto_data, pv.columns()),
            (Some(3), Some(4), 2)
        );
    }
}
