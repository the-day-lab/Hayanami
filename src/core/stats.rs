//! グラフ上の右クリック選択範囲の統計

use super::analysis::regression;
use super::data::{LogData, median_in_place};
use super::numfmt::{fmt_f, fmt_g};
use super::time::{format_timestamp_ms, is_row_ts};

/// 画面上の矩形（クライアント座標。left<right, top<bottom）
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RectF {
    pub left: f64,
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
}

/// 選択範囲の統計
#[derive(Debug, Clone, Default)]
pub struct SelectionStats {
    pub count: usize,
    pub min: f64,
    pub max: f64,
    pub avg: f64,
    pub median: f64,
    pub std_dev: f64,
    pub has_regression: bool,
    pub slope: f64,
    pub intercept: f64,
    pub r_squared: f64,
    pub start_value: f64,
    pub end_value: f64,
    pub change: f64,
    pub elapsed_seconds: f64,
    pub start_time_ms: f64,
    pub end_time_ms: f64,
    pub raw_ts: Vec<f64>,
    pub raw_values: Vec<f64>,
}

impl SelectionStats {
    /// 開始点から終了点への変化量を出せるか
    pub fn has_change(&self) -> bool {
        self.count >= 2
    }
}

/// 選択範囲内のデータの統計を計算する。
/// `plot` はプロット領域、`v_min/v_max` は描画に使った Y 範囲。描画と同じ式で座標へ変換し、
/// プロット領域内かつ選択矩形内の点だけを対象にする。1 件もなければ None
#[allow(clippy::too_many_arguments)]
pub fn calculate_selection_stats(
    data: &LogData,
    col: usize,
    plot: RectF,
    sel: RectF,
    t_min: f64,
    t_max: f64,
    v_min: f64,
    v_max: f64,
) -> Option<SelectionStats> {
    if col >= data.column_count() || data.count() == 0 {
        return None;
    }
    let gw = (plot.right - plot.left).trunc();
    let gh = (plot.bottom - plot.top).trunc();
    if gw <= 0.0 || gh <= 0.0 {
        return None;
    }
    let t_range = t_max - t_min;
    if t_range <= 0.0 {
        return None;
    }
    let mut v_range = v_max - v_min;
    if v_range == 0.0 {
        v_range = 1.0;
    }
    let (sl, sr) = (sel.left.min(sel.right), sel.left.max(sel.right));
    let (st, sb) = (sel.top.min(sel.bottom), sel.top.max(sel.bottom));

    let mut raw_ts = Vec::new();
    let mut raw_values = Vec::new();
    let mut sum_y = 0.0;
    let (mut min_v, mut max_v) = (f64::MAX, -f64::MAX);

    // 選択した横幅に入りうる時刻の行だけを調べる（座標の切り捨てがあるので前後に 2px の余裕）
    let time_at = |x: f64| t_min + (x - plot.left) * t_range / gw;
    let start = data.lower_bound(time_at(sl.max(plot.left) - 2.0));
    let end = data
        .upper_bound(time_at(sr.min(plot.right) + 2.0))
        .max(start);

    for (&ts, &v) in data.ts[start..end].iter().zip(&data.cols[col][start..end]) {
        if !v.is_finite() {
            continue;
        }
        let x = plot.left + ((ts - t_min) / t_range * gw).trunc();
        let y = plot.bottom - ((v - v_min) / v_range * gh).trunc();
        if x < plot.left || x > plot.right || y < plot.top || y > plot.bottom {
            continue;
        }
        if x < sl || x > sr || y < st || y > sb {
            continue;
        }
        raw_ts.push(ts);
        raw_values.push(v);
        min_v = min_v.min(v);
        max_v = max_v.max(v);
        sum_y += v;
    }
    let count = raw_values.len();
    let (&t0, &t_last) = (raw_ts.first()?, raw_ts.last()?);
    let (start_value, end_value) = (raw_values[0], raw_values[count - 1]);
    let avg = sum_y / count as f64;
    let var: f64 = raw_values.iter().map(|v| (v - avg) * (v - avg)).sum();
    let std_dev = (var / count as f64).sqrt();
    // 中央値は並びを変えるので、複製で求める
    let median = median_in_place(&mut raw_values.clone());

    let mut st_out = SelectionStats {
        count,
        min: min_v,
        max: max_v,
        avg,
        median,
        std_dev,
        start_value,
        end_value,
        change: end_value - start_value,
        elapsed_seconds: (t_last - t0) / 1000.0,
        start_time_ms: t0,
        end_time_ms: t_last,
        raw_ts,
        raw_values,
        ..Default::default()
    };
    // 値がすべて同じときは、丸め誤差を傾きや R^2 にしない
    let flat = max_v <= min_v;
    let points: Vec<(f64, f64)> = st_out
        .raw_ts
        .iter()
        .zip(&st_out.raw_values)
        .map(|(&ts, &v)| ((ts - t0) / 1000.0, v))
        .collect();
    if flat && st_out.elapsed_seconds > 0.0 {
        st_out.intercept = min_v;
        st_out.has_regression = true;
    } else if !flat && let Some((slope, intercept, r2)) = regression(&points) {
        (st_out.slope, st_out.intercept, st_out.r_squared) = (slope, intercept, r2);
        st_out.has_regression = true;
    }
    Some(st_out)
}

fn f4(v: f64) -> String {
    fmt_f(v, 4)
}

fn g6(v: f64) -> String {
    fmt_g(v, 6)
}

/// 統計ダイアログの本文
pub fn build_stats_text(graph_no: usize, column: &str, st: &SelectionStats) -> String {
    let mut m = String::new();
    m += "選択範囲の統計情報\r\n";
    m += &format!("開始点：{}\r\n", format_timestamp_ms(st.start_time_ms));
    m += &format!("終了点：{}\r\n\r\n", format_timestamp_ms(st.end_time_ms));
    m += &format!("[グラフ{graph_no}] {column} (データ数={})\r\n", st.count);
    m += &format!("  最大値: {}\r\n", f4(st.max));
    m += &format!("  最小値: {}\r\n", f4(st.min));
    m += &format!("  平均値: {}\r\n", f4(st.avg));
    m += &format!("  中央値: {}\r\n", f4(st.median));
    m += &format!("  標準偏差: {}\r\n\r\n", f4(st.std_dev));
    if st.has_change() {
        m += "変化量（開始点→終了点）\r\n";
        m += &format!("  開始点: {}\r\n", f4(st.start_value));
        m += &format!("  終了点: {}\r\n", f4(st.end_value));
        m += &format!("  変化量: {}\r\n", f4(st.change));
        let e = st.elapsed_seconds;
        if e > 1e-9 && is_row_ts(st.start_time_ms) {
            m += &format!("  経過行数: {} 行\r\n", g6(e));
            m += &format!("  1行当たり変化量: {}\r\n\r\n", g6(st.change / e));
        } else if e > 1e-9 {
            m += &format!(
                "  経過時間: {} 秒 ({} 分 / {} 時)\r\n",
                f4(e),
                f4(e / 60.0),
                f4(e / 3600.0)
            );
            m += "  時間当たり変化量:\r\n";
            m += &format!("    {} /秒\r\n", g6(st.change / e));
            m += &format!("    {} /分\r\n", g6(st.change / e * 60.0));
            m += &format!("    {} /時\r\n\r\n", g6(st.change / e * 3600.0));
        } else {
            m += "  経過時間: 0秒のため時間当たり変化量は計算できません\r\n\r\n";
        }
    } else {
        m += "変化量: データ点が2点未満のため計算できません\r\n\r\n";
    }
    if st.has_regression {
        let x_unit = if is_row_ts(st.start_time_ms) {
            "行数"
        } else {
            "秒"
        };
        m += &format!("近似直線（x=選択範囲内の最初のデータ点からの経過{x_unit}）\r\n");
        m += &format!("  y = {} x + {}\r\n", g6(st.slope), g6(st.intercept));
        m += &format!("  傾き: {}\r\n", g6(st.slope));
        m += &format!("  切片: {}\r\n", g6(st.intercept));
        m += &format!("  R^2: {}\r\n\r\n", f4(st.r_squared));
        m += "近似直線による変化量（全データの傾向から算出）\r\n";
        m += &format!("  変化量: {}\r\n", f4(st.slope * st.elapsed_seconds));
        if is_row_ts(st.start_time_ms) {
            m += &format!("  1行当たり変化量: {}\r\n", g6(st.slope));
        } else {
            m += "  時間当たり変化量:\r\n";
            m += &format!("    {} /秒\r\n", g6(st.slope));
            m += &format!("    {} /分\r\n", g6(st.slope * 60.0));
            m += &format!("    {} /時\r\n", g6(st.slope * 3600.0));
        }
    } else {
        m += "近似直線: データ点が2点未満のため計算できません\r\n";
    }
    m
}

/// 「生データもコピー」の本文（統計文言＋区切り線＋時刻・値のタブ区切り表）
pub fn build_raw_data_text(summary: &str, column: &str, st: &SelectionStats) -> Option<String> {
    if st.count == 0 || st.raw_ts.is_empty() {
        return None;
    }
    let mut s = String::with_capacity(summary.len() + st.count * 40 + 128);
    s += summary;
    s += "\r\n";
    s += "----------------------------------------\r\n";
    let head = if is_row_ts(st.start_time_ms) {
        "行番号"
    } else {
        "時刻"
    };
    s += &format!("{head}\t{column}\r\n");
    for (t, v) in st.raw_ts.iter().zip(&st.raw_values) {
        s += &format!("{}\t{}\r\n", format_timestamp_ms(*t), g6(*v));
    }
    Some(s)
}

/// 区間 A/B 比較で保持する 1 区間分の集計
#[derive(Debug, Clone, Default)]
pub struct RegionSnapshot {
    pub graph_idx: usize,
    pub column: String,
    pub stats: SelectionStats,
}

impl RegionSnapshot {
    pub fn new(graph_idx: usize, column: &str, st: &SelectionStats) -> Self {
        // 比較表示に生データは使わないので、複製しない
        let stats = SelectionStats {
            raw_ts: Vec::new(),
            raw_values: Vec::new(),
            ..*st
        };
        Self {
            graph_idx,
            column: column.to_string(),
            stats,
        }
    }
}

/// 比較ダイアログの「区間A」「区間B」列の文言
pub fn build_region_column_text(label: &str, r: &RegionSnapshot) -> String {
    let st = &r.stats;
    let mut s = String::new();
    s += &format!("{label}\r\n\r\n");
    s += &format!(
        "グラフ{}\r\n{}\r\n(データ数={})\r\n\r\n",
        r.graph_idx + 1,
        r.column,
        st.count
    );
    s += &format!(
        "期間：\r\n{}\r\n～{}\r\n\r\n",
        format_timestamp_ms(st.start_time_ms),
        format_timestamp_ms(st.end_time_ms)
    );
    s += &format!("平均値：{}\r\n", f4(st.avg));
    s += &format!("最大値：{}\r\n", f4(st.max));
    s += &format!("最小値：{}\r\n", f4(st.min));
    s += &format!("中央値：{}\r\n", f4(st.median));
    s += &format!("標準偏差：{}\r\n\r\n", f4(st.std_dev));
    if st.has_change() {
        s += "変化量(開始→終了)\r\n";
        s += &format!("開始点：{}\r\n", f4(st.start_value));
        s += &format!("終了点：{}\r\n", f4(st.end_value));
        s += &format!("変化量：{}\r\n", f4(st.change));
        let e = st.elapsed_seconds;
        if e > 1e-9 && is_row_ts(st.start_time_ms) {
            s += &format!(
                "経過行数：{}行\r\n1行当たり変化量：\r\n{}\r\n\r\n",
                g6(e),
                g6(st.change / e)
            );
        } else if e > 1e-9 {
            s += &format!(
                "経過時間：\r\n{}秒\r\n({}分/{}時)\r\n",
                f4(e),
                f4(e / 60.0),
                f4(e / 3600.0)
            );
            s += &format!(
                "時間当たり変化量：\r\n{} /秒\r\n{} /分\r\n{} /時\r\n\r\n",
                g6(st.change / e),
                g6(st.change / e * 60.0),
                g6(st.change / e * 3600.0)
            );
        } else {
            s += "経過0秒のため\r\n時間当たり変化量は\r\n計算できません\r\n\r\n";
        }
    } else {
        s += "変化量：\r\nデータ点が2点未満のため\r\n計算できません\r\n\r\n";
    }
    if st.has_regression {
        s += "近似直線\r\n";
        s += &format!("傾き：{}\r\n", g6(st.slope));
        s += &format!("切片：{}\r\n", g6(st.intercept));
        s += &format!("R^2：{}\r\n\r\n", f4(st.r_squared));
        s += &format!(
            "近似直線による\r\n変化量：{}\r\n",
            f4(st.slope * st.elapsed_seconds)
        );
        if is_row_ts(st.start_time_ms) {
            s += &format!("{} /行\r\n", g6(st.slope));
        } else {
            s += &format!(
                "{} /秒\r\n{} /分\r\n{} /時\r\n",
                g6(st.slope),
                g6(st.slope * 60.0),
                g6(st.slope * 3600.0)
            );
        }
    } else {
        s += "近似直線：\r\nデータ点が2点未満のため\r\n計算できません\r\n";
    }
    s
}

/// 比較ダイアログの「比較統計」列（B − A）
pub fn build_comparison_text(a: &RegionSnapshot, b: &RegionSnapshot) -> String {
    let (sa, sb) = (&a.stats, &b.stats);
    let mut c = String::new();
    c += "比較統計\r\n(B − A)\r\n\r\n";
    let avg_diff = sb.avg - sa.avg;
    c += &format!("平均値の差分：\r\n{}\r\n", f4(avg_diff));
    if sa.avg.abs() > 1e-9 {
        c += &format!(
            "平均値の変化率：\r\n{}%\r\n\r\n",
            fmt_f(avg_diff / sa.avg * 100.0, 2)
        );
    } else {
        c += "平均値の変化率：\r\nAが0近傍のため計算不可\r\n\r\n";
    }
    c += &format!("最大値の差分：\r\n{}\r\n\r\n", f4(sb.max - sa.max));
    c += &format!("最小値の差分：\r\n{}\r\n\r\n", f4(sb.min - sa.min));
    c += &format!("中央値の差分：\r\n{}\r\n\r\n", f4(sb.median - sa.median));
    c += &format!(
        "標準偏差の差分：\r\n{}\r\n\r\n",
        f4(sb.std_dev - sa.std_dev)
    );
    if sa.has_change() && sb.has_change() {
        let d = sb.change - sa.change;
        c += &format!("変化量の差分：\r\n{}\r\n", f4(d));
        if sa.change.abs() > 1e-9 {
            c += &format!(
                "変化量の変化率：\r\n{}%\r\n\r\n",
                fmt_f(d / sa.change.abs() * 100.0, 2)
            );
        } else {
            c += "変化量の変化率：\r\nAが0近傍のため計算不可\r\n\r\n";
        }
    } else {
        c += "変化量の差分：\r\nA/Bいずれかがデータ2点未満\r\nのため計算不可\r\n\r\n";
    }
    if sa.has_regression && sb.has_regression {
        c += &format!(
            "近似直線の傾きの差分：\r\n{}\r\n\r\n",
            g6(sb.slope - sa.slope)
        );
        c += &format!("R^2の差分：\r\n{}\r\n", f4(sb.r_squared - sa.r_squared));
    } else {
        c += "近似直線の差分：\r\nA/Bいずれかがデータ2点未満\r\nのため計算不可\r\n";
    }
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selection_stats_linear() {
        // 1 秒ごとに 1 ずつ増える直線
        let ts: Vec<f64> = (0..11).map(|i| f64::from(i) * 1000.0).collect();
        let v: Vec<f64> = (0..11).map(f64::from).collect();
        let d = LogData::new("x".into(), ts, vec![v], vec!["v".into()]);
        let plot = RectF {
            left: 0.0,
            top: 0.0,
            right: 1000.0,
            bottom: 1000.0,
        };
        let sel = RectF {
            left: 0.0,
            top: 0.0,
            right: 1000.0,
            bottom: 1000.0,
        };
        let st = calculate_selection_stats(&d, 0, plot, sel, 0.0, 10000.0, 0.0, 10.0).unwrap();
        assert_eq!(st.count, 11);
        assert_eq!(st.avg, 5.0);
        assert_eq!(st.median, 5.0);
        assert!(st.has_regression);
        assert!((st.slope - 1.0).abs() < 1e-12);
        assert!((st.r_squared - 1.0).abs() < 1e-12);
        assert_eq!(st.change, 10.0);
        let text = build_stats_text(1, "v", &st);
        assert!(text.contains("  平均値: 5.0000\r\n"));
        assert!(text.contains("  y = 1 x + 0\r\n"));
        // 選択範囲外
        let sel2 = RectF {
            left: 2000.0,
            top: 0.0,
            right: 3000.0,
            bottom: 10.0,
        };
        assert!(calculate_selection_stats(&d, 0, plot, sel2, 0.0, 10000.0, 0.0, 10.0).is_none());
    }

    #[test]
    fn narrowed_scan_finds_the_same_points() {
        // 表示範囲の外にも点がある並びで、座標の切り捨てで端に入る点を落とさないことを確かめる
        let n = 3000;
        let ts: Vec<f64> = (0..n).map(|i| f64::from(i) * 7.0).collect();
        let v = vec![5.0; n as usize];
        let d = LogData::new("x".into(), ts.clone(), vec![v], vec!["v".into()]);
        let plot = RectF {
            left: 50.0,
            top: 0.0,
            right: 750.0,
            bottom: 100.0,
        };
        let (t_min, t_max) = (1000.0, 15_000.0);
        for (l, r) in [
            (0.0, 50.0),
            (50.0, 51.0),
            (333.0, 334.0),
            (749.0, 900.0),
            (0.0, 900.0),
        ] {
            let sel = RectF {
                left: l,
                top: 0.0,
                right: r,
                bottom: 100.0,
            };
            let expected = ts
                .iter()
                .map(|t| plot.left + ((t - t_min) / (t_max - t_min) * 700.0).trunc())
                .filter(|&x| x >= plot.left && x <= plot.right && x >= l && x <= r)
                .count();
            let got = calculate_selection_stats(&d, 0, plot, sel, t_min, t_max, 0.0, 10.0)
                .map_or(0, |s| s.count);
            assert_eq!(got, expected, "{l} {r}");
        }
    }

    #[test]
    fn r_squared_survives_a_large_offset() {
        let ts: Vec<f64> = (0..100).map(|i| f64::from(i) * 1000.0).collect();
        let v: Vec<f64> = (0..100).map(|i| 1.0e9 + f64::from(i) * 0.001).collect();
        let d = LogData::new("x".into(), ts, vec![v], vec!["v".into()]);
        let r = RectF {
            left: 0.0,
            top: 0.0,
            right: 1000.0,
            bottom: 1000.0,
        };
        let (lo, hi) = (1.0e9, 1.0e9 + 0.1);
        let st = calculate_selection_stats(&d, 0, r, r, 0.0, 99_000.0, lo, hi).unwrap();
        assert!((st.slope - 0.001).abs() < 1e-6, "{}", st.slope);
        assert!((st.r_squared - 1.0).abs() < 1e-6, "{}", st.r_squared);
    }
}
