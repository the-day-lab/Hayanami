//! グラフ上の右クリック選択範囲の統計

use super::analysis::regression;
use super::data::{LogData, median_in_place};
use super::numfmt::{fmt_f, fmt_g};
use super::time::{format_timestamp_ms, is_row_ts};
use crate::tr;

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
    /// 実効値（2 乗の平均の平方根）
    pub rms: f64,
    /// 周期（秒。行番号のデータは行）。平均値を上向きにまたぐのが 2 回未満なら None
    pub period: Option<f64>,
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
    // 値を縦軸の尺度へ直す（対数軸なら log10。v_min・v_max は直した後の値）
    scale: fn(f64) -> f64,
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
    let (mut sum_y, mut sum_sq) = (0.0, 0.0);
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
        let y = plot.bottom - ((scale(v) - v_min) / v_range * gh).trunc();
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
        sum_sq += v * v;
    }
    let count = raw_values.len();
    let (&t0, &t_last) = (raw_ts.first()?, raw_ts.last()?);
    let (start_value, end_value) = (raw_values[0], raw_values[count - 1]);
    let avg = sum_y / count as f64;
    let var: f64 = raw_values.iter().map(|v| (v - avg) * (v - avg)).sum();
    let std_dev = (var / count as f64).sqrt();
    let rms = (sum_sq / count as f64).sqrt();
    let period = crossing_period(&raw_ts, &raw_values, avg, std_dev);
    // 中央値は並びを変えるので、複製で求める
    let median = median_in_place(&mut raw_values.clone());

    let mut st_out = SelectionStats {
        count,
        min: min_v,
        max: max_v,
        avg,
        median,
        std_dev,
        rms,
        period,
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

/// 平均値 mean を上向きにまたぐ間隔の平均（秒。ts は ms）。雑音で何度も数えないよう、
/// 標準偏差の 1 割だけ下へ戻るまでは次のまたぎを数えない。またぎが 2 回未満なら None
pub fn crossing_period(ts: &[f64], vals: &[f64], mean: f64, std_dev: f64) -> Option<f64> {
    let low = mean - 0.1 * std_dev;
    let mut armed = false;
    let (mut first, mut last, mut n) = (0.0, 0.0, 0usize);
    for i in 1..ts.len().min(vals.len()) {
        let (a, b) = (vals[i - 1], vals[i]);
        if a < low {
            armed = true;
        }
        if armed && a < mean && b >= mean {
            // またいだ時刻を前後の点から直線で補う
            let t = ts[i - 1] + (ts[i] - ts[i - 1]) * (mean - a) / (b - a);
            if n == 0 {
                first = t;
            }
            last = t;
            n += 1;
            armed = false;
        }
    }
    (n >= 2 && last > first).then(|| (last - first) / (n - 1) as f64 / 1000.0)
}

/// 実効値・ピーク間・周波数・周期の行（統計と区間の列で使う）。sep は項目名と値の区切り
fn wave_lines(st: &SelectionStats, sep: &str, indent: &str) -> String {
    let rows = is_row_ts(st.start_time_ms);
    let mut m = String::new();
    m += &tr!(
        format!("{indent}実効値(RMS){sep}{}\r\n", f4(st.rms)),
        format!("{indent}RMS{sep}{}\r\n", f4(st.rms))
    );
    m += &tr!(
        format!("{indent}ピーク間{sep}{}\r\n", f4(st.max - st.min)),
        format!("{indent}Peak-to-peak{sep}{}\r\n", f4(st.max - st.min))
    );
    match st.period {
        Some(p) => {
            let (fu, pu) = if rows {
                (tr!("回/行", "cycles/row"), tr!("行", "rows"))
            } else {
                ("Hz", tr!("秒", "s"))
            };
            m += &tr!(
                format!("{indent}周波数{sep}{} {fu}\r\n", g6(1.0 / p)),
                format!("{indent}Frequency{sep}{} {fu}\r\n", g6(1.0 / p))
            );
            m += &tr!(
                format!("{indent}周期{sep}{} {pu}\r\n\r\n", g6(p)),
                format!("{indent}Period{sep}{} {pu}\r\n\r\n", g6(p))
            );
        }
        None => {
            m += &tr!(
                format!(
                    "{indent}周波数・周期{sep}平均値をまたぐ回数が足りず求められません\r\n\r\n"
                ),
                format!(
                    "{indent}Frequency / period{sep}not found (too few crossings of the mean)\r\n\r\n"
                )
            );
        }
    }
    m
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
    m += tr!("選択範囲の統計情報\r\n", "Statistics of the selection\r\n");
    m += &tr!(
        format!("開始点：{}\r\n", format_timestamp_ms(st.start_time_ms)),
        format!("Start: {}\r\n", format_timestamp_ms(st.start_time_ms))
    );
    m += &tr!(
        format!("終了点：{}\r\n\r\n", format_timestamp_ms(st.end_time_ms)),
        format!("End: {}\r\n\r\n", format_timestamp_ms(st.end_time_ms))
    );
    m += &tr!(
        format!("[グラフ{graph_no}] {column} (データ数={})\r\n", st.count),
        format!("[Graph {graph_no}] {column} (count={})\r\n", st.count)
    );
    m += &tr!(
        format!("  最大値: {}\r\n", f4(st.max)),
        format!("  Max: {}\r\n", f4(st.max))
    );
    m += &tr!(
        format!("  最小値: {}\r\n", f4(st.min)),
        format!("  Min: {}\r\n", f4(st.min))
    );
    m += &tr!(
        format!("  平均値: {}\r\n", f4(st.avg)),
        format!("  Mean: {}\r\n", f4(st.avg))
    );
    m += &tr!(
        format!("  中央値: {}\r\n", f4(st.median)),
        format!("  Median: {}\r\n", f4(st.median))
    );
    m += &tr!(
        format!("  標準偏差: {}\r\n", f4(st.std_dev)),
        format!("  Std dev: {}\r\n", f4(st.std_dev))
    );
    m += &wave_lines(st, ": ", "  ");
    if st.has_change() {
        m += tr!("変化量（開始点→終了点）\r\n", "Change (start to end)\r\n");
        m += &tr!(
            format!("  開始点: {}\r\n", f4(st.start_value)),
            format!("  Start value: {}\r\n", f4(st.start_value))
        );
        m += &tr!(
            format!("  終了点: {}\r\n", f4(st.end_value)),
            format!("  End value: {}\r\n", f4(st.end_value))
        );
        m += &tr!(
            format!("  変化量: {}\r\n", f4(st.change)),
            format!("  Change: {}\r\n", f4(st.change))
        );
        let e = st.elapsed_seconds;
        if e > 1e-9 && is_row_ts(st.start_time_ms) {
            m += &tr!(
                format!("  経過行数: {} 行\r\n", g6(e)),
                format!("  Elapsed rows: {}\r\n", g6(e))
            );
            m += &tr!(
                format!("  1行当たり変化量: {}\r\n\r\n", g6(st.change / e)),
                format!("  Change per row: {}\r\n\r\n", g6(st.change / e))
            );
        } else if e > 1e-9 {
            m += &tr!(
                format!(
                    "  経過時間: {} 秒 ({} 分 / {} 時)\r\n",
                    f4(e),
                    f4(e / 60.0),
                    f4(e / 3600.0)
                ),
                format!(
                    "  Elapsed time: {} s ({} min / {} h)\r\n",
                    f4(e),
                    f4(e / 60.0),
                    f4(e / 3600.0)
                )
            );
            m += tr!("  時間当たり変化量:\r\n", "  Change per unit time:\r\n");
            m += &tr!(
                format!("    {} /秒\r\n", g6(st.change / e)),
                format!("    {} /s\r\n", g6(st.change / e))
            );
            m += &tr!(
                format!("    {} /分\r\n", g6(st.change / e * 60.0)),
                format!("    {} /min\r\n", g6(st.change / e * 60.0))
            );
            m += &tr!(
                format!("    {} /時\r\n\r\n", g6(st.change / e * 3600.0)),
                format!("    {} /h\r\n\r\n", g6(st.change / e * 3600.0))
            );
        } else {
            m += tr!(
                "  経過時間: 0秒のため時間当たり変化量は計算できません\r\n\r\n",
                "  Elapsed time is 0 s, so the change per unit time cannot be calculated\r\n\r\n"
            );
        }
    } else {
        m += tr!(
            "変化量: データ点が2点未満のため計算できません\r\n\r\n",
            "Change: cannot be calculated with fewer than 2 data points\r\n\r\n"
        );
    }
    if st.has_regression {
        let x_unit = if is_row_ts(st.start_time_ms) {
            tr!("行数", "rows")
        } else {
            tr!("秒", "seconds")
        };
        m += &tr!(
            format!("近似直線（x=選択範囲内の最初のデータ点からの経過{x_unit}）\r\n"),
            format!(
                "Linear fit (x = {x_unit} elapsed from the first data point in the selection)\r\n"
            )
        );
        m += &format!("  y = {} x + {}\r\n", g6(st.slope), g6(st.intercept));
        m += &tr!(
            format!("  傾き: {}\r\n", g6(st.slope)),
            format!("  Slope: {}\r\n", g6(st.slope))
        );
        m += &tr!(
            format!("  切片: {}\r\n", g6(st.intercept)),
            format!("  Intercept: {}\r\n", g6(st.intercept))
        );
        m += &format!("  R^2: {}\r\n\r\n", f4(st.r_squared));
        m += tr!(
            "近似直線による変化量（全データの傾向から算出）\r\n",
            "Change by linear fit (from the trend of all data)\r\n"
        );
        m += &tr!(
            format!("  変化量: {}\r\n", f4(st.slope * st.elapsed_seconds)),
            format!("  Change: {}\r\n", f4(st.slope * st.elapsed_seconds))
        );
        if is_row_ts(st.start_time_ms) {
            m += &tr!(
                format!("  1行当たり変化量: {}\r\n", g6(st.slope)),
                format!("  Change per row: {}\r\n", g6(st.slope))
            );
        } else {
            m += tr!("  時間当たり変化量:\r\n", "  Change per unit time:\r\n");
            m += &tr!(
                format!("    {} /秒\r\n", g6(st.slope)),
                format!("    {} /s\r\n", g6(st.slope))
            );
            m += &tr!(
                format!("    {} /分\r\n", g6(st.slope * 60.0)),
                format!("    {} /min\r\n", g6(st.slope * 60.0))
            );
            m += &tr!(
                format!("    {} /時\r\n", g6(st.slope * 3600.0)),
                format!("    {} /h\r\n", g6(st.slope * 3600.0))
            );
        }
    } else {
        m += tr!(
            "近似直線: データ点が2点未満のため計算できません\r\n",
            "Linear fit: cannot be calculated with fewer than 2 data points\r\n"
        );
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
        tr!("行番号", "Row No.")
    } else {
        tr!("時刻", "Time")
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
    s += &tr!(
        format!(
            "グラフ{}\r\n{}\r\n(データ数={})\r\n\r\n",
            r.graph_idx + 1,
            r.column,
            st.count
        ),
        format!(
            "Graph {}\r\n{}\r\n(count={})\r\n\r\n",
            r.graph_idx + 1,
            r.column,
            st.count
        )
    );
    s += &tr!(
        format!(
            "期間：\r\n{}\r\n～{}\r\n\r\n",
            format_timestamp_ms(st.start_time_ms),
            format_timestamp_ms(st.end_time_ms)
        ),
        format!(
            "Period:\r\n{}\r\n- {}\r\n\r\n",
            format_timestamp_ms(st.start_time_ms),
            format_timestamp_ms(st.end_time_ms)
        )
    );
    s += &tr!(
        format!("平均値：{}\r\n", f4(st.avg)),
        format!("Mean: {}\r\n", f4(st.avg))
    );
    s += &tr!(
        format!("最大値：{}\r\n", f4(st.max)),
        format!("Max: {}\r\n", f4(st.max))
    );
    s += &tr!(
        format!("最小値：{}\r\n", f4(st.min)),
        format!("Min: {}\r\n", f4(st.min))
    );
    s += &tr!(
        format!("中央値：{}\r\n", f4(st.median)),
        format!("Median: {}\r\n", f4(st.median))
    );
    s += &tr!(
        format!("標準偏差：{}\r\n", f4(st.std_dev)),
        format!("Std dev: {}\r\n", f4(st.std_dev))
    );
    s += &wave_lines(st, tr!("：", ": "), "");
    if st.has_change() {
        s += tr!("変化量(開始→終了)\r\n", "Change (start to end)\r\n");
        s += &tr!(
            format!("開始点：{}\r\n", f4(st.start_value)),
            format!("Start: {}\r\n", f4(st.start_value))
        );
        s += &tr!(
            format!("終了点：{}\r\n", f4(st.end_value)),
            format!("End: {}\r\n", f4(st.end_value))
        );
        s += &tr!(
            format!("変化量：{}\r\n", f4(st.change)),
            format!("Change: {}\r\n", f4(st.change))
        );
        let e = st.elapsed_seconds;
        if e > 1e-9 && is_row_ts(st.start_time_ms) {
            s += &tr!(
                format!(
                    "経過行数：{}行\r\n1行当たり変化量：\r\n{}\r\n\r\n",
                    g6(e),
                    g6(st.change / e)
                ),
                format!(
                    "Elapsed rows: {}\r\nChange per row:\r\n{}\r\n\r\n",
                    g6(e),
                    g6(st.change / e)
                )
            );
        } else if e > 1e-9 {
            s += &tr!(
                format!(
                    "経過時間：\r\n{}秒\r\n({}分/{}時)\r\n",
                    f4(e),
                    f4(e / 60.0),
                    f4(e / 3600.0)
                ),
                format!(
                    "Elapsed time:\r\n{} s\r\n({} min / {} h)\r\n",
                    f4(e),
                    f4(e / 60.0),
                    f4(e / 3600.0)
                )
            );
            s += &tr!(
                format!(
                    "時間当たり変化量：\r\n{} /秒\r\n{} /分\r\n{} /時\r\n\r\n",
                    g6(st.change / e),
                    g6(st.change / e * 60.0),
                    g6(st.change / e * 3600.0)
                ),
                format!(
                    "Change per unit time:\r\n{} /s\r\n{} /min\r\n{} /h\r\n\r\n",
                    g6(st.change / e),
                    g6(st.change / e * 60.0),
                    g6(st.change / e * 3600.0)
                )
            );
        } else {
            s += tr!(
                "経過0秒のため\r\n時間当たり変化量は\r\n計算できません\r\n\r\n",
                "Elapsed time is 0 s,\r\nso the change per\r\nunit time cannot\r\nbe calculated\r\n\r\n"
            );
        }
    } else {
        s += tr!(
            "変化量：\r\nデータ点が2点未満のため\r\n計算できません\r\n\r\n",
            "Change:\r\nfewer than 2 data\r\npoints, cannot\r\nbe calculated\r\n\r\n"
        );
    }
    if st.has_regression {
        s += tr!("近似直線\r\n", "Linear fit\r\n");
        s += &tr!(
            format!("傾き：{}\r\n", g6(st.slope)),
            format!("Slope: {}\r\n", g6(st.slope))
        );
        s += &tr!(
            format!("切片：{}\r\n", g6(st.intercept)),
            format!("Intercept: {}\r\n", g6(st.intercept))
        );
        s += &tr!(
            format!("R^2：{}\r\n\r\n", f4(st.r_squared)),
            format!("R^2: {}\r\n\r\n", f4(st.r_squared))
        );
        s += &tr!(
            format!(
                "近似直線による\r\n変化量：{}\r\n",
                f4(st.slope * st.elapsed_seconds)
            ),
            format!(
                "Change by\r\nlinear fit: {}\r\n",
                f4(st.slope * st.elapsed_seconds)
            )
        );
        if is_row_ts(st.start_time_ms) {
            s += &tr!(
                format!("{} /行\r\n", g6(st.slope)),
                format!("{} /row\r\n", g6(st.slope))
            );
        } else {
            s += &tr!(
                format!(
                    "{} /秒\r\n{} /分\r\n{} /時\r\n",
                    g6(st.slope),
                    g6(st.slope * 60.0),
                    g6(st.slope * 3600.0)
                ),
                format!(
                    "{} /s\r\n{} /min\r\n{} /h\r\n",
                    g6(st.slope),
                    g6(st.slope * 60.0),
                    g6(st.slope * 3600.0)
                )
            );
        }
    } else {
        s += tr!(
            "近似直線：\r\nデータ点が2点未満のため\r\n計算できません\r\n",
            "Linear fit:\r\nfewer than 2 data\r\npoints, cannot\r\nbe calculated\r\n"
        );
    }
    s
}

/// 比較ダイアログの「比較統計」列（B − A）
pub fn build_comparison_text(a: &RegionSnapshot, b: &RegionSnapshot) -> String {
    let (sa, sb) = (&a.stats, &b.stats);
    let mut c = String::new();
    c += tr!(
        "比較統計\r\n(B − A)\r\n\r\n",
        "Comparison\r\n(B − A)\r\n\r\n"
    );
    let avg_diff = sb.avg - sa.avg;
    c += &tr!(
        format!("平均値の差分：\r\n{}\r\n", f4(avg_diff)),
        format!("Mean difference:\r\n{}\r\n", f4(avg_diff))
    );
    if sa.avg.abs() > 1e-9 {
        c += &tr!(
            format!(
                "平均値の変化率：\r\n{}%\r\n\r\n",
                fmt_f(avg_diff / sa.avg * 100.0, 2)
            ),
            format!(
                "Mean change rate:\r\n{}%\r\n\r\n",
                fmt_f(avg_diff / sa.avg * 100.0, 2)
            )
        );
    } else {
        c += tr!(
            "平均値の変化率：\r\nAが0近傍のため計算不可\r\n\r\n",
            "Mean change rate:\r\nnot computable\r\n(A is near 0)\r\n\r\n"
        );
    }
    c += &tr!(
        format!("最大値の差分：\r\n{}\r\n\r\n", f4(sb.max - sa.max)),
        format!("Max difference:\r\n{}\r\n\r\n", f4(sb.max - sa.max))
    );
    c += &tr!(
        format!("最小値の差分：\r\n{}\r\n\r\n", f4(sb.min - sa.min)),
        format!("Min difference:\r\n{}\r\n\r\n", f4(sb.min - sa.min))
    );
    c += &tr!(
        format!("中央値の差分：\r\n{}\r\n\r\n", f4(sb.median - sa.median)),
        format!(
            "Median difference:\r\n{}\r\n\r\n",
            f4(sb.median - sa.median)
        )
    );
    c += &tr!(
        format!(
            "標準偏差の差分：\r\n{}\r\n\r\n",
            f4(sb.std_dev - sa.std_dev)
        ),
        format!(
            "Std dev difference:\r\n{}\r\n\r\n",
            f4(sb.std_dev - sa.std_dev)
        )
    );
    c += &tr!(
        format!("実効値の差分：\r\n{}\r\n\r\n", f4(sb.rms - sa.rms)),
        format!("RMS difference:\r\n{}\r\n\r\n", f4(sb.rms - sa.rms))
    );
    if sa.has_change() && sb.has_change() {
        let d = sb.change - sa.change;
        c += &tr!(
            format!("変化量の差分：\r\n{}\r\n", f4(d)),
            format!("Difference in change:\r\n{}\r\n", f4(d))
        );
        if sa.change.abs() > 1e-9 {
            c += &tr!(
                format!(
                    "変化量の変化率：\r\n{}%\r\n\r\n",
                    fmt_f(d / sa.change.abs() * 100.0, 2)
                ),
                format!(
                    "Change rate of change:\r\n{}%\r\n\r\n",
                    fmt_f(d / sa.change.abs() * 100.0, 2)
                )
            );
        } else {
            c += tr!(
                "変化量の変化率：\r\nAが0近傍のため計算不可\r\n\r\n",
                "Change rate of change:\r\nnot computable\r\n(A is near 0)\r\n\r\n"
            );
        }
    } else {
        c += tr!(
            "変化量の差分：\r\nA/Bいずれかがデータ2点未満\r\nのため計算不可\r\n\r\n",
            "Difference in change:\r\nnot computable\r\n(A or B has fewer\r\nthan 2 points)\r\n\r\n"
        );
    }
    if sa.has_regression && sb.has_regression {
        c += &tr!(
            format!(
                "近似直線の傾きの差分：\r\n{}\r\n\r\n",
                g6(sb.slope - sa.slope)
            ),
            format!("Slope difference:\r\n{}\r\n\r\n", g6(sb.slope - sa.slope))
        );
        c += &tr!(
            format!("R^2の差分：\r\n{}\r\n", f4(sb.r_squared - sa.r_squared)),
            format!("R^2 difference:\r\n{}\r\n", f4(sb.r_squared - sa.r_squared))
        );
    } else {
        c += tr!(
            "近似直線の差分：\r\nA/Bいずれかがデータ2点未満\r\nのため計算不可\r\n",
            "Linear fit difference:\r\nnot computable\r\n(A or B has fewer\r\nthan 2 points)\r\n"
        );
    }
    c
}

/// 条件を満たした区間（ts と同じ単位）
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Event {
    pub start: f64,
    pub end: f64,
    /// 区間の中でいちばん条件から遠い値（「より大きい」なら最大値）
    pub peak: f64,
}

/// 条件 hit を満たす点が続く区間ごとに f(最初の点の番号, 最後に満たした点の番号, 終わりの時刻) を呼ぶ。
/// 終わりは条件を外れた最初の点（値がない・最後まで外れないなら最後に満たした点）。f が偽を返したら止める
fn for_each_run(
    ts: &[f64],
    vals: &[f64],
    hit: impl Fn(f64) -> bool,
    mut f: impl FnMut(usize, usize, f64) -> bool,
) {
    let mut open: Option<usize> = None;
    for (i, (&t, &v)) in ts.iter().zip(vals).enumerate() {
        if hit(v) {
            open.get_or_insert(i);
        } else if let Some(s) = open.take() {
            let end = if v.is_finite() { t } else { ts[i - 1] };
            if !f(s, i - 1, end) {
                return;
            }
        }
    }
    if let Some(s) = open {
        let last = ts.len().min(vals.len()) - 1;
        f(s, last, ts[last]);
    }
}

/// 値が level より大きい（above が偽なら小さい）区間を探す。長さが min_len 未満の区間は除き、
/// 多くても limit 件まで。区間の終わりは、条件を外れた最初の点（値がなければ最後に満たした点）。
/// 長さ 0 の区間（1 点だけ）は min_len が 0 のときだけ残す
pub fn find_events(
    ts: &[f64],
    vals: &[f64],
    above: bool,
    level: f64,
    min_len: f64,
    limit: usize,
) -> Vec<Event> {
    let hit = |v: f64| v.is_finite() && if above { v > level } else { v < level };
    let farther = |a: f64, b: f64| if above { a.max(b) } else { a.min(b) };
    let mut out = Vec::new();
    for_each_run(ts, vals, hit, |s, e, end| {
        if end - ts[s] >= min_len {
            let peak = vals[s..=e]
                .iter()
                .copied()
                .reduce(farther)
                .unwrap_or(f64::NAN);
            out.push(Event {
                start: ts[s],
                end,
                peak,
            });
        }
        out.len() < limit
    });
    out
}

/// しきい値を超えた区間の数と、超えていた時間の合計（ts と同じ単位）。
/// 区間は、超えた最初の点から、範囲内に戻った最初の点まで（最後まで戻らなければ最後の点まで）。
/// 値のない点（NaN）では区間を切る
pub fn breach_runs(
    ts: &[f64],
    vals: &[f64],
    upper: Option<f64>,
    lower: Option<f64>,
) -> (usize, f64) {
    let out =
        |v: f64| v.is_finite() && (upper.is_some_and(|u| v > u) || lower.is_some_and(|l| v < l));
    let (mut count, mut total) = (0, 0.0);
    for_each_run(ts, vals, out, |s, _, end| {
        count += 1;
        total += end - ts[s];
        true
    });
    (count, total)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crossing_period_of_a_noisy_sine() {
        // 周期 2 秒の正弦波に小さな揺れ（平均値の近くで何度もまたいでも 1 回と数える）
        let ts: Vec<f64> = (0..1000).map(|i| i as f64 * 10.0).collect();
        let v: Vec<f64> = ts
            .iter()
            .enumerate()
            .map(|(i, t)| {
                (t / 2000.0 * std::f64::consts::TAU).sin() + if i % 2 == 0 { 0.02 } else { -0.02 }
            })
            .collect();
        let p = crossing_period(&ts, &v, 0.0, 0.7).unwrap();
        assert!((p - 2.0).abs() < 0.01, "{p}");
        assert_eq!(crossing_period(&ts[..100], &v[..100], 0.0, 0.7), None);
    }

    #[test]
    fn events_above_and_below_a_level() {
        let ts = [0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0];
        let v = [0.0, 5.0, 7.0, 0.0, 6.0, f64::NAN, 9.0, 9.5];
        let e = find_events(&ts, &v, true, 4.0, 0.0, 100);
        assert_eq!(
            e,
            vec![
                Event {
                    start: 1.0,
                    end: 3.0,
                    peak: 7.0
                },
                Event {
                    start: 4.0,
                    end: 4.0,
                    peak: 6.0
                },
                Event {
                    start: 6.0,
                    end: 7.0,
                    peak: 9.5
                },
            ]
        );
        // 短い区間を除く・件数の上限
        let e = find_events(&ts, &v, true, 4.0, 1.5, 100);
        assert_eq!(e.len(), 1);
        assert_eq!(find_events(&ts, &v, true, 4.0, 0.0, 2).len(), 2);
        // より小さい
        let e = find_events(&ts, &v, false, 1.0, 0.0, 100);
        assert_eq!(
            e[0],
            Event {
                start: 0.0,
                end: 1.0,
                peak: 0.0
            }
        );
        assert_eq!(
            e[1],
            Event {
                start: 3.0,
                end: 4.0,
                peak: 0.0
            }
        );
    }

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
        let st =
            calculate_selection_stats(&d, 0, plot, sel, 0.0, 10000.0, 0.0, 10.0, |v| v).unwrap();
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
        assert!(
            calculate_selection_stats(&d, 0, plot, sel2, 0.0, 10000.0, 0.0, 10.0, |v| v).is_none()
        );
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
            let got = calculate_selection_stats(&d, 0, plot, sel, t_min, t_max, 0.0, 10.0, |v| v)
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
        let st = calculate_selection_stats(&d, 0, r, r, 0.0, 99_000.0, lo, hi, |v| v).unwrap();
        assert!((st.slope - 0.001).abs() < 1e-6, "{}", st.slope);
        assert!((st.r_squared - 1.0).abs() < 1e-6, "{}", st.r_squared);
    }

    #[test]
    fn breach_runs_counts_spans_and_their_length() {
        let ts = [0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0];
        let v = [0.0, 5.0, 6.0, 0.0, f64::NAN, -5.0, 0.0, 9.0];
        // 上 4・下 -4：1〜3（2）、5〜6（1）、7〜7（0）の 3 区間
        assert_eq!(breach_runs(&ts, &v, Some(4.0), Some(-4.0)), (3, 3.0));
        // 上だけ
        assert_eq!(breach_runs(&ts, &v, Some(4.0), None), (2, 2.0));
        // しきい値ちょうどは超えていない。NaN は区間を切る
        let v2 = [4.0, 5.0, f64::NAN, 5.0, 4.0, 0.0, 0.0, 0.0];
        assert_eq!(breach_runs(&ts, &v2, Some(4.0), None), (2, 1.0));
        assert_eq!(breach_runs(&ts, &v2, None, None), (0, 0.0));
    }
}
