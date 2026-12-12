//! CSV/TSV 出力
//!
//! ソース（またはグラフ）ごとの値の列を横に並べ、時刻列は 1 本にまとめる。
//! 全ブロックを時刻の昇順にマージし、同じ時刻の行があれば 1 行にまとめ、なければ空欄にする。
//! 文字コードは CP932、改行は CRLF。

use super::data::LogData;
use super::numfmt::{fmt_g, fmt_g_into};
use super::text::encode_cp932;
use super::time::format_timestamp_full_into;
use std::io::Write;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

/// 出力対象の範囲
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportScope {
    /// 読込済み全ソース・全列（期間の絞り込みなし）
    All,
    /// 全ソース・全列を、先頭の表示中グラフの表示範囲で絞り込む
    ViewRange,
    /// 表示中の各グラフの列だけを、それぞれの表示範囲で絞り込む
    VisibleGraphs,
}

impl ExportScope {
    /// ファイル名に付ける接尾辞
    pub fn suffix(self) -> &'static str {
        match self {
            ExportScope::All => "all",
            ExportScope::ViewRange => "range",
            ExportScope::VisibleGraphs => "graphs",
        }
    }
}

/// 出力するブロック（ソース 1 つ、または表示中グラフ 1 つ）
#[derive(Debug, Clone)]
pub struct ExportBlock {
    pub data: Arc<LogData>,
    /// 絞り込み後の先頭行
    pub start: usize,
    /// 絞り込み後の行数
    pub len: usize,
    /// 出力する列
    pub cols: Vec<usize>,
}

impl ExportBlock {
    /// 全列を出力するブロック
    pub fn all_columns(data: Arc<LogData>, range: Option<(f64, f64)>) -> Self {
        let cols = (0..data.column_count()).collect();
        Self::new(data, cols, range)
    }

    /// 範囲 [range_min, range_max] で絞り込んだブロック（range が None なら全件）
    pub fn new(data: Arc<LogData>, cols: Vec<usize>, range: Option<(f64, f64)>) -> Self {
        let (start, end) = match range {
            Some((lo, hi)) => (data.lower_bound(lo), data.upper_bound(hi)),
            None => (0, data.count()),
        };
        Self {
            data,
            start,
            len: end.saturating_sub(start),
            cols,
        }
    }
}

/// 出力の進み具合（処理済み行数・総行数）
#[derive(Debug, Default)]
pub struct ExportProgress {
    pub processed: AtomicU64,
    pub total: AtomicU64,
}

impl ExportProgress {
    /// 0〜99%（100% は完了通知で表す）
    pub fn percent(&self) -> u32 {
        let t = self.total.load(Ordering::Relaxed);
        let p = self.processed.load(Ordering::Relaxed);
        p.checked_mul(100)
            .and_then(|x| x.checked_div(t))
            .map_or(0, |v| (v as u32).min(99))
    }
}

/// 1 フィールドを書く（CSV は "" で囲み " を "" に、TSV はタブ・改行を空白に）
pub fn write_field(out: &mut Vec<u8>, text: &str, is_csv: bool) {
    let bytes = encode_cp932(text);
    if is_csv {
        out.push(b'"');
        for &c in bytes.iter() {
            match c {
                b'\r' | b'\n' => out.push(b' '),
                b'"' => out.extend_from_slice(b"\"\""),
                _ => out.push(c),
            }
        }
        out.push(b'"');
    } else {
        for &c in bytes.iter() {
            out.push(if matches!(c, b'\t' | b'\r' | b'\n') {
                b' '
            } else {
                c
            });
        }
    }
}

/// 値の書式（有限値は %.6g、欠損は空欄）
pub fn format_value(v: f64) -> String {
    if v.is_finite() {
        fmt_g(v, 6)
    } else {
        String::new()
    }
}

/// 数値・時刻の欄を書く。中身は引用符や改行を含まない ASCII なので、文字の変換を通さない
fn write_plain_field(out: &mut Vec<u8>, is_csv: bool, content: impl FnOnce(&mut Vec<u8>)) {
    if is_csv {
        out.push(b'"');
    }
    content(out);
    if is_csv {
        out.push(b'"');
    }
}

/// ブロック群を時刻昇順にマージして書き出す
pub fn write_blocks(
    w: &mut impl Write,
    blocks: &[ExportBlock],
    is_csv: bool,
    progress: &ExportProgress,
) -> std::io::Result<()> {
    let delim = if is_csv { b',' } else { b'\t' };
    let mut line: Vec<u8> = Vec::with_capacity(4096);

    let all_rows = blocks.iter().all(|b| b.data.is_row_axis());
    let time_header = if all_rows { "行番号" } else { "時刻" };
    write_field(&mut line, time_header, is_csv);
    for blk in blocks {
        for &c in &blk.cols {
            line.push(delim);
            write_field(&mut line, &blk.data.names[c], is_csv);
        }
    }
    line.extend_from_slice(b"\r\n");
    w.write_all(&line)?;

    let total: u64 = blocks.iter().map(|b| b.len as u64).sum();
    progress.total.store(total, Ordering::Relaxed);
    progress.processed.store(0, Ordering::Relaxed);
    let mut pos = vec![0usize; blocks.len()];
    let mut rows = 0u64;
    loop {
        let mut min_ts: Option<f64> = None;
        for (b, blk) in blocks.iter().enumerate() {
            if pos[b] < blk.len {
                let ts = blk.data.ts[blk.start + pos[b]];
                if min_ts.is_none_or(|m| ts < m) {
                    min_ts = Some(ts);
                }
            }
        }
        let Some(min_ts) = min_ts else { break };
        line.clear();
        write_plain_field(&mut line, is_csv, |out| {
            format_timestamp_full_into(out, min_ts)
        });
        for (b, blk) in blocks.iter().enumerate() {
            let matched = pos[b] < blk.len && blk.data.ts[blk.start + pos[b]] == min_ts;
            let row = blk.start + pos[b];
            for &c in &blk.cols {
                line.push(delim);
                let value = matched
                    .then(|| blk.data.cols[c][row])
                    .filter(|v| v.is_finite());
                write_plain_field(&mut line, is_csv, |out| {
                    if let Some(v) = value {
                        fmt_g_into(out, v, 6);
                    }
                });
            }
            if matched {
                pos[b] += 1;
            }
        }
        line.extend_from_slice(b"\r\n");
        w.write_all(&line)?;
        rows += 1;
        if rows & 0xFF == 0 {
            let done: u64 = pos.iter().map(|&p| p as u64).sum();
            progress.processed.store(done, Ordering::Relaxed);
        }
    }
    w.flush()
}

/// 表形式（見出し 1 行＋データ行）を CSV/TSV で書く（散布図・ヒストグラム・FFT の保存用）
pub fn write_table(
    w: &mut impl Write,
    header: &[&str],
    rows: impl Iterator<Item = Vec<String>>,
    is_csv: bool,
) -> std::io::Result<()> {
    let delim = if is_csv { b',' } else { b'\t' };
    let mut line = Vec::new();
    for (i, h) in header.iter().enumerate() {
        if i > 0 {
            line.push(delim);
        }
        write_field(&mut line, h, is_csv);
    }
    line.extend_from_slice(b"\r\n");
    w.write_all(&line)?;
    for r in rows {
        line.clear();
        for (i, f) in r.iter().enumerate() {
            if i > 0 {
                line.push(delim);
            }
            write_field(&mut line, f, is_csv);
        }
        line.extend_from_slice(b"\r\n");
        w.write_all(&line)?;
    }
    w.flush()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::time::parse_datetime_to_ms;

    fn data(name: &str, ts: &[&str], v: &[f64]) -> Arc<LogData> {
        let ts: Vec<f64> = ts
            .iter()
            .map(|s| parse_datetime_to_ms(s.as_bytes()))
            .collect();
        Arc::new(LogData::new(
            name.into(),
            ts,
            vec![v.to_vec()],
            vec![name.into()],
        ))
    }

    #[test]
    fn merge_by_timestamp() {
        let a = data(
            "A",
            &["2026/01/01 00:00:00.000", "2026/01/01 00:00:01.000"],
            &[1.0, 2.0],
        );
        let b = data(
            "B",
            &["2026/01/01 00:00:01.000", "2026/01/01 00:00:02.000"],
            &[f64::NAN, 1234567.0],
        );
        let blocks = vec![
            ExportBlock::new(a, vec![0], None),
            ExportBlock::new(b, vec![0], None),
        ];
        let mut out = Vec::new();
        let p = ExportProgress::default();
        write_blocks(&mut out, &blocks, true, &p).unwrap();
        let s = crate::core::text::decode(&out);
        assert_eq!(
            s,
            "\"時刻\",\"A\",\"B\"\r\n\
             \"2026/01/01 00:00:00.000\",\"1\",\"\"\r\n\
             \"2026/01/01 00:00:01.000\",\"2\",\"\"\r\n\
             \"2026/01/01 00:00:02.000\",\"\",\"1.23457e+06\"\r\n"
        );
        // CP932 で書かれている
        assert_eq!(&out[..6], &[b'"', 0x8E, 0x9E, 0x8D, 0x8F, b'"']);
        let mut tsv = Vec::new();
        write_blocks(&mut tsv, &blocks[..1], false, &p).unwrap();
        assert!(
            crate::core::text::decode(&tsv)
                .starts_with("時刻\tA\r\n2026/01/01 00:00:00.000\t1\r\n")
        );
    }

    #[test]
    fn range_filter() {
        let a = data(
            "A",
            &[
                "2026/01/01 00:00:00",
                "2026/01/01 00:00:01",
                "2026/01/01 00:00:02",
            ],
            &[1.0, 2.0, 3.0],
        );
        let lo = a.ts[1];
        let blk = ExportBlock::new(a.clone(), vec![0], Some((lo, lo)));
        assert_eq!((blk.start, blk.len), (1, 1));
    }
}
