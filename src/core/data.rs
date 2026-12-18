//! 読み込んだ 1 ソース分のデータ
//!
//! 値は列ごとの配列で持つ
//! （グラフ描画は 1 列を時刻順に走査するため、列ごとに連続している方が速い）。
//! 読み込み後は変更しないため、列ごとの Y 範囲などのキャッシュは OnceLock で遅延計算する
//! （複数スレッド（散布図などの集計）から同時に読んでも安全）。

use super::time::{is_row_ts, row_to_ts};
use std::sync::OnceLock;

/// 描画の間引きで使う、まとめて扱う行数
pub const BLOCK_ROWS: usize = 256;

/// 列の BLOCK_ROWS 行ぶんの要約（描くたびに全行を調べ直さないため）
#[derive(Debug, Clone, Copy)]
pub struct Block {
    /// 値がある行の最小・最大（1 つもなければ min > max）
    pub min: f64,
    pub max: f64,
    /// 値がある行のうち、最初と最後の値（1 つもなければ NaN）
    pub first: f64,
    pub last: f64,
    /// 先頭・末尾の行に値がない
    pub first_missing: bool,
    pub last_missing: bool,
}

#[derive(Debug, Default, Clone)]
struct ColumnCache {
    blocks: OnceLock<Vec<Block>>,
    y_range: OnceLock<(f64, f64)>,
    raw_min_max: OnceLock<(f64, f64)>,
    mean_std: OnceLock<(f64, f64)>,
    positive: OnceLock<Option<(f64, f64)>>,
}

/// 1 ソース分のデータ
#[derive(Debug, Clone)]
pub struct LogData {
    /// 元ファイルのパス（先頭ファイル）。結合データは「先頭ファイル名_union」
    pub filepath: String,
    /// 時刻（ミリ秒、昇順が前提）
    pub ts: Vec<f64>,
    /// 列ごとの値（cols[列][行]）
    pub cols: Vec<Vec<f64>>,
    /// 列名
    pub names: Vec<String>,
    cache: Vec<ColumnCache>,
}

impl LogData {
    pub fn new(filepath: String, ts: Vec<f64>, cols: Vec<Vec<f64>>, names: Vec<String>) -> Self {
        let cache = (0..cols.len()).map(|_| ColumnCache::default()).collect();
        Self {
            filepath,
            ts,
            cols,
            names,
            cache,
        }
    }

    /// 全部の行の時刻を delta ミリ秒ずらす（値の要約は行の順で作るので、そのまま使える）
    pub fn shift_time(&mut self, delta: f64) {
        for t in &mut self.ts {
            *t += delta;
        }
    }

    /// 列を末尾に足す（values は行数ぶん）。同じ名前があるときは番号を付ける。戻り値は付けた名前
    pub fn push_column(&mut self, name: &str, values: Vec<f64>) -> String {
        debug_assert_eq!(values.len(), self.count());
        let mut unique = name.to_string();
        let mut n = 1;
        while self.names.contains(&unique) {
            n += 1;
            unique = format!("{name}({n})");
        }
        self.cols.push(values);
        self.names.push(unique.clone());
        self.cache.push(ColumnCache::default());
        unique
    }

    pub fn count(&self) -> usize {
        self.ts.len()
    }

    pub fn column_count(&self) -> usize {
        self.cols.len()
    }

    /// コンボ等に出す表示名（パスの最後の要素。Excel のシートは末尾の .csv を除く）
    pub fn display_name(&self) -> &str {
        let name = crate::core::text::base_name(&self.filepath);
        crate::core::xlsx::sheet_display_name(name).unwrap_or(name)
    }

    pub fn first_ts(&self) -> Option<f64> {
        self.ts.first().copied()
    }

    pub fn last_ts(&self) -> Option<f64> {
        self.ts.last().copied()
    }

    /// 先頭と末尾の時刻（幅がないときは None）
    pub fn time_span(&self) -> Option<(f64, f64)> {
        let (a, b) = (self.first_ts()?, self.last_ts()?);
        (b > a).then_some((a, b))
    }

    /// 日時の列がなく、行番号を横軸にしているデータか
    pub fn is_row_axis(&self) -> bool {
        self.first_ts().is_some_and(is_row_ts)
    }

    /// ts 以上となる最初の行
    pub fn lower_bound(&self, ts: f64) -> usize {
        self.ts.partition_point(|&t| t < ts)
    }

    /// ts より大きい最初の行
    pub fn upper_bound(&self, ts: f64) -> usize {
        self.ts.partition_point(|&t| t <= ts)
    }

    /// 最も近い時刻の行
    pub fn find_nearest(&self, ts: f64) -> Option<usize> {
        self.nearest_from(self.lower_bound(ts), ts)
    }

    /// 昇順の時刻の並びそれぞれに最も近い行（前の位置から進めるだけなので、1 件ずつ探すより速い）
    pub fn nearest_rows<'a>(
        &'a self,
        times: &'a [f64],
    ) -> impl Iterator<Item = Option<usize>> + 'a {
        let mut lower = 0;
        times.iter().map(move |&ts| {
            while self.ts.get(lower).is_some_and(|&t| t < ts) {
                lower += 1;
            }
            self.nearest_from(lower, ts)
        })
    }

    /// lower（ts 以上となる最初の行）とその手前のうち、近い方
    fn nearest_from(&self, lower: usize, ts: f64) -> Option<usize> {
        let mut i = lower.min(self.ts.len().checked_sub(1)?);
        if i > 0 && (self.ts[i - 1] - ts).abs() < (self.ts[i] - ts).abs() {
            i -= 1;
        }
        Some(i)
    }

    /// BLOCK_ROWS 行ごとの要約（端数の行は含まない）
    pub fn blocks(&self, col: usize) -> &[Block] {
        self.cache[col].blocks.get_or_init(|| {
            self.cols[col]
                .as_chunks::<BLOCK_ROWS>()
                .0
                .iter()
                .map(|rows| {
                    let (min, max) = rows
                        .iter()
                        .filter(|v| v.is_finite())
                        .fold((f64::MAX, -f64::MAX), |(lo, hi), &v| (lo.min(v), hi.max(v)));
                    Block {
                        min,
                        max,
                        first: rows
                            .iter()
                            .copied()
                            .find(|v| v.is_finite())
                            .unwrap_or(f64::NAN),
                        last: rows
                            .iter()
                            .rev()
                            .copied()
                            .find(|v| v.is_finite())
                            .unwrap_or(f64::NAN),
                        first_missing: !rows[0].is_finite(),
                        last_missing: !rows[BLOCK_ROWS - 1].is_finite(),
                    }
                })
                .collect()
        })
    }

    /// グラフ単体表示用の Y 範囲
    pub fn y_range(&self, col: usize) -> (f64, f64) {
        *self.cache[col]
            .y_range
            .get_or_init(|| compute_y_range(&self.cols[col]))
    }

    /// 実データそのままの最小・最大
    pub fn raw_min_max(&self, col: usize) -> (f64, f64) {
        *self.cache[col]
            .raw_min_max
            .get_or_init(|| compute_raw_min_max(self.cols[col].iter().copied()))
    }

    /// 正の値の最小・最大（対数軸の範囲。正の値がなければ None）
    pub fn positive_min_max(&self, col: usize) -> Option<(f64, f64)> {
        *self.cache[col].positive.get_or_init(|| {
            self.cols[col]
                .iter()
                .copied()
                .filter(|v| v.is_finite() && *v > 0.0)
                .fold(None, |r, v| {
                    let (lo, hi) = r.unwrap_or((v, v));
                    Some((lo.min(v), hi.max(v)))
                })
        })
    }

    /// 平均・母標準偏差
    pub fn mean_std(&self, col: usize) -> (f64, f64) {
        *self.cache[col]
            .mean_std
            .get_or_init(|| compute_mean_std(self.cols[col].iter().copied()))
    }
}

/// Y 範囲の計算部分
pub fn compute_y_range(values: &[f64]) -> (f64, f64) {
    let mut v_min = f64::MAX;
    let mut v_max = -f64::MAX;
    let mut finite: Vec<f64> = Vec::with_capacity(values.len());
    let mut is_flag = true;
    for &v in values {
        if !v.is_finite() {
            continue;
        }
        if v < v_min {
            v_min = v;
        }
        if v > v_max {
            v_max = v;
        }
        if v != 0.0 && v != 1.0 {
            is_flag = false;
        }
        finite.push(v);
    }
    if v_min == f64::MAX {
        return (-1.0, 1.0);
    }
    if is_flag {
        // 0/1 のフラグデータは MAX を 2 に固定して見やすくする
        return (0.0, 2.0);
    }
    let raw_max = v_max;
    let median = median_in_place(&mut finite);
    let calc_max = 2.0 * median - v_min;
    if calc_max < raw_max {
        (v_min, raw_max)
    } else if calc_max <= v_min + 1e-6 {
        (median - 0.5, median + 0.5)
    } else {
        (v_min, calc_max)
    }
}

/// 中央値（偶数件は中央 2 つの平均）。全体は並べ替えず、values の順は変わる。空では呼べない
pub fn median_in_place(values: &mut [f64]) -> f64 {
    let n = values.len();
    let (lower, &mut upper, _) = values.select_nth_unstable_by(n / 2, f64::total_cmp);
    if !n.is_multiple_of(2) {
        return upper;
    }
    let below = lower
        .iter()
        .copied()
        .max_by(f64::total_cmp)
        .unwrap_or(upper);
    (below + upper) / 2.0
}

/// 実データの最小・最大の計算部分（データなしは -1〜1、全件同値は MIN〜MIN+1）
pub fn compute_raw_min_max(values: impl Iterator<Item = f64>) -> (f64, f64) {
    let mut v_min = f64::MAX;
    let mut v_max = -f64::MAX;
    for v in values {
        if !v.is_finite() {
            continue;
        }
        if v < v_min {
            v_min = v;
        }
        if v > v_max {
            v_max = v;
        }
    }
    if v_min == f64::MAX {
        (-1.0, 1.0)
    } else if v_max <= v_min {
        (v_min, v_min + 1.0)
    } else {
        (v_min, v_max)
    }
}

/// 平均・母標準偏差（有限値のみ。データなしは 0, 0）
pub fn compute_mean_std(values: impl Iterator<Item = f64> + Clone) -> (f64, f64) {
    let mut sum = 0.0;
    let mut n = 0usize;
    for v in values.clone() {
        if v.is_finite() {
            sum += v;
            n += 1;
        }
    }
    if n == 0 {
        return (0.0, 0.0);
    }
    let mean = sum / n as f64;
    let mut var = 0.0;
    for v in values {
        if v.is_finite() {
            var += (v - mean) * (v - mean);
        }
    }
    (mean, (var / n as f64).sqrt())
}

/// 結合後のファイル名（先頭ファイル名から拡張子を除き "_union" を付ける）
pub fn union_filepath(first: &str) -> String {
    let (dir, base) = match first.rfind(['\\', '/']) {
        Some(i) => (&first[..i], &first[i + 1..]),
        None => ("", first),
    };
    let stem = match base.rfind('.') {
        Some(d) => &base[..d],
        None => base,
    };
    if dir.is_empty() {
        format!("{stem}_union")
    } else {
        format!("{dir}\\{stem}_union")
    }
}

/// 列の構成（数・名前・順序）が同じか
pub fn columns_match(a: &LogData, b: &LogData) -> bool {
    a.names == b.names && a.is_row_axis() == b.is_row_axis()
}

/// 時刻が昇順でなければ、行ごと並べ替える（同じ時刻の行は元の順。描画・検索は昇順が前提）
pub fn sort_by_time(ts: &mut Vec<f64>, cols: &mut [Vec<f64>]) {
    if ts.is_sorted() {
        return;
    }
    let mut order: Vec<usize> = (0..ts.len()).collect();
    order.sort_by(|&a, &b| ts[a].total_cmp(&ts[b]));
    *ts = order.iter().map(|&i| ts[i]).collect();
    for col in cols {
        *col = order.iter().map(|&i| col[i]).collect();
    }
}

/// 指定の順にレコードを連結し、時刻の昇順にした新しいデータ
pub fn merge_sources(parts: &[&LogData]) -> Option<LogData> {
    let first = parts.first()?;
    let total: usize = parts.iter().map(|p| p.count()).sum();
    let mut ts = Vec::with_capacity(total);
    let mut cols: Vec<Vec<f64>> = (0..first.column_count())
        .map(|_| Vec::with_capacity(total))
        .collect();
    for p in parts {
        ts.extend_from_slice(&p.ts);
        for (c, col) in cols.iter_mut().enumerate() {
            col.extend_from_slice(&p.cols[c]);
        }
    }
    // 行番号軸は連結すると番号が戻るため、指定の順のまま通し番号に振り直す
    if first.is_row_axis() {
        for (i, t) in ts.iter_mut().enumerate() {
            *t = row_to_ts(i + 1);
        }
    } else {
        sort_by_time(&mut ts, &mut cols);
    }
    Some(LogData::new(
        union_filepath(&first.filepath),
        ts,
        cols,
        first.names.clone(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merge_and_union_name() {
        let a = sample();
        let b = sample();
        let m = merge_sources(&[&a, &b]).unwrap();
        assert_eq!(m.count(), 8);
        assert_eq!(m.filepath, r"C:\x\a_001_union");
        assert_eq!(union_filepath("x.log"), "x_union");
        assert!(columns_match(&a, &b));
    }

    fn sample() -> LogData {
        LogData::new(
            r"C:\x\a_001.log".into(),
            vec![0.0, 10.0, 20.0, 30.0],
            vec![vec![1.0, 2.0, 3.0, 100.0], vec![0.0, 1.0, 1.0, 0.0]],
            vec!["v".into(), "flag".into()],
        )
    }

    #[test]
    fn nearest_and_bounds() {
        let d = sample();
        assert_eq!(d.find_nearest(14.0), Some(1));
        assert_eq!(d.find_nearest(15.0), Some(2)); // 等距離は後ろ
        assert_eq!(d.find_nearest(-5.0), Some(0));
        assert_eq!(d.find_nearest(99.0), Some(3));
        assert_eq!(d.lower_bound(10.0), 1);
        assert_eq!(d.upper_bound(10.0), 2);
        assert_eq!(d.display_name(), "a_001.log");
    }

    #[test]
    fn nearest_rows_matches_one_by_one() {
        let d = sample();
        let times = [-5.0, 0.0, 4.0, 5.0, 14.0, 15.0, 30.0, 99.0];
        let one: Vec<_> = times.iter().map(|&t| d.find_nearest(t)).collect();
        assert_eq!(d.nearest_rows(&times).collect::<Vec<_>>(), one);
    }

    #[test]
    fn y_range_rules() {
        let d = sample();
        // 中央値 2.5 → 2*2.5-1=4 < 実データ最大 100 → 100
        assert_eq!(d.y_range(0), (1.0, 100.0));
        // フラグ
        assert_eq!(d.y_range(1), (0.0, 2.0));
        // フラット
        assert_eq!(compute_y_range(&[5.0, 5.0, 5.0]), (4.5, 5.5));
        // 中央値基準
        assert_eq!(compute_y_range(&[0.0, 10.0, 10.0, 12.0]), (0.0, 20.0));
        assert_eq!(compute_y_range(&[f64::NAN]), (-1.0, 1.0));
        assert_eq!(d.raw_min_max(0), (1.0, 100.0));
        let (m, s) = compute_mean_std([1.0, 3.0].into_iter());
        assert_eq!((m, s), (2.0, 1.0));
    }

    #[test]
    fn merged_data_is_in_time_order() {
        let part = |t0: f64| {
            LogData::new(
                "a".into(),
                vec![t0, t0 + 10.0],
                vec![vec![t0, t0 + 10.0]],
                vec!["v".into()],
            )
        };
        let (old, new) = (part(100.0), part(200.0));
        // 新しい方を先に指定しても、時刻は昇順になる
        let m = merge_sources(&[&new, &old]).unwrap();
        assert_eq!(m.ts, vec![100.0, 110.0, 200.0, 210.0]);
        assert_eq!(m.cols[0], m.ts);
    }
}
