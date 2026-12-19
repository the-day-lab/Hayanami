//! グラフの描画
//!
//! 座標は 整数（論理ピクセル＝egui のポイント）で計算し、1px の線は
//! ピクセルの中心（+0.5）に引いてにじまないようにする。

use super::state::{
    DisplaySettings, GRID_AUTO, GraphState, Mark, OverlayMode, Source, Trend, XAXIS_AUTO,
    file_label, graph_line_color, grid_divs, overlay_line_color, used_columns,
};
use super::theme;
use egui::{Align2, Color32, FontId, Painter, Pos2, Rect, Shape, Stroke, pos2, vec2};
use hayanami::core::data::{BLOCK_ROWS, Block, LogData};
use hayanami::core::numfmt::{determine_axis_decimals_for_ticks, fmt_g, format_axis_number_fixed};
use hayanami::core::ticks::{log_fracs, nice_ticks, place_ticks, time_ticks};
use hayanami::core::time::{format_timestamp_axis, format_timestamp_ms, is_row_ts};
use hayanami::tr;
use std::ops::Range;
use std::sync::{Arc, Weak};

// グラフの余白
/// 並べ替えのつまみと挿入位置の色
const COLOR_DROP: Color32 = Color32::from_rgb(0, 120, 215);
/// プロットの左右の余白の上限と下限
const GRAPH_SIDE_MAX: f32 = 70.0;
const GRAPH_SIDE_MIN: f32 = 48.0;
pub const GRAPH_MT: f32 = 20.0;
pub const GRAPH_MB: f32 = 30.0;
pub const GRAPH_ROW_MIN_PX: f32 = 24.0;
pub const GRAPH_BOUNDARY_HIT_PX: f32 = 4.0;

/// UI の文字（Yu Gothic UI 9pt 相当＝12px）
pub fn ui_font() -> FontId {
    FontId::proportional(12.0)
}

/// 1px の線をピクセル中心に置く
fn px(x: f32, y: f32) -> Pos2 {
    pos2(x + 0.5, y + 0.5)
}

/// 描画した図形をためる入れ物（キャッシュして毎フレーム使い回すため、直接 Painter に描かない）
pub struct Canvas<'a> {
    pub painter: &'a Painter,
    pub shapes: Vec<Shape>,
}

impl<'a> Canvas<'a> {
    pub fn new(painter: &'a Painter) -> Self {
        Self {
            painter,
            shapes: Vec::new(),
        }
    }

    pub fn fill(&mut self, r: Rect, c: Color32) {
        self.shapes.push(Shape::rect_filled(r, 0.0, c));
    }

    /// GDI の Rectangle と同じ枠（右下の端は含まない）
    pub fn frame(&mut self, r: Rect, c: Color32) {
        let (l, t, rr, b) = (r.left(), r.top(), r.right() - 1.0, r.bottom() - 1.0);
        self.shapes.push(Shape::closed_line(
            vec![px(l, t), px(rr, t), px(rr, b), px(l, b)],
            Stroke::new(1.0, c),
        ));
    }

    pub fn line(&mut self, a: (f32, f32), b: (f32, f32), w: f32, c: Color32) {
        self.shapes.push(Shape::line_segment(
            [px(a.0, a.1), px(b.0, b.1)],
            Stroke::new(w, c),
        ));
    }

    /// 点線（GDI の PS_DOT 相当）
    pub fn dotted(&mut self, a: (f32, f32), b: (f32, f32), c: Color32) {
        self.shapes.extend(Shape::dashed_line(
            &[px(a.0, a.1), px(b.0, b.1)],
            Stroke::new(1.0, c),
            2.0,
            2.0,
        ));
    }

    pub fn polyline(&mut self, pts: Vec<Pos2>, c: Color32) {
        if pts.len() >= 2 {
            self.shapes.push(Shape::line(pts, Stroke::new(1.0, c)));
        }
    }

    /// 文字を置く（anchor の位置に揃える）。戻り値は文字の外接矩形
    pub fn text(
        &mut self,
        pos: Pos2,
        anchor: Align2,
        text: &str,
        font: FontId,
        c: Color32,
    ) -> Rect {
        let galley = self.painter.layout_no_wrap(text.to_string(), font, c);
        let rect = anchor.anchor_size(pos, galley.size());
        self.shapes.push(Shape::galley(rect.min, galley, c));
        rect
    }

    /// 1 行で書いた時の文字の幅
    pub fn text_width(&self, text: &str, font: FontId) -> f32 {
        self.painter
            .layout_no_wrap(text.to_string(), font, Color32::BLACK)
            .size()
            .x
    }

    /// 矩形の中に揃えて置く（DrawText の DT_LEFT/RIGHT/CENTER × DT_TOP/VCENTER 相当）
    pub fn text_in(&mut self, r: Rect, align: Align2, text: &str, font: FontId, c: Color32) {
        let galley = self.painter.layout_no_wrap(text.to_string(), font, c);
        let size = galley.size();
        let x = match align.x() {
            egui::Align::Min => r.left(),
            egui::Align::Center => r.center().x - size.x / 2.0,
            egui::Align::Max => r.right() - size.x,
        };
        let y = match align.y() {
            egui::Align::Min => r.top(),
            egui::Align::Center => r.center().y - size.y / 2.0,
            egui::Align::Max => r.bottom() - size.y,
        };
        self.shapes
            .push(Shape::galley(pos2(x.round(), y.round()), galley, c));
    }
}

// ------------------------------------------------------------
// グラフの並び（高さ配分）
// ------------------------------------------------------------

fn effective_ratio(graphs: &[GraphState], i: usize) -> f64 {
    if !graphs[i].is_frame(i) {
        return 0.0;
    }
    let r = graphs[i].height_ratio;
    if r > 0.0 { r } else { 1.0 }
}

/// 表示している列の数
pub fn column_count(graphs: &[GraphState], count: usize) -> usize {
    used_columns(&graphs[..count.min(graphs.len())])
        .len()
        .max(1)
}

/// グラフ gi が左から何番目の列にあるか
pub fn column_of(graphs: &[GraphState], count: usize, gi: usize) -> usize {
    if gi == 0 {
        return 0;
    }
    used_columns(&graphs[..count.min(graphs.len())])
        .iter()
        .filter(|&&c| c < graphs[gi].column)
        .count()
}

/// 列 col の横の範囲 [left, right)（グラフ領域の左端からの相対）
pub fn column_x_range(area_w: f32, col: usize, ncols: usize) -> (f32, f32) {
    let ncols = ncols.max(1);
    let col = col.min(ncols - 1);
    let w = f64::from(area_w);
    let left = (w * col as f64 / ncols as f64).trunc() as f32;
    let right = if col + 1 == ncols {
        area_w
    } else {
        (w * (col + 1) as f64 / ncols as f64).trunc() as f32
    };
    (left, right)
}

/// 列 col の矩形（グラフ領域内）
pub fn column_rect(area: Rect, col: usize, graphs: &[GraphState], count: usize) -> Rect {
    let (l, r) = column_x_range(area.width(), col, column_count(graphs, count));
    Rect::from_min_max(
        pos2(area.left() + l, area.top()),
        pos2(area.left() + r, area.bottom()),
    )
}

/// 同じ列の中での高さ配分（gi と同じ列で表示中のグラフだけを数える）
fn column_ratios(
    graphs: &[GraphState],
    count: usize,
    gi: usize,
) -> impl Iterator<Item = usize> + '_ {
    let col = column_of(graphs, count, gi);
    (0..count).filter(move |&i| column_of(graphs, count, i) == col)
}

/// グラフ gi の縦の範囲 [top, bottom)（グラフ領域の上端からの相対。列の中だけで配分する）
pub fn row_y_range(area_h: f32, gi: usize, graphs: &[GraphState], count: usize) -> (f32, f32) {
    if count == 0 {
        return (0.0, area_h);
    }
    let gi = gi.min(count - 1);
    let total: f64 = column_ratios(graphs, count, gi)
        .map(|i| effective_ratio(graphs, i))
        .sum();
    let accum: f64 = column_ratios(graphs, count, gi)
        .filter(|&i| i < gi)
        .map(|i| effective_ratio(graphs, i))
        .sum();
    if total <= 0.0 {
        // 表示中のグラフがない列（隠れたグラフだけ）
        return (0.0, 0.0);
    }
    let r = effective_ratio(graphs, gi);
    let h = f64::from(area_h);
    let top = (h * accum / total).trunc() as f32;
    if r <= 0.0 {
        return (top, top);
    }
    let last_visible = accum + r >= total;
    let bottom = if last_visible {
        area_h
    } else {
        (h * (accum + r) / total).trunc() as f32
    };
    (top, bottom)
}

/// 横位置 x（画面座標）にある列。領域外なら端の列
pub fn column_at(area: Rect, x: f32, ncols: usize) -> usize {
    (0..ncols)
        .find(|&c| x < area.left() + column_x_range(area.width(), c, ncols).1)
        .unwrap_or(ncols.saturating_sub(1))
}

/// 左から col 番目の列にある、表示中のグラフ
pub fn visible_in_column(
    graphs: &[GraphState],
    count: usize,
    col: usize,
) -> impl Iterator<Item = usize> + '_ {
    (0..count).filter(move |&i| graphs[i].is_frame(i) && column_of(graphs, count, i) == col)
}

/// 位置 p（画面座標）にあるグラフの番号。領域外なら最も近い列の端のグラフ
pub fn graph_index_at(area: Rect, p: Pos2, graphs: &[GraphState], count: usize) -> usize {
    if count <= 1 {
        return 0;
    }
    let col = column_at(area, p.x, column_count(graphs, count));
    let rel_y = p.y - area.top();
    let mut last = 0;
    for gi in visible_in_column(graphs, count, col) {
        last = gi;
        let (_, bottom) = row_y_range(area.height(), gi, graphs, count);
        if rel_y < bottom {
            return gi;
        }
    }
    last
}

/// グラフ gi の行の矩形（グラフ領域内）
pub fn row_rect(area: Rect, gi: usize, graphs: &[GraphState], count: usize) -> Rect {
    let (t, b) = row_y_range(area.height(), gi, graphs, count);
    let ncols = column_count(graphs, count);
    let (l, r) = column_x_range(area.width(), column_of(graphs, count, gi), ncols);
    Rect::from_min_max(
        pos2(area.left() + l, area.top() + t),
        pos2(area.left() + r, area.top() + b),
    )
}

/// 時刻の目盛り 1 つの幅の見積もり（1 文字 7px と前後の空き）
fn axis_label_w(text: &str) -> f32 {
    text.len() as f32 * 7.0 + 8.0
}

/// 「自動」の時刻の目盛り 1 つ分の間隔の下限（px）
const TIME_TICK_SPACING: f32 = 48.0;

/// 時刻の目盛り（時刻, 文字）と、左下に 1 回だけ出す日付
type TimeLabels = (Vec<(f64, String)>, Option<String>);

/// 書式も本数も「自動」の日時の横軸。きりのいい時刻に、重ならない範囲でできるだけ置く。
/// 目盛りには時刻だけを書き、日付は分けて返す。1 分より細かい間隔では、分の変わり目と
/// 先頭を除いて秒だけ（`:30`）にする。2 つ置けないときは None
fn auto_time_labels(t_min: f64, t_max: f64, plot_w: f32) -> Option<TimeLabels> {
    const DAY_MS: i64 = 86_400_000;
    let ticks = |spacing: f32| {
        let min_ms = (t_max - t_min) * f64::from(spacing) / f64::from(plot_w);
        time_ticks(t_min, t_max, i32::MAX, min_ms)
    };
    let mut at = ticks(TIME_TICK_SPACING);
    if at.len() >= 2 && at[1] - at[0] < 1000.0 {
        // ミリ秒まで書くと文字が長いので、間隔を広げる
        at = ticks(axis_label_w("00:00:00.000"));
    }
    if at.len() < 2 {
        return None;
    }
    let step = at[1] - at[0];
    let date = |t: f64| format_timestamp_axis(t, "%#m/%#d");
    let labels = at
        .iter()
        .enumerate()
        .map(|(i, &t)| {
            let ms = t.round() as i64;
            let fmt = if step >= DAY_MS as f64 || ms.rem_euclid(DAY_MS) == 0 {
                "%#m/%#d"
            } else if step < 1000.0 {
                "%#H:%M:%S.%f"
            } else if ms.rem_euclid(60_000) == 0 {
                "%#H:%M"
            } else if i == 0 {
                "%#H:%M:%S"
            } else {
                ":%S"
            };
            (t, format_timestamp_axis(t, fmt))
        })
        .collect();
    Some((labels, (step < DAY_MS as f64).then(|| date(t_min))))
}

/// 「自動」の横軸。詳しい書式から順に、区切りが 2 つ以上入るものを選ぶ。
/// 戻り値は（書式, 区切りの数）。区切りが 0 なら中央に 1 つだけ出す。
/// 1 区切りが `ms_below` ミリ秒より短くなる時は、ミリ秒まで出す書式にする
fn auto_axis(
    t_min: f64,
    t_max: f64,
    plot_w: f32,
    max_divs: i32,
    ms_below: f64,
) -> (&'static str, i32) {
    const DAY_MS: f64 = 86_400_000.0;
    const TEN_MIN_MS: f64 = 600_000.0;
    let span = t_max - t_min;
    let candidates: &[&str] = if span >= DAY_MS {
        &["%#m/%#d %#H:%M", "%#m/%#d"]
    } else if span >= TEN_MIN_MS {
        &["%#m/%#d %#H:%M:%S", "%#H:%M:%S", "%#H:%M"]
    } else {
        &["%#m/%#d %#H:%M:%S", "%#H:%M:%S", "%M:%S"]
    };
    let fit = |f: &str| (plot_w / axis_label_w(&format_timestamp_axis(t_max, f))) as i32;
    let pick = |candidates: &[&'static str]| {
        let fmt = candidates
            .iter()
            .copied()
            .find(|f| fit(f) >= 2)
            .unwrap_or(candidates[candidates.len() - 1]);
        (fmt, fit(fmt).clamp(0, max_divs.max(0)))
    };
    let (fmt, divs) = pick(candidates);
    if divs > 0 && span < f64::from(divs) * ms_below {
        let (fmt, divs) = pick(&["%#m/%#d %#H:%M:%S.%f", "%#H:%M:%S.%f", "%M:%S.%f"]);
        // 1 区切りを 1ms より細かくしない（同じ時刻が並ばないようにする）
        return (fmt, divs.min(span as i32));
    }
    (fmt, divs)
}

/// 目盛りの本数が「自動」のときに空ける、区切りの最小の幅と高さ
const AUTO_X_SPACING: f32 = 80.0;
pub const AUTO_Y_SPACING: f32 = 40.0;

/// 目盛りの位置。「自動」できりのいい値が 2 つ以上入るときはその位置、それ以外は等分
fn tick_fracs(lines: usize, lo: f64, hi: f64, divs: i32) -> Vec<f64> {
    let nice = if lines == GRID_AUTO {
        nice_ticks(lo, hi, divs, 0.0)
    } else {
        Vec::new()
    };
    let (at, _) = place_ticks(nice, lo, hi, divs);
    at.into_iter().map(|(f, _)| f).collect()
}

/// 長さ `len` の軸で、位置 `frac` が何ピクセル目か
pub fn frac_px(len: i32, frac: f64) -> i32 {
    // 1e-6 は、等分した位置が計算誤差で 1px 手前にならないようにする
    (f64::from(len) * frac + 1e-6).floor() as i32
}

/// 時刻の書式で区別できる最小の間隔（ミリ秒）。同じ文字の目盛りが並ばないようにする
fn label_step_ms(fmt: &str) -> f64 {
    let has = |specs: &[&str]| specs.iter().any(|s| fmt.contains(s));
    if has(&["%f", "%#f"]) {
        1.0
    } else if has(&["%S", "%#S", "%X", "%c"]) {
        1000.0
    } else if has(&["%M", "%#M"]) {
        60_000.0
    } else if has(&["%H", "%#H", "%I", "%#I"]) {
        3_600_000.0
    } else {
        86_400_000.0
    }
}

/// 左右の余白。列が増えて行が狭いときは、目盛りの数字が入る幅まで詰める
fn side_margin(row_w: f32) -> f32 {
    (row_w * 0.2).clamp(GRAPH_SIDE_MIN, GRAPH_SIDE_MAX).trunc()
}

/// 行の矩形からプロット領域（余白を除く）
pub fn plot_rect(row: Rect) -> Rect {
    let side = side_margin(row.width());
    Rect::from_min_max(
        pos2(row.left() + side, row.top() + GRAPH_MT),
        pos2(row.right() - side, row.bottom() - GRAPH_MB),
    )
}

// ------------------------------------------------------------
// 描画に必要な状態のまとめ
// ------------------------------------------------------------

/// 差分(A-B)の値（A の各行の時刻で B の最近傍との差）
pub struct DiffValues {
    pub key: (CacheKey, CacheKey),
    pub values: Vec<f64>,
    pub min: f64,
    pub max: f64,
}

/// 移動平均（グラフごと）
pub struct MovAvgValues {
    pub key: (CacheKey, usize),
    pub values: Arc<Vec<f64>>,
}

/// どのデータのどの列から計算したか。弱参照を持つ間はそのアドレスが別のデータに使われないため、
/// データを消して読み直したあとに前の値を返すことがない
pub struct CacheKey(Weak<LogData>, usize);

impl CacheKey {
    fn new(data: &Arc<LogData>, col: usize) -> Self {
        Self(Arc::downgrade(data), col)
    }
    fn is(&self, data: &Arc<LogData>, col: usize) -> bool {
        std::ptr::eq(self.0.as_ptr(), Arc::as_ptr(data)) && self.1 == col
    }
}

/// 描画で使う計算結果のキャッシュ（ソース・列・区間が変わるまで使い回す）
#[derive(Default)]
pub struct DrawCaches {
    pub movavg: Vec<Option<MovAvgValues>>,
    pub diff: Option<DiffValues>,
}

/// 1 本の線の元（データと列）
type SeriesRef<'a> = (&'a Arc<LogData>, usize);

/// グラフ描画に必要な状態
pub struct DrawState<'a> {
    pub sources: &'a [Source],
    pub graphs: &'a [GraphState],
    pub graph_count: usize,
    pub settings: &'a DisplaySettings,
    pub outlier_sigma: f64,
    pub diff_enabled: bool,
    pub diff_a: usize,
    pub diff_b: usize,
    pub sync_time: bool,
    pub sync_timescale: bool,
    /// 文字の幅を測る画面
    pub ctx: &'a egui::Context,
    /// 間引いたデータ（グラフの番号ごと。None は元のデータを使う）
    pub thinned: &'a [Option<Arc<LogData>>],
}

impl DrawState<'_> {
    pub fn data_of(&self, gi: usize) -> Option<&Arc<LogData>> {
        if let Some(Some(d)) = self.thinned.get(gi) {
            return Some(d);
        }
        let si = self.graphs[gi].src?;
        self.sources.get(si)?.data.as_ref()
    }

    /// 有効な（ソースと列が揃った）グラフのデータと列
    pub fn data_col(&self, gi: usize) -> Option<(&Arc<LogData>, usize)> {
        let d = self.data_of(gi)?;
        let c = self.graphs[gi].col?;
        // 間引いた写しがまだ今の列に合っていない（値のない列）ときは、元のデータを使う
        if c < d.column_count() && d.cols[c].len() == d.count() {
            return Some((d, c));
        }
        let d = self.sources.get(self.graphs[gi].src?)?.data.as_ref()?;
        (c < d.column_count()).then_some((d, c))
    }

    /// グラフ gi の線の列の単位
    pub fn unit_of(&self, gi: usize) -> Option<&str> {
        let s = self.sources.get(self.graphs[gi].src?)?;
        let name = s.data.as_ref()?.names.get(self.graphs[gi].col?)?;
        s.unit(name)
    }

    /// グラフ gi に描いている（ソース番号, 列番号）。自分の列、重ねた列の順
    pub fn drawn_columns(&self, gi: usize) -> Vec<(usize, usize)> {
        std::iter::once(gi)
            .chain(self.overlays_on(gi))
            .filter(|&i| self.data_col(i).is_some())
            .filter_map(|i| Some((self.graphs[i].src?, self.graphs[i].col?)))
            .collect()
    }

    /// 重ね表示に関係しているグラフは、時刻の横軸で描く（XY 表示にできない）
    pub fn xy_allowed(&self, gi: usize) -> bool {
        self.overlay_target(gi).is_none() && self.overlays_on(gi).next().is_none()
    }

    /// XY 表示のグラフのデータ・横軸の列・縦軸の列
    pub fn xy(&self, gi: usize) -> Option<(&Arc<LogData>, usize, usize)> {
        let (d, y) = self.data_col(gi)?;
        let x = self.graphs[gi]
            .x_col
            .filter(|&x| x < d.column_count() && d.cols[x].len() == d.count())?;
        self.xy_allowed(gi).then_some((d, x, y))
    }

    /// グラフ gi の横軸の基準になるデータ。自分の列がないときは、重ねた線を先に見る
    pub fn axis_data(&self, gi: usize) -> Option<&Arc<LogData>> {
        self.data_col(gi)
            .or_else(|| self.data_col(self.first_overlaid(gi)?))
            .map(|(d, _)| d)
            .or_else(|| self.data_of(gi))
    }

    /// 表示範囲（未設定なら横軸の基準になるデータの先頭〜末尾）
    pub fn range_with_fallback(&self, gi: usize) -> Option<(f64, f64)> {
        let g = &self.graphs[gi];
        if g.view_max > g.view_min {
            return Some((g.view_min, g.view_max));
        }
        self.axis_data(gi)?.time_span()
    }

    /// 重ね先 ti のグループの重複スケール（重ね先のグラフが持つ）
    fn overlay_mode(&self, ti: usize) -> OverlayMode {
        self.graphs[ti].overlay_mode
    }

    /// グラフ gi が重ねている先
    fn overlay_target(&self, gi: usize) -> Option<usize> {
        let g = &self.graphs[gi];
        (g.overlay && g.overlay_to != gi && g.overlay_to < self.graph_count).then_some(g.overlay_to)
    }

    /// 描画・出力で使うグラフ gi の表示範囲
    ///
    /// 非表示にして重ねたグラフは直接操作できないので、重ね先のズーム・パンに合わせる。
    /// 日時同期中は同じ日時、時間スケール同期中は同じ幅、それ以外はデータ内の同じ割合の区間
    pub fn effective_range(&self, gi: usize) -> Option<(f64, f64)> {
        let hidden_on = self
            .overlay_target(gi)
            .filter(|_| !self.graphs[gi].is_frame(gi));
        let Some(to) = hidden_on else {
            return self.range_with_fallback(gi);
        };
        let full = |i: usize| {
            let d = self.axis_data(i)?;
            let (a, b) = d.time_span()?;
            Some((a, b, d.is_row_axis()))
        };
        let (Some((a, b, rows)), Some((ta, tb, target_rows))) = (full(gi), full(to)) else {
            return self.range_with_fallback(gi);
        };
        let target = &self.graphs[to];
        let (min, max) = (target.view_min, target.view_max);
        if max <= min {
            return Some((a, b));
        }
        Some(if self.sync_time && rows == target_rows {
            (min, max)
        } else if self.sync_timescale {
            (a + (min - ta), a + (min - ta) + (max - min))
        } else {
            let k = (b - a) / (tb - ta);
            (a + (min - ta) * k, a + (max - ta) * k)
        })
    }

    /// グラフ gi の画面の横軸の範囲。自分の列がないときは、重ねた線に合わせる
    pub fn axis_range(&self, gi: usize) -> Option<(f64, f64)> {
        match (self.data_col(gi), self.first_overlaid(gi)) {
            (None, Some(oi)) => self.effective_range(oi),
            _ => self.effective_range(gi),
        }
    }

    /// 差分(A-B)を描くときの (A, B)。描くのはグラフ 1 だけ
    fn diff_pair(&self) -> Option<(SeriesRef<'_>, SeriesRef<'_>)> {
        let ok = self.diff_enabled
            && self.diff_a < self.graph_count
            && self.diff_b < self.graph_count
            && self.data_col(0).is_some();
        if !ok {
            return None;
        }
        Some((self.data_col(self.diff_a)?, self.data_col(self.diff_b)?))
    }

    /// 重ねた線の右軸と差分の右軸が両方出るときは、右に目盛りの列をもう 1 つ取る
    fn needs_diff_column(&self) -> bool {
        self.overlay_mode(0) != OverlayMode::Absolute
            && self.diff_pair().is_some()
            && self.overlays_on(0).any(|oi| self.data_col(oi).is_some())
    }

    /// グラフ gi の行の矩形からプロット領域。目盛りの列が増えるときは、横位置の対応がずれないように
    /// すべてのグラフを同じだけ詰める。見出しが 2 段以上のグラフは、増えた段の分だけ上を下げる
    pub fn plot_of(&self, gi: usize, row: Rect) -> Rect {
        let mut r = plot_rect(row);
        if self.needs_diff_column() {
            r.max.x -= side_margin(row.width());
        }
        // 見出しが 1 項目以下（重ねた線も差分もない）なら 1 段なので、項目を組み立てない
        // （1 フレームにグラフごと何度も呼ぶため）
        let many = self.overlays_on(gi).next().is_some() || (gi == 0 && self.diff_pair().is_some());
        if many {
            let (_, _, lines) = self.legend_layout(gi, row.height(), r.width());
            r.min.y += LEGEND_ROW_H * lines.len().saturating_sub(1) as f32;
        }
        r
    }

    /// マウスが重ねた線の見出しの上にあり、省略されている項目があるときは、線ごとの全文
    /// （1 行に 1 本）。全部読めるときは、隠さないように何も出さない
    pub fn legend_tip(&self, area: Rect, mouse: Pos2) -> Option<Tip> {
        let gi = graph_index_at(area, mouse, self.graphs, self.graph_count);
        let row = row_rect(area, gi, self.graphs, self.graph_count);
        let plot = self.plot_of(gi, row);
        if !legend_area(row, plot).contains(mouse) {
            return None;
        }
        let plot_w = plot.width();
        let (entries, widths, lines) = self.legend_layout(gi, row.height(), plot_w);
        if entries.is_empty() {
            return None;
        }
        let shortened = lines
            .into_iter()
            .any(|r| row_width(&widths[r]) > plot_w - 2.0 * LEGEND_PAD);
        shortened.then(|| Tip {
            head: Vec::new(),
            rows: entries
                .iter()
                .map(|e| TipRow {
                    color: Some(e.color),
                    label: e.tip_text(),
                    value: String::new(),
                })
                .collect(),
        })
    }

    /// 見出しの、重ねたグラフの項目の上にあれば、そのグラフの番号（つまんで分けられる）
    pub fn legend_hit(&self, area: Rect, mouse: Pos2) -> Option<usize> {
        self.legend_entry_at(area, mouse, |e| e.graph)
    }

    /// 見出しの線の項目の上にあれば、その線のグラフ番号（右クリックで外す）
    pub fn legend_line_at(&self, area: Rect, mouse: Pos2) -> Option<usize> {
        self.legend_entry_at(area, mouse, |e| e.line)
    }

    /// 見出しの mouse の位置の項目から pick で取り出した値
    fn legend_entry_at(
        &self,
        area: Rect,
        mouse: Pos2,
        pick: impl Fn(&LegendEntry) -> Option<usize>,
    ) -> Option<usize> {
        let gi = graph_index_at(area, mouse, self.graphs, self.graph_count);
        let row = row_rect(area, gi, self.graphs, self.graph_count);
        let plot = self.plot_of(gi, row);
        let lr = legend_area(row, plot);
        if !lr.contains(mouse) {
            return None;
        }
        let (entries, widths, lines) = self.legend_layout(gi, row.height(), plot.width());
        let line_h = lr.height() / lines.len().max(1) as f32;
        let range = lines.get(((mouse.y - lr.top()) / line_h) as usize)?.clone();
        let x = mouse.x - lr.left();
        legend_slots(lr.width(), &widths[range.clone()])
            .into_iter()
            .zip(&entries[range])
            .find(|&((left, w), _)| (left..left + w).contains(&x))
            .and_then(|(_, e)| pick(e))
    }

    /// 見出しの項目ごとの幅（色の印を含む）
    fn legend_widths(&self, entries: &[LegendEntry]) -> Vec<f32> {
        entries
            .iter()
            .map(|e| {
                let text = self.ctx.fonts_mut(|f| {
                    f.layout_no_wrap(e.label.clone(), ui_font(), Color32::BLACK)
                        .size()
                        .x
                });
                LEGEND_MARK + LEGEND_MARK_GAP + text
            })
            .collect()
    }

    /// 見出しの項目と、その幅、行分け。描画欄が低くなりすぎるグラフは段を増やさない
    fn legend_layout(
        &self,
        gi: usize,
        row_h: f32,
        plot_w: f32,
    ) -> (Vec<LegendEntry>, Vec<f32>, Vec<Range<usize>>) {
        let entries = legend_entries(self, gi);
        let spare = (row_h - GRAPH_MT - GRAPH_MB - LEGEND_MIN_PLOT_H).max(0.0);
        let max_rows = (1 + (spare / LEGEND_ROW_H) as usize).min(LEGEND_MAX_ROWS);
        let widths = self.legend_widths(&entries);
        let lines = legend_rows(&widths, plot_w - 2.0 * LEGEND_PAD, max_rows);
        (entries, widths, lines)
    }

    /// グラフ oi を重ね先に描くときの線の色
    fn overlay_color(&self, oi: usize) -> Color32 {
        let order = self
            .overlay_target(oi)
            .and_then(|to| self.overlays_on(to).position(|i| i == oi));
        let color = self.graphs[oi].color;
        match order {
            Some(order) => overlay_line_color(self.settings, color, order),
            None => graph_line_color(self.settings, color),
        }
    }

    /// グラフ gi の線が画面に出ているか
    pub fn is_drawn(&self, gi: usize) -> bool {
        self.graphs[gi].is_frame(gi)
            || self
                .overlay_target(gi)
                .is_some_and(|to| self.graphs[to].is_frame(to))
    }

    /// 絶対値統一で重ねる線の Y 範囲（ti は重ね先）。重ね先と重ねた線を合わせた範囲に、
    /// 重ね先の下限・上限の入力を当てはめる（幅がないときは None）
    fn absolute_scale(&self, ti: usize) -> Option<(f64, f64)> {
        std::iter::once(ti)
            .chain(self.overlays_on(ti))
            .filter_map(|gi| self.data_col(gi))
            .filter_map(|(d, c)| {
                if self.graphs[ti].log_y {
                    d.positive_min_max(c)
                } else {
                    Some(d.raw_min_max(c))
                }
            })
            .reduce(merge_range)
            .map(|r| self.graphs[ti].y_bounds(r))
            .filter(|&(lo, hi)| lo < hi && (lo > 0.0 || !self.graphs[ti].log_y))
    }

    /// 表示範囲の先（forward）か手前で、しきい値を超える最初の点。戻り値は（時刻, 表示幅）
    pub fn next_breach(&self, gi: usize, forward: bool) -> Option<(f64, f64)> {
        let (upper, lower) = self.thresholds(gi);
        // XY 表示には、移動先になる時刻の横軸がない
        if (upper.is_none() && lower.is_none()) || self.xy(gi).is_some() {
            return None;
        }
        let (d, col) = self.data_col(gi)?;
        let (a, b) = self.range_with_fallback(gi)?;
        let breach = |v: f64| upper.is_some_and(|u| v > u) || lower.is_some_and(|l| v < l);
        let vals = &d.cols[col];
        let hit = |i: &usize| vals[*i].is_finite() && breach(vals[*i]);
        let found = if forward {
            (d.upper_bound(b)..d.count()).find(hit)
        } else {
            (0..d.lower_bound(a)).rev().find(hit)
        };
        Some((d.ts[found?], b - a))
    }

    /// しきい値を超えた区間の数と合計時間（データ全体。しきい値がなければ None）
    pub fn breach_summary(&self, gi: usize) -> Option<(usize, f64)> {
        let (upper, lower) = self.thresholds(gi);
        if upper.is_none() && lower.is_none() {
            return None;
        }
        let (d, col) = self.data_col(gi)?;
        Some(hayanami::core::stats::breach_runs(
            &d.ts,
            &d.cols[col],
            upper,
            lower,
        ))
    }

    /// 横の目盛り線の位置。重ねた線と差分の右の目盛りも、同じ線の所に数値を出す
    fn y_fracs(&self, gi: usize, gr: Rect) -> Vec<f64> {
        let grid_y = self.graphs[gi].grid_y;
        let divs = grid_divs(grid_y, gr.height(), AUTO_Y_SPACING);
        // 左の目盛りを出さないとき（未選択のグラフへ重ねただけ）は、右の目盛りをきりのいい値にする
        let (lo, hi) = if self.has_left_axis(gi) {
            self.y_range(gi)
        } else if self.overlay_mode(gi) == OverlayMode::Shared {
            self.overlay_scale(gi).unwrap_or_else(|| self.y_range(gi))
        } else {
            (0.0, 100.0)
        };
        if self.log_axis(gi) {
            return log_fracs(lo, hi, divs);
        }
        tick_fracs(grid_y, lo, hi, divs)
    }

    /// グラフ ti へ重ねた線のうち、描く列がある最初のグラフ
    fn first_overlaid(&self, ti: usize) -> Option<usize> {
        self.overlays_on(ti).find(|&oi| self.data_col(oi).is_some())
    }

    /// グラフ gi に左の目盛りを出すか。自分の線か、左の軸に合わせて重ねた線があるとき
    fn has_left_axis(&self, gi: usize) -> bool {
        self.data_col(gi).is_some() || self.overlay_mode(gi) == OverlayMode::Absolute
    }

    /// グラフ ti へ重ねた線に共通の Y 範囲（正規化は線ごとの範囲を使うので None）
    fn overlay_scale(&self, ti: usize) -> Option<(f64, f64)> {
        match self.overlay_mode(ti) {
            OverlayMode::Absolute => self.absolute_scale(ti),
            OverlayMode::Shared => {
                let data = self.overlays_on(ti).filter_map(|oi| self.data_col(oi));
                union_range(data.map(|(d, col)| (&**d, col)))
            }
            OverlayMode::Normalize => None,
        }
    }

    /// グラフ ti へ重ねているグラフの番号
    fn overlays_on(&self, ti: usize) -> impl Iterator<Item = usize> + '_ {
        (1..self.graph_count).filter(move |&oi| self.overlay_target(oi) == Some(ti))
    }

    /// グラフ gi の Y 範囲（下限・上限の入力 > 重ね表示 > 中央値基準）
    pub fn y_range(&self, gi: usize) -> (f64, f64) {
        let auto = self.auto_y_range(gi);
        let (lo, hi) = self.graphs[gi].y_bounds(auto);
        if !self.graphs[gi].log_y {
            return (lo, hi);
        }
        // 対数軸の両端は正の値。0 以下の下限の入力は使わない
        let lo = [lo, auto.0, 1.0]
            .into_iter()
            .find(|&v| v > 0.0)
            .unwrap_or(1.0);
        (lo, if hi > lo { hi } else { lo * 10.0 })
    }

    /// グラフ gi の目盛り線の位置を、対数で決めるか
    fn log_axis(&self, gi: usize) -> bool {
        self.graphs[gi].log_y && self.has_left_axis(gi)
    }

    /// 下限・上限の入力がないときの Y 範囲
    fn auto_y_range(&self, gi: usize) -> (f64, f64) {
        let Some((d, c)) = self.data_col(gi) else {
            // 絶対値統一では、重ねた線が左の目盛りを使う
            if self.overlay_mode(gi) == OverlayMode::Absolute
                && let Some(r) = self.absolute_scale(gi)
            {
                return r;
            }
            return (-1.0, 1.0);
        };
        let log = self.graphs[gi].log_y;
        if self.overlays_on(gi).next().is_none() {
            if !log {
                return d.y_range(c);
            }
            // 対数軸は正の値の最小〜最大
            return match d.positive_min_max(c) {
                Some((lo, hi)) if lo < hi => (lo, hi),
                Some((v, _)) => (v / 2.0, v * 2.0),
                None => (1.0, 10.0),
            };
        }
        if self.overlay_mode(gi) == OverlayMode::Absolute
            && let Some(r) = self.absolute_scale(gi)
        {
            return r;
        }
        match d.positive_min_max(c) {
            Some(r) if log => r,
            _ => d.raw_min_max(c),
        }
    }

    /// 時間の表示範囲（未設定ならデータ全体、データもなければ 0〜1000）
    pub fn time_range(&self, gi: usize) -> (f64, f64) {
        self.range_with_fallback(gi).unwrap_or((0.0, 1000.0))
    }

    /// しきい値（外れ値ハイライト中は 平均±σ倍率×標準偏差 で上書き）
    pub fn thresholds(&self, gi: usize) -> (Option<f64>, Option<f64>) {
        let g = &self.graphs[gi];
        if g.outlier
            && let Some((d, c)) = self.data_col(gi)
        {
            let (mean, sd) = d.mean_std(c);
            return (
                Some(mean + self.outlier_sigma * sd),
                Some(mean - self.outlier_sigma * sd),
            );
        }
        (g.th_upper(), g.th_lower())
    }
}

/// 複数の列の実データを合わせた最小・最大（列がない・幅がないときは None）
fn union_range<'a>(lines: impl Iterator<Item = (&'a LogData, usize)>) -> Option<(f64, f64)> {
    lines
        .map(|(d, c)| d.raw_min_max(c))
        .reduce(merge_range)
        .filter(|(lo, hi)| lo < hi)
}

/// 2 つの（最小, 最大）を合わせる
fn merge_range((a, b): (f64, f64), (c, d): (f64, f64)) -> (f64, f64) {
    (a.min(c), b.max(d))
}

// ------------------------------------------------------------
// 折れ線
// ------------------------------------------------------------

fn to_screen_y(v: f64, v_min: f64, v_range: f64, gr: Rect) -> f32 {
    let h = f64::from(gr.height().trunc());
    let off = ((v - v_min) / v_range * h).trunc().clamp(-1.0e7, 1.0e7);
    gr.bottom() - off as f32
}

/// 値を縦軸の尺度に直す。対数軸の 0 以下の値は、枠の下の外になる
pub fn scaled(v: f64, log: bool) -> f64 {
    if log {
        v.max(f64::MIN_POSITIVE).log10()
    } else {
        v
    }
}

/// 線分のうち、高さ top〜bottom（両端を含む）に入る部分。全部が外なら None。
/// 端に貼り付けず、交点で切る（傾きは変えない）
fn clip_y(a: (f32, f32), b: (f32, f32), top: f32, bottom: f32) -> Option<((f32, f32), (f32, f32))> {
    if a.1.max(b.1) < top || a.1.min(b.1) > bottom {
        return None;
    }
    let cut = |p: (f32, f32)| {
        let y = p.1.clamp(top, bottom);
        if y == p.1 {
            return p;
        }
        // ここに来るのは片方の端だけが外のときか、両端が反対側に出たときなので、傾きは 0 でない
        let t = f64::from(y - a.1) / f64::from(b.1 - a.1);
        (a.0 + (f64::from(b.0 - a.0) * t) as f32, y)
    };
    Some((cut(a), cut(b)))
}

/// ピクセル列ごとに間引いた値
struct Columns {
    min: Vec<f64>,
    max: Vec<f64>,
    /// 列の中で最初と最後に現れた値（隣の列とは、この値どうしをつなぐ）
    first: Vec<f64>,
    last: Vec<f64>,
    /// その列と手前の列の間で線を切る
    broken: Vec<bool>,
}

/// 値を横位置の列ごとの最小・最大にまとめていく。
/// break_gaps なら、値がない所をはさんで次の列へ移るときに線を切る印を付ける
/// （同じ列の中で終わる欠けは、画面では見分けられないので切らない）
struct Binner {
    out: Columns,
    break_gaps: bool,
    /// 直前の行に値がなかった
    missing: bool,
}

impl Binner {
    fn new(n: usize, break_gaps: bool) -> Self {
        Self {
            out: Columns {
                min: vec![f64::MAX; n],
                max: vec![-f64::MAX; n],
                first: vec![0.0; n],
                last: vec![0.0; n],
                broken: vec![false; n],
            },
            break_gaps,
            missing: false,
        }
    }

    fn add(&mut self, p: usize, v: f64) {
        if !v.is_finite() {
            self.missing = self.break_gaps;
            return;
        }
        self.add_range(p, (v, v), (v, v));
    }

    /// 全部の行が列 p に入る塊を足す（1 行ずつ足したのと同じ結果になる）
    fn add_block(&mut self, p: usize, b: &Block) {
        self.missing |= self.break_gaps && b.first_missing;
        if b.min > b.max {
            return;
        }
        self.add_range(p, (b.min, b.max), (b.first, b.last));
        self.missing = self.break_gaps && b.last_missing;
    }

    fn add_range(&mut self, p: usize, (min, max): (f64, f64), (first, last): (f64, f64)) {
        if self.out.min[p] == f64::MAX {
            self.out.first[p] = first;
        }
        self.out.last[p] = last;
        if self.missing {
            // 列の最初の値でだけ決める（同じ列の中の欠けで、付けた印を消さない）
            if self.out.min[p] == f64::MAX {
                self.out.broken[p] = true;
            }
            self.missing = false;
        }
        if min < self.out.min[p] {
            self.out.min[p] = min;
        }
        if max > self.out.max[p] {
            self.out.max[p] = max;
        }
    }

    /// 行 rows を足す。列をまたがない塊は要約で済ませる
    fn add_rows(
        &mut self,
        rows: std::ops::Range<usize>,
        ts: &[f64],
        values: &[f64],
        blocks: &[Block],
        column: impl Fn(f64) -> usize,
    ) {
        let mut i = rows.start;
        while i < rows.end {
            if i.is_multiple_of(BLOCK_ROWS)
                && i + BLOCK_ROWS <= rows.end
                && let Some(b) = blocks.get(i / BLOCK_ROWS)
            {
                let p = column(ts[i]);
                if column(ts[i + BLOCK_ROWS - 1]) == p {
                    self.add_block(p, b);
                    i += BLOCK_ROWS;
                    continue;
                }
            }
            self.add(column(ts[i]), values[i]);
            i += 1;
        }
    }
}

/// 表示範囲の端の時刻 t での線の値。`after` は端をはさむ後ろ側の行で、手前の行と直線で結ぶ。
/// 画面の外の点とも結んで、線を端まで届かせるために使う。どちらかの側に点がなければ None
fn edge_value(
    ts: &[f64],
    values: &[f64],
    blocks: &[Block],
    t: f64,
    after: usize,
    break_gaps: bool,
) -> Option<f64> {
    // データの前後では結ぶ相手がないので、値を探さない
    if after == 0 || after >= values.len() {
        return None;
    }
    let finite = |i: &usize| values[*i].is_finite();
    // 線を切る設定では隣の行だけ、切らない設定では値がある行まで探す
    let (a, b) = if break_gaps {
        (Some(after - 1).filter(finite), Some(after).filter(finite))
    } else {
        let a = last_finite_before(values, blocks, after)?;
        (Some(a), first_finite_from(values, blocks, after))
    };
    let (a, b) = (a?, b?);
    Some(values[a] + (values[b] - values[a]) * (t - ts[a]) / (ts[b] - ts[a]))
}

/// i から始まる塊に、値が 1 つもないか
fn empty_block(blocks: &[Block], i: usize) -> bool {
    i.is_multiple_of(BLOCK_ROWS) && blocks.get(i / BLOCK_ROWS).is_some_and(|b| b.min > b.max)
}

/// end より手前で、値がある最後の行。値のない塊は要約を見て飛ばす
fn last_finite_before(values: &[f64], blocks: &[Block], end: usize) -> Option<usize> {
    let mut i = end;
    while i > 0 {
        if i >= BLOCK_ROWS && empty_block(blocks, i - BLOCK_ROWS) {
            i -= BLOCK_ROWS;
            continue;
        }
        i -= 1;
        if values[i].is_finite() {
            return Some(i);
        }
    }
    None
}

/// from 以降で、値がある最初の行。値のない塊は要約を見て飛ばす
fn first_finite_from(values: &[f64], blocks: &[Block], from: usize) -> Option<usize> {
    let mut i = from;
    while i < values.len() {
        if empty_block(blocks, i) {
            i += BLOCK_ROWS;
            continue;
        }
        if values[i].is_finite() {
            return Some(i);
        }
        i += 1;
    }
    None
}

/// 1 系列を折れ線で描く（ピクセル列ごとの最小・最大に間引く）。
/// しきい値を超えた部分は交点で正確に色を切り替える
#[allow(clippy::too_many_arguments)]
pub fn draw_line_series(
    c: &mut Canvas,
    gr: Rect,
    data: &LogData,
    values: &[f64],
    blocks: &[Block],
    t_min: f64,
    t_max: f64,
    v_min: f64,
    v_max: f64,
    color: Color32,
    upper: Option<f64>,
    lower: Option<f64>,
    break_gaps: bool,
    log: bool,
) {
    if data.count() < 2 {
        return;
    }
    let gw = gr.width().trunc() as i64;
    let gh = gr.height().trunc() as i64;
    let t_range = t_max - t_min;
    // 対数軸は、値を log10 に直してから縦の位置にする（大小の順は変わらないので、間引きはそのまま）
    let (v_min, v_max) = (scaled(v_min, log), scaled(v_max, log));
    let v_range = v_max - v_min;
    if gw <= 0 || gh <= 0 || t_range <= 0.0 || v_range <= 0.0 {
        return;
    }
    let n = gw as usize + 1;
    let px_per_ms = gw as f64 / t_range;
    let start = data.lower_bound(t_min);
    let end = data.upper_bound(t_max).max(start);
    let mut bins = Binner::new(n, break_gaps);
    if let Some(v) = edge_value(&data.ts, values, blocks, t_min, start, break_gaps) {
        bins.add(0, v);
    }
    bins.add_rows(start..end, &data.ts, values, blocks, |ts| {
        (((ts - t_min) * px_per_ms) as i64).clamp(0, gw) as usize
    });
    if let Some(v) = edge_value(&data.ts, values, blocks, t_max, end, break_gaps) {
        bins.add(gw as usize, v);
    }
    let px_cols = bins.out;
    let th_up = upper.map(|t| to_screen_y(scaled(t, log), v_min, v_range, gr));
    let th_lo = lower.map(|t| to_screen_y(scaled(t, log), v_min, v_range, gr));
    let colored = th_up.is_some() || th_lo.is_some();

    // 同じ色の区間を 1 本の折れ線にまとめる
    let mut runs: Vec<(Color32, Vec<Pos2>)> = Vec::new();
    let push_seg =
        |a: (f32, f32), b: (f32, f32), col: Color32, runs: &mut Vec<(Color32, Vec<Pos2>)>| {
            let Some((a, b)) = clip_y(a, b, gr.top(), gr.bottom()) else {
                return;
            };
            match runs.last_mut() {
                Some((rc, pts)) if *rc == col && pts.last() == Some(&px(a.0, a.1)) => {
                    pts.push(px(b.0, b.1))
                }
                _ => runs.push((col, vec![px(a.0, a.1), px(b.0, b.1)])),
            }
        };
    let seg = |a: (f32, f32), b: (f32, f32), runs: &mut Vec<(Color32, Vec<Pos2>)>| {
        if !colored {
            push_seg(a, b, color, runs);
            return;
        }
        // 交点で分割（最大 2 か所）
        let dy = b.1 - a.1;
        let mut ts = vec![0.0f64];
        if dy != 0.0 {
            for th in [th_up, th_lo].into_iter().flatten() {
                let t = f64::from(th - a.1) / f64::from(dy);
                if t > 0.0 && t < 1.0 {
                    ts.push(t);
                }
            }
        }
        ts.push(1.0);
        ts.sort_by(|x, y| x.total_cmp(y));
        let mut cur = a;
        for w in ts.windows(2) {
            let mid = (w[0] + w[1]) / 2.0;
            let mid_y = a.1 + (f64::from(dy) * mid).trunc() as f32;
            let over = th_up.is_some_and(|t| mid_y < t) || th_lo.is_some_and(|t| mid_y > t);
            let nx = a.0 + (f64::from(b.0 - a.0) * w[1]).trunc() as f32;
            let ny = a.1 + (f64::from(dy) * w[1]).trunc() as f32;
            push_seg(
                cur,
                (nx, ny),
                if over { theme::threshold() } else { color },
                runs,
            );
            cur = (nx, ny);
        }
    };

    let mut prev: Option<(f32, f32)> = None;
    // 線を切る設定のとき、まだ何もつながっていない点（前後が欠けていると消えるので短い線にする）
    let mut lone: Option<(f32, f32)> = None;
    let dot = |q: (f32, f32), runs: &mut Vec<(Color32, Vec<Pos2>)>| {
        seg((q.0 - 1.0, q.1), (q.0 + 2.0, q.1), runs)
    };
    for p in 0..n {
        if px_cols.min[p] == f64::MAX {
            continue;
        }
        let y = |v| to_screen_y(scaled(v, log), v_min, v_range, gr);
        let (first, last) = (y(px_cols.first[p]), y(px_cols.last[p]));
        let (low, high) = (y(px_cols.min[p]), y(px_cols.max[p]));
        // 上がる列は下から上へ、下がる列は上から下へたどる（逆だと線が一度戻ってひげになる）
        let (a, b) = if px_cols.first[p] <= px_cols.last[p] {
            (low, high)
        } else {
            (high, low)
        };
        let x = gr.left() + p as f32;
        if px_cols.broken[p] {
            if let Some(q) = lone.take() {
                dot(q, &mut runs);
            }
            prev = None;
        }
        if let Some(pv) = prev {
            seg(pv, (x, first), &mut runs);
            lone = None;
        } else if break_gaps {
            lone = Some((x, first));
        }
        for (from, to) in [(first, a), (a, b), (b, last)] {
            if from != to {
                seg((x, from), (x, to), &mut runs);
                lone = None;
            }
        }
        prev = Some((x, last));
    }
    if let Some(q) = lone {
        dot(q, &mut runs);
    }
    for (col, pts) in runs {
        c.polyline(pts, col);
    }
}

/// Y 軸の目盛りラベル（左なら右寄せ・右なら左寄せ）
#[allow(clippy::too_many_arguments)]
fn draw_y_labels(
    c: &mut Canvas,
    rect: Rect,
    gr: Rect,
    v_min: f64,
    v_max: f64,
    fracs: &[f64],
    right: bool,
    color: Color32,
    log: bool,
) {
    let gh = gr.height().trunc() as i32;
    let value = |f: f64| {
        if log {
            let (a, b) = (v_min.log10(), v_max.log10());
            return 10f64.powf(a + (b - a) * f);
        }
        let v = v_min + (v_max - v_min) * f;
        // 計算誤差で 0 が「-0」にならないようにする
        if v.abs() < (v_max - v_min).abs() * 1e-9 {
            0.0
        } else {
            v
        }
    };
    let dec = determine_axis_decimals_for_ticks(v_min, v_max, fracs.iter().map(|&f| value(f)));
    for &f in fracs {
        let y = gr.bottom() - frac_px(gh, f) as f32;
        let v = value(f);
        // 対数軸は桁が大きく変わるので、値ごとに有効数字で出す
        let s = if log {
            fmt_g(v, 4)
        } else {
            format_axis_number_fixed(v, dec)
        };
        if right {
            let r = Rect::from_min_max(
                pos2(gr.right() + 4.0, y - 10.0),
                pos2(rect.right(), y + 10.0),
            );
            c.text_in(r, Align2::LEFT_CENTER, &s, ui_font(), color);
        } else {
            let r =
                Rect::from_min_max(pos2(rect.left(), y - 10.0), pos2(gr.left() - 4.0, y + 10.0));
            c.text_in(r, Align2::RIGHT_CENTER, &s, ui_font(), color);
        }
    }
}

/// 移動平均（直近 window 点のうち、値がある点だけで平均する。値がない点は欠けたままにする）
pub fn moving_average(values: &[f64], window: usize) -> Vec<f64> {
    let mut out = Vec::with_capacity(values.len());
    let mut sum = 0.0;
    let mut count = 0usize;
    for (i, &v) in values.iter().enumerate() {
        if v.is_finite() {
            sum += v;
            count += 1;
        }
        if i >= window && values[i - window].is_finite() {
            sum -= values[i - window];
            count -= 1;
        }
        out.push(if v.is_finite() {
            sum / count as f64
        } else {
            f64::NAN
        });
    }
    out
}

/// 差分(A-B)
pub fn diff_values(a: &LogData, ca: usize, b: &LogData, cb: usize) -> (Vec<f64>, f64, f64) {
    // 日時のデータと行番号のデータは横軸で対応づけられない
    let comparable = a.is_row_axis() == b.is_row_axis();
    let mut lo = f64::MAX;
    let mut hi = -f64::MAX;
    let vals: Vec<f64> = b
        .nearest_rows(&a.ts)
        .zip(&a.cols[ca])
        .map(|(nearest, &va)| {
            let vb = nearest
                .filter(|_| comparable)
                .map_or(f64::NAN, |j| b.cols[cb][j]);
            let d = if va.is_finite() && vb.is_finite() {
                va - vb
            } else {
                f64::NAN
            };
            if d.is_finite() {
                lo = lo.min(d);
                hi = hi.max(d);
            }
            d
        })
        .collect();
    if lo < hi {
        (vals, lo, hi)
    } else if lo == hi {
        // 差がどこも同じ（同じデータなら 0）でも、中央に線が出るように幅を持たせる
        (vals, lo - 1.0, hi + 1.0)
    } else {
        (vals, -1.0, 1.0)
    }
}

/// 移動平均の値（同じデータ・列・区間なら使い回す）
fn cached_movavg(
    slot: &mut Option<MovAvgValues>,
    data: &Arc<LogData>,
    col: usize,
    window: usize,
) -> Arc<Vec<f64>> {
    match slot {
        Some(m) if m.key.0.is(data, col) && m.key.1 == window => m.values.clone(),
        _ => {
            let values = Arc::new(moving_average(&data.cols[col], window));
            *slot = Some(MovAvgValues {
                key: (CacheKey::new(data, col), window),
                values: values.clone(),
            });
            values
        }
    }
}

/// グラフ 1 つを描く
pub fn draw_graph(c: &mut Canvas, rect: Rect, st: &DrawState, gi: usize, caches: &mut DrawCaches) {
    c.fill(rect, theme::btnface());
    // 自分の列がなくても、重ねた線があれば枠と軸を描く
    let own = st.data_col(gi);
    if own.is_none() && st.first_overlaid(gi).is_none() {
        c.text_in(
            rect,
            Align2::CENTER_CENTER,
            // 狭い列では隣へはみ出すので短くする
            if rect.width() < 280.0 {
                tr!("未選択", "Not selected")
            } else {
                tr!(
                    "左の列一覧から、ダブルクリックかドラッグで列を置いてください",
                    "Double-click or drag a column from the list on the left"
                )
            },
            FontId::proportional(21.0),
            theme::text(),
        );
        // 左の表の何番目の枠かが分かるように、つまみの右に番号を出す
        let h = handle_rect(rect);
        let name = Rect::from_min_max(
            pos2(h.right() + 6.0, (h.center().y - 9.0).max(rect.top())),
            rect.max,
        );
        let mut title = tr!(format!("グラフ{}", gi + 1), format!("Graph {}", gi + 1));
        let merged: Vec<String> = st.overlays_on(gi).map(|i| format!("G{}", i + 1)).collect();
        if !merged.is_empty() {
            let merged = merged.join(" ");
            title += &tr!(
                format!("（重ね：{merged}）"),
                format!(" (overlaid: {merged})")
            );
        }
        c.text_in(name, Align2::LEFT_TOP, &title, ui_font(), theme::label());
        return;
    }
    let gr = st.plot_of(gi, rect);
    if gr.width() <= 0.0 || gr.height() <= 0.0 {
        return;
    }
    let (t_min, t_max) = st.axis_range(gi).unwrap_or((0.0, 1000.0));
    let t_range = t_max - t_min;
    let (v_min, v_max) = st.y_range(gi);
    let v_range = v_max - v_min;

    c.fill(gr, theme::plot_bg());
    let gw = gr.width().trunc() as i32;

    // Y 軸の目盛り線とラベル
    let y_fracs = st.y_fracs(gi, gr);
    let gh = gr.height().trunc() as i32;
    for px in y_fracs.iter().map(|&f| frac_px(gh, f)) {
        if px <= 0 || px >= gh {
            continue;
        }
        let y = gr.bottom() - px as f32;
        c.dotted((gr.left() + 1.0, y), (gr.right() - 1.0, y), theme::grid());
    }
    // 左の目盛りは、自分の線か、左の軸に合わせて重ねた線があるときだけ
    if st.has_left_axis(gi) {
        draw_y_labels(
            c,
            rect,
            gr,
            v_min,
            v_max,
            &y_fracs,
            false,
            theme::axis_label(),
            st.log_axis(gi),
        );
        // 単位は左の目盛りの真上（枠の外）に小さく出す。枠の中に置くと波形と重なる
        if let Some(unit) = st.unit_of(gi).filter(|_| st.xy(gi).is_none()) {
            c.text(
                pos2(gr.left() - 4.0, gr.top() - 6.0),
                Align2::RIGHT_BOTTOM,
                unit,
                FontId::proportional(11.0),
                theme::axis_label(),
            );
        }
    }

    if let Some((data, x, y)) = st.xy(gi) {
        draw_xy(c, rect, gr, st, gi, (data, x, y), (v_min, v_max));
        return;
    }

    // X 軸の目盛り線とラベル
    let grid_x = st.graphs[gi].grid_x;
    // 本数が「自動」なら、時刻の文字が詰まらない間隔にする
    let auto_divs = |fmt: &str| {
        let spacing = (axis_label_w(&format_timestamp_axis(t_max, fmt)) * 1.3).max(AUTO_X_SPACING);
        grid_divs(grid_x, gr.width(), spacing)
    };
    let auto = st.settings.xaxis_format == XAXIS_AUTO;
    let (fmt, x_divs) = if auto {
        let max_divs = grid_divs(grid_x, gr.width(), AUTO_X_SPACING);
        // 「自動」の本数はきりのいい時刻に置くので、間隔が 0.5 秒以下の時だけ 1 秒を割る
        let ms_below = if grid_x == GRID_AUTO { 500.0 } else { 1000.0 };
        let (fmt, divs) = auto_axis(t_min, t_max, gr.width(), max_divs, ms_below);
        (fmt, divs.min(auto_divs(fmt)))
    } else {
        let fmt = st.settings.xaxis_format.as_str();
        (fmt, auto_divs(fmt))
    };
    let label_at = |c: &mut Canvas, x: f32, s: &str| {
        let r = Rect::from_min_max(
            pos2(x - 65.0, gr.bottom() + 8.0),
            pos2(x + 65.0, rect.bottom()),
        );
        c.text_in(r, Align2::CENTER_TOP, s, ui_font(), theme::axis_label());
    };
    let x_line = |c: &mut Canvas, f: f64| {
        let px = frac_px(gw, f);
        let x = gr.left() + px as f32;
        if px > 0 && px < gw {
            c.dotted((x, gr.top() + 1.0), (x, gr.bottom() - 1.0), theme::grid());
        }
        x
    };
    let timed = (auto && grid_x == GRID_AUTO && !is_row_ts(t_min))
        .then(|| auto_time_labels(t_min, t_max, gr.width()))
        .flatten();
    if let Some((labels, mut date)) = timed {
        // 直前の文字の右端。端の目盛りなどで重なる文字は飛ばす
        let mut right = f32::MIN;
        for (t, mut s) in labels {
            let x = x_line(c, (t - t_min) / t_range);
            let mut half = c.text_width(&s, ui_font()) / 2.0;
            if let Some(d) = date.take() {
                // 日付は左の余白に出す。入らない狭い列では、先頭の目盛りに付ける
                let end = (gr.left() - 4.0).min(x - half - 8.0);
                if end - c.text_width(&d, ui_font()) >= rect.left() + 2.0 {
                    let pos = pos2(end, gr.bottom() + 8.0);
                    let color = theme::axis_label();
                    c.text(pos, Align2::RIGHT_TOP, &d, ui_font(), color);
                } else {
                    s = format!("{d} {s}");
                    half = c.text_width(&s, ui_font()) / 2.0;
                }
            }
            if x - half >= right + 4.0 {
                label_at(c, x, &s);
                right = x + half;
            }
        }
    } else {
        if x_divs == 0 {
            // 1 つしか入らない幅では、中央の時刻だけを出す
            let s = format_timestamp_axis(t_min + t_range / 2.0, fmt);
            label_at(c, gr.center().x, &s);
        }
        // （位置, 時刻）。「自動」はきりのいい時刻に置き、入らなければ等分にする
        let nice = if grid_x == GRID_AUTO && x_divs > 0 {
            time_ticks(t_min, t_max, x_divs, label_step_ms(fmt))
        } else {
            Vec::new()
        };
        let (x_ticks, _) = place_ticks(nice, t_min, t_max, x_divs);
        for (i, (f, t)) in x_ticks.into_iter().enumerate() {
            let x = x_line(c, f);
            let s = format_timestamp_axis(t, fmt);
            // 書式を指定している時は本数を保ち、重ならないように文字だけ間引く
            let step = if auto {
                1
            } else {
                (axis_label_w(&s) as i32 * x_divs / gw.max(1) + 1).max(1)
            };
            if i as i32 % step == 0 {
                label_at(c, x, &s);
            }
        }
    }

    c.frame(gr, theme::graph_border());

    let (upper, lower) = own.map_or((None, None), |_| st.thresholds(gi));
    let log = st.graphs[gi].log_y;
    if let Some((data, col)) = own {
        draw_line_series(
            c,
            gr,
            data,
            &data.cols[col],
            data.blocks(col),
            t_min,
            t_max,
            v_min,
            v_max,
            graph_line_color(st.settings, st.graphs[gi].color),
            upper,
            lower,
            st.settings.break_gaps,
            log,
        );
        // 移動平均線
        if let Some(window) = st.graphs[gi].movavg() {
            if caches.movavg.len() <= gi {
                caches.movavg.resize_with(gi + 1, || None);
            }
            let vals = cached_movavg(&mut caches.movavg[gi], data, col, window);
            draw_line_series(
                c,
                gr,
                data,
                &vals,
                &[],
                t_min,
                t_max,
                v_min,
                v_max,
                theme::movavg(),
                None,
                None,
                st.settings.break_gaps,
                log,
            );
        }
        // 近似線（近似したときと同じ線・同じデータのときだけ）
        let g = &st.graphs[gi];
        if let Some(t) = g.trend.as_ref().filter(|t| t.matches(g, st.sources)) {
            draw_trend(c, gr, t, (t_min, t_max), (v_min, v_max), log);
        }
    }

    // 差分(A-B)：グラフ 1 にだけ、差分自身の範囲を専用の右軸にして紫で描く
    if gi == 0
        && let Some(((da, ca), (db, cb))) = st.diff_pair()
    {
        let fresh = |d: &DiffValues| d.key.0.is(da, ca) && d.key.1.is(db, cb);
        if !caches.diff.as_ref().is_some_and(fresh) {
            let (values, min, max) = diff_values(da, ca, db, cb);
            caches.diff = Some(DiffValues {
                key: (CacheKey::new(da, ca), CacheKey::new(db, cb)),
                values,
                min,
                max,
            });
        }
        if let Some(dv) = &caches.diff
            && dv.max > dv.min
        {
            draw_line_series(
                c,
                gr,
                da,
                &dv.values,
                &[],
                t_min,
                t_max,
                dv.min,
                dv.max,
                theme::diff(),
                None,
                None,
                st.settings.break_gaps,
                false,
            );
            // 重ねた線の目盛りがあるときは、その外側の列に出す
            let column = plot_rect(rect).right() - gr.right();
            let at = gr.translate(vec2(column, 0.0));
            draw_y_labels(
                c,
                rect,
                at,
                dv.min,
                dv.max,
                &y_fracs,
                true,
                theme::diff(),
                false,
            );
        }
    }

    // しきい値ライン（赤い点線。表示範囲内のときだけ）
    for th in [upper, lower].into_iter().flatten() {
        if th >= v_min && th <= v_max && v_range > 0.0 {
            let y = if log {
                let lo = v_min.log10();
                to_screen_y(scaled(th, true), lo, v_max.log10() - lo, gr)
            } else {
                to_screen_y(th, v_min, v_range, gr)
            };
            c.dotted((gr.left(), y), (gr.right(), y), theme::threshold());
        }
    }

    let lr = legend_area(rect, gr);
    let (legend, widths, lines) = st.legend_layout(gi, rect.height(), gr.width());
    if !legend.is_empty() {
        let size = vec2(lr.width(), lr.height() / lines.len() as f32);
        for (n, range) in lines.into_iter().enumerate() {
            let top = pos2(lr.left(), lr.top() + size.y * n as f32);
            let row = Rect::from_min_size(top, size);
            draw_legend(c, row, &legend[range.clone()], &widths[range]);
        }
        return;
    }
    // 見出しがないのは自分の線だけのとき
    let Some((data, col)) = own else {
        return;
    };
    // グラフ名＋列名（重ねている側は、重ね先も添える）
    let mut label = tr!(
        format!("グラフ{}  {}", gi + 1, data.names[col]),
        format!("Graph {}  {}", gi + 1, data.names[col])
    );
    if let Some(to) = st.overlay_target(gi) {
        label += &tr!(
            format!("（G{}に重ね）", to + 1),
            format!(" (on G{})", to + 1)
        );
    }
    let label = fit_label(&label, lr.width(), |s| c.text_width(s, ui_font()));
    c.text_in(lr, Align2::LEFT_CENTER, &label, ui_font(), theme::label());
    // 後ろに、薄い色でファイル名を添える
    let left = lr.left() + c.text_width(&label, ui_font()) + 10.0;
    let file = file_label(st.sources, data);
    if let Some(s) = fit_file_name(&file, lr.right() - left, |s| c.text_width(s, ui_font())) {
        let r = Rect::from_min_max(pos2(left, lr.top()), lr.right_bottom());
        c.text_in(r, Align2::LEFT_CENTER, &s, ui_font(), theme::axis_label());
    }
}

/// 近似線（近似した範囲と表示範囲の重なりだけ）と、枠の左下に式と決定係数
fn draw_trend(
    c: &mut Canvas,
    gr: Rect,
    t: &Trend,
    (t_min, t_max): (f64, f64),
    (v_min, v_max): (f64, f64),
    log: bool,
) {
    let color = theme::trend();
    let (a, b) = (t.span.0.max(t_min), t.span.1.min(t_max));
    let w = f64::from(gr.width());
    if b > a && t_max > t_min {
        let (lo, hi) = (scaled(v_min, log), scaled(v_max, log));
        // 2 ピクセルごとに計算して折れ線にする
        let steps = ((b - a) / (t_max - t_min) * w / 2.0).ceil().max(1.0) as usize;
        let mut prev: Option<(f32, f32)> = None;
        for i in 0..=steps {
            let tm = a + (b - a) * i as f64 / steps as f64;
            let v = t.at(tm);
            let p = (v.is_finite() && !(log && v <= 0.0)).then(|| {
                let x = gr.left() + ((tm - t_min) / (t_max - t_min) * w) as f32;
                (x, to_screen_y(scaled(v, log), lo, hi - lo, gr))
            });
            if let (Some(p0), Some(p1)) = (prev, p)
                && let Some((p0, p1)) = clip_y(p0, p1, gr.top(), gr.bottom())
            {
                c.line(p0, p1, 1.5, color);
            }
            prev = p;
        }
    }
    let text = tr!(
        format!(
            "近似（{}）{}   R^2 = {}",
            t.fit.kind.label(),
            t.fit.equation(),
            t.fit.r2_text()
        ),
        format!(
            "Trend ({}) {}   R^2 = {}",
            t.fit.kind.label(),
            t.fit.equation(),
            t.fit.r2_text()
        )
    );
    let text = fit_label(&text, gr.width() - 8.0, |s| c.text_width(s, ui_font()));
    // データの線と重なっても読めるよう、地の色を薄く敷く
    let w = c.text_width(&text, ui_font());
    let back = Rect::from_min_max(
        pos2(gr.left() + 1.0, gr.bottom() - 20.0),
        pos2(
            (gr.left() + w + 8.0).min(gr.right() - 1.0),
            gr.bottom() - 1.0,
        ),
    );
    c.fill(back, theme::plot_bg().gamma_multiply(0.85));
    c.text(
        pos2(gr.left() + 4.0, gr.bottom() - 3.0),
        Align2::LEFT_BOTTOM,
        &text,
        ui_font(),
        color,
    );
}

/// XY 表示の中身（横軸の目盛り・点・しきい値・見出し）。枠の縦軸は呼び出し側が描いている。
/// 点は、表示範囲（時刻）に入る行だけを打つ
fn draw_xy(
    c: &mut Canvas,
    rect: Rect,
    gr: Rect,
    st: &DrawState,
    gi: usize,
    (data, x, y): (&Arc<LogData>, usize, usize),
    (v_min, v_max): (f64, f64),
) {
    // 横軸の範囲は列全体。表示する時間帯を変えても、軸は動かない
    let (mut lo, mut hi) = data.raw_min_max(x);
    if hi <= lo || !(hi - lo).is_finite() {
        (lo, hi) = (lo - 1.0, lo + 1.0);
    }
    let gw = gr.width().trunc();
    let divs = grid_divs(st.graphs[gi].grid_x, gr.width(), XY_X_SPACING);
    for f in tick_fracs(st.graphs[gi].grid_x, lo, hi, divs) {
        let px = frac_px(gw as i32, f);
        let at = gr.left() + px as f32;
        if px > 0 && px < gw as i32 {
            c.dotted((at, gr.top() + 1.0), (at, gr.bottom() - 1.0), theme::grid());
        }
        let r = Rect::from_min_max(
            pos2(at - 65.0, gr.bottom() + 8.0),
            pos2(at + 65.0, rect.bottom()),
        );
        let text = fmt_g(lo + f * (hi - lo), 6);
        c.text_in(r, Align2::CENTER_TOP, &text, ui_font(), theme::axis_label());
    }
    c.frame(gr, theme::graph_border());

    let log = st.graphs[gi].log_y;
    let (y_lo, y_hi) = (scaled(v_min, log), scaled(v_max, log));
    let gh = gr.height().trunc();
    // 点が多くて線にできなかったときは、見出しに書き添える
    let mut too_many_lines = false;
    if y_hi > y_lo {
        let (a, b) = st.effective_range(gi).unwrap_or((0.0, 0.0));
        let rows = data.lower_bound(a)..data.upper_bound(b);
        // 画面上の位置。欠損値は None
        let point = |i: usize| {
            let fx = (data.cols[x][i] - lo) / (hi - lo);
            let fy = (scaled(data.cols[y][i], log) - y_lo) / (y_hi - y_lo);
            (fx.is_finite() && fy.is_finite())
                .then(|| pos2(gr.left() + fx as f32 * gw, gr.bottom() - fy as f32 * gh))
        };
        let color = graph_line_color(st.settings, st.graphs[gi].color);
        let paths = st.graphs[gi].xy_line.then(|| {
            // 線が多すぎるときは、まとめる区画を粗くしてみる
            [1.0, 2.0, 4.0].into_iter().find_map(|coarse| {
                let points = rows
                    .clone()
                    .map(point)
                    .filter(|p| p.is_some() || st.settings.break_gaps);
                let cell = XY_DOT * coarse;
                xy_paths(points, cell, (gr.top(), gr.bottom()), XY_MAX_SEGMENTS)
            })
        });
        if let Some(Some(paths)) = paths {
            for path in paths {
                c.polyline(path, color);
            }
        } else {
            too_many_lines = paths.is_some();
            // 同じ画素に重なる点は 1 回だけ打つ（点が多くても描く量が画面の大きさで収まる）
            let columns = (gw / XY_DOT) as usize + 1;
            let lines = (gh / XY_DOT) as usize + 1;
            let mut dots = vec![false; columns * lines];
            for p in rows.filter_map(point).filter(|&p| gr.contains(p)) {
                let cx = ((p.x - gr.left()) / XY_DOT) as usize;
                let cy = ((gr.bottom() - p.y) / XY_DOT) as usize;
                dots[cy.min(lines - 1) * columns + cx.min(columns - 1)] = true;
            }
            for (n, _) in dots.iter().enumerate().filter(|(_, on)| **on) {
                let center = pos2(
                    gr.left() + (n % columns) as f32 * XY_DOT,
                    gr.bottom() - (n / columns) as f32 * XY_DOT,
                );
                let dot = Rect::from_center_size(center, vec2(XY_DOT, XY_DOT));
                c.fill(dot.intersect(gr), color);
            }
        }
    }

    let (upper, lower) = st.thresholds(gi);
    for th in [upper, lower].into_iter().flatten() {
        if th >= v_min && th <= v_max && y_hi > y_lo {
            let line = to_screen_y(scaled(th, log), y_lo, y_hi - y_lo, gr);
            c.dotted((gr.left(), line), (gr.right(), line), theme::threshold());
        }
    }

    let lr = legend_area(rect, gr);
    let mut label = tr!(
        format!(
            "グラフ{}  {}（横軸: {}）",
            gi + 1,
            data.names[y],
            data.names[x]
        ),
        format!("Graph {}  {} (X: {})", gi + 1, data.names[y], data.names[x])
    );
    if too_many_lines {
        label += tr!(" 点が多いため線なし", " too many points for lines");
    }
    let label = fit_label(&label, lr.width(), |s| c.text_width(s, ui_font()));
    c.text_in(lr, Align2::LEFT_CENTER, &label, ui_font(), theme::label());
    let left = lr.left() + c.text_width(&label, ui_font()) + 10.0;
    let file = file_label(st.sources, data);
    if let Some(s) = fit_file_name(&file, lr.right() - left, |s| c.text_width(s, ui_font())) {
        let r = Rect::from_min_max(pos2(left, lr.top()), lr.right_bottom());
        c.text_in(r, Align2::LEFT_CENTER, &s, ui_font(), theme::axis_label());
    }
}

/// XY 表示の点の大きさと、横軸の目盛りを「自動」にするときの区切りの最小幅
const XY_DOT: f32 = 2.0;
/// XY 表示で引く線の本数の上限
const XY_MAX_SEGMENTS: usize = 50_000;
const XY_X_SPACING: f32 = 90.0;

/// XY 表示で点を順につなぐ折れ線。同じ区画（cell 四方）に続く点はまとめ、同じ区画どうしを
/// 結ぶ線は 1 回だけ引く。None の点で線を切り、上下の枠の外は切り取る。
/// 線が limit 本を超えるときは None
fn xy_paths(
    points: impl Iterator<Item = Option<Pos2>>,
    cell: f32,
    (top, bottom): (f32, f32),
    limit: usize,
) -> Option<Vec<Vec<Pos2>>> {
    let cell_of = |p: Pos2| ((p.x / cell).floor() as i32, (p.y / cell).floor() as i32);
    let mut drawn = std::collections::HashSet::new();
    let mut paths: Vec<Vec<Pos2>> = Vec::new();
    let mut last: Option<Pos2> = None;
    for p in points {
        let (Some(a), Some(b)) = (last, p) else {
            last = p;
            continue;
        };
        let (ca, cb) = (cell_of(a), cell_of(b));
        if ca == cb {
            continue;
        }
        last = p;
        if !drawn.insert((ca.min(cb), ca.max(cb))) {
            continue;
        }
        if drawn.len() > limit {
            return None;
        }
        let Some((from, to)) = clip_y((a.x, a.y), (b.x, b.y), top, bottom) else {
            continue;
        };
        let (from, to) = (pos2(from.0, from.1), pos2(to.0, to.1));
        match paths.last_mut() {
            Some(path) if path.last() == Some(&from) => path.push(to),
            _ => paths.push(vec![from, to]),
        }
    }
    Some(paths)
}

/// 見出しの置き場所。波形と重ならないよう、プロット領域の上の余白に置く
fn legend_area(row: Rect, gr: Rect) -> Rect {
    Rect::from_min_max(
        pos2(gr.left() + LEGEND_PAD, row.top()),
        pos2(gr.right() - LEGEND_PAD, gr.top() - 1.0),
    )
}

/// 見出しに並べる 1 本の線の説明
struct LegendEntry {
    color: Color32,
    label: String,
    file: Option<String>,
    /// 重ねたグラフの番号（自分の線と差分は None）。つまんで重ねから持ち出すのに使う
    graph: Option<usize>,
    /// この項目の線のグラフ番号（差分は None）。右クリックの「外す」に使う
    line: Option<usize>,
}

/// 「G1 ソース1 列名」の形の線の名前
pub fn line_label(gi: usize, src: usize, name: &str) -> String {
    tr!(
        format!("G{} ソース{} {name}", gi + 1, src + 1),
        format!("G{} Src{} {name}", gi + 1, src + 1)
    )
}

/// グラフ gi の線の説明（自分、重ねた線、差分）。「色の印 G1 ソース1 列名」を横に並べる
fn legend_entries(st: &DrawState, gi: usize) -> Vec<LegendEntry> {
    // XY 表示は見出しを自分で描き、差分も重ねない
    if st.xy(gi).is_some() {
        return Vec::new();
    }
    let series = |i: usize, color: Color32| {
        let (d, col) = st.data_col(i)?;
        Some(LegendEntry {
            color,
            label: super::state::with_unit(
                &line_label(i, st.graphs[i].src?, &d.names[col]),
                st.unit_of(i),
            ),
            file: Some(file_label(st.sources, d)),
            graph: (i != gi).then_some(i),
            line: Some(i),
        })
    };
    let own = graph_line_color(st.settings, st.graphs[gi].color);
    let mut entries: Vec<LegendEntry> = series(gi, own)
        .into_iter()
        .chain(st.overlays_on(gi).map(|oi| {
            // 列を選んでいない枠も、重ねていることが分かるように並べる
            series(oi, st.overlay_color(oi)).unwrap_or_else(|| LegendEntry {
                color: theme::label(),
                label: tr!(
                    format!("G{} 未選択", oi + 1),
                    format!("G{} not selected", oi + 1)
                ),
                file: None,
                graph: Some(oi),
                line: Some(oi),
            })
        }))
        .collect();
    if gi == 0 && st.diff_pair().is_some() {
        entries.push(LegendEntry {
            color: theme::diff(),
            label: tr!(
                format!("差分(G{}−G{})", st.diff_a + 1, st.diff_b + 1),
                format!("Diff (G{}−G{})", st.diff_a + 1, st.diff_b + 1)
            ),
            file: None,
            graph: None,
            line: None,
        });
    }
    entries
}

/// 線の色の印の長さと、印と文字・項目と項目の間
const LEGEND_MARK: f32 = 14.0;
const LEGEND_MARK_GAP: f32 = 4.0;
const LEGEND_GAP: f32 = 14.0;
/// 見出しの左右の空き、2 段目以降の高さ、段数の上限、段を増やしても残す描画欄の高さ
const LEGEND_PAD: f32 = 4.0;
const LEGEND_ROW_H: f32 = 14.0;
const LEGEND_MAX_ROWS: usize = 3;
const LEGEND_MIN_PLOT_H: f32 = 60.0;

impl LegendEntry {
    /// マウスを乗せたときの全文（ファイル名も添える）
    fn tip_text(&self) -> String {
        match &self.file {
            Some(f) => format!("{} - {f}", self.label),
            None => self.label.clone(),
        }
    }
}

/// 幅 widths の項目を 1 行に並べた幅
fn row_width(widths: &[f32]) -> f32 {
    widths.iter().sum::<f32>() + LEGEND_GAP * widths.len().saturating_sub(1) as f32
}

/// 幅 widths の項目を、幅 avail の行へ左から詰める。max_rows 行に収まらないときは、項目を均等に分ける
fn legend_rows(widths: &[f32], avail: f32, max_rows: usize) -> Vec<Range<usize>> {
    let mut rows = Vec::new();
    let (mut start, mut used) = (0, 0.0);
    for (i, &w) in widths.iter().enumerate() {
        if i > start && used + LEGEND_GAP + w > avail {
            rows.push(start..i);
            (start, used) = (i, 0.0);
        }
        used += if i == start { w } else { LEGEND_GAP + w };
    }
    if start < widths.len() {
        rows.push(start..widths.len());
    }
    if rows.len() > max_rows {
        let per = widths.len().div_ceil(max_rows);
        rows = (0..widths.len())
            .step_by(per)
            .map(|a| a..(a + per).min(widths.len()))
            .collect();
    }
    rows
}

/// 見出し 1 行の各項目の（左端, 幅）。全部は入らないときは、幅を等分する
fn legend_slots(avail: f32, widths: &[f32]) -> Vec<(f32, f32)> {
    let n = widths.len() as f32;
    let all_fit = row_width(widths) <= avail;
    let slot = (avail - LEGEND_GAP * (n - 1.0)) / n;
    let mut x = 0.0;
    widths
        .iter()
        .map(|&full| {
            let w = if all_fit { full } else { slot };
            let left = x;
            x += w + LEGEND_GAP;
            (left, w)
        })
        .collect()
}

/// 「色の印 名前 - ファイル名」を横に並べる。全部は入らないときは、幅を等分して縮める
fn draw_legend(c: &mut Canvas, area: Rect, entries: &[LegendEntry], widths: &[f32]) {
    let mark = LEGEND_MARK + LEGEND_MARK_GAP;
    let all_fit = row_width(widths) <= area.width();
    let y = area.center().y.trunc();
    for (e, (left, w)) in entries.iter().zip(legend_slots(area.width(), widths)) {
        let x = area.left() + left;
        if w < LEGEND_MARK {
            break;
        }
        c.line((x, y), (x + LEGEND_MARK, y), 3.0, e.color);
        let s = if all_fit {
            Some(e.label.clone())
        } else {
            legend_text(e, w - mark, |s| c.text_width(s, ui_font()))
        };
        if let Some(s) = s {
            let r = Rect::from_min_max(pos2(x + mark, area.top()), pos2(x + w, area.bottom()));
            c.text_in(r, Align2::LEFT_CENTER, &s, ui_font(), theme::label());
        }
    }
}

/// 説明を幅 avail に縮める（末尾を「…」にする）。1 文字も入らなければ None
fn legend_text(e: &LegendEntry, avail: f32, width: impl Fn(&str) -> f32) -> Option<String> {
    if width(&e.label) <= avail {
        return Some(e.label.clone());
    }
    let chars: Vec<char> = e.label.chars().collect();
    (1..chars.len())
        .rev()
        .map(|n| chars[..n].iter().chain(['…'].iter()).collect::<String>())
        .find(|s| width(s) <= avail)
}

/// ファイル名を幅 avail に合わせる。入らなければ真ん中を「…」にして、
/// 連番などが付く末尾と拡張子を残す。前後 1 文字ずつも残せなければ出さない
fn fit_file_name(name: &str, avail: f32, width: impl Fn(&str) -> f32) -> Option<String> {
    let full = format!("- {name}");
    if width(&full) <= avail {
        return Some(full);
    }
    let chars: Vec<char> = name.chars().collect();
    // 先頭の「.」は拡張子の区切りとみなさない
    let dot = chars.iter().rposition(|&ch| ch == '.').filter(|&i| i > 0);
    let (stem, ext) = chars.split_at(dot.unwrap_or(chars.len()));
    let ext: String = ext.iter().collect();
    let ext_len = chars.len() - stem.len();
    // n は残す文字数（拡張子を含む）
    ((ext_len + 2).max(4)..chars.len())
        .rev()
        .map(|n| {
            let rest = n - ext_len;
            format!("- {}{ext}", cut_middle(stem, rest))
        })
        .find(|s| width(s) <= avail)
}

/// keep 文字だけ残して、真ん中を「…」にする。前後に半分ずつ、奇数なら後ろを 1 文字多く
fn cut_middle(chars: &[char], keep: usize) -> String {
    let head = &chars[..keep / 2];
    let tail = &chars[chars.len() - keep.div_ceil(2)..];
    head.iter().chain(&['…']).chain(tail).collect()
}

/// 名前を幅 avail に合わせる。入らなければ真ん中を「…」にする
pub(super) fn fit_label(label: &str, avail: f32, width: impl Fn(&str) -> f32) -> String {
    if width(label) <= avail {
        return label.to_string();
    }
    let chars: Vec<char> = label.chars().collect();
    // 残せる文字数を二分探索する（長い列名で、毎回 1 文字ずつ測らない）
    let (mut fits, mut over) = (0, chars.len());
    while fits + 1 < over {
        let mid = (fits + over) / 2;
        if width(&cut_middle(&chars, mid)) <= avail {
            fits = mid;
        } else {
            over = mid;
        }
    }
    cut_middle(&chars, fits)
}

/// グラフ ti へ他のグラフを重ねて描く
pub fn draw_overlay_series(c: &mut Canvas, rect: Rect, st: &DrawState, ti: usize) {
    let overlays: Vec<(Arc<LogData>, usize, f64, f64, Color32)> = st
        .overlays_on(ti)
        .filter_map(|oi| {
            let (d, col) = st.data_col(oi)?;
            let (a, b) = st.effective_range(oi)?;
            Some((d.clone(), col, a, b, st.overlay_color(oi)))
        })
        .collect();
    if overlays.is_empty() {
        return;
    }
    let gr = st.plot_of(ti, rect);
    if gr.width() <= 0.0 || gr.height() <= 0.0 {
        return;
    }
    // 全部の線で共通の Y 範囲（正規化は線ごとの範囲を使うので持たない）
    let common = st.overlay_scale(ti);
    if common.is_none() && st.overlay_mode(ti) != OverlayMode::Normalize {
        return;
    }
    for (d, col, a, b, color) in &overlays {
        let (lo, hi) = common.unwrap_or_else(|| d.raw_min_max(*col));
        // 幅のない範囲は draw_line_series が描かない
        draw_line_series(
            c,
            gr,
            d,
            &d.cols[*col],
            d.blocks(*col),
            *a,
            *b,
            lo,
            hi,
            *color,
            None,
            None,
            st.settings.break_gaps,
            // 同じ軸を使う重ね方だけ、重ね先の尺度に合わせる
            st.overlay_mode(ti) == OverlayMode::Absolute && st.graphs[ti].log_y,
        );
    }
    // 右軸の目盛り
    match (st.overlay_mode(ti), common) {
        (OverlayMode::Normalize, _) => {
            let gh = gr.height().trunc() as i32;
            for f in st.y_fracs(ti, gr) {
                let y = gr.bottom() - frac_px(gh, f) as f32;
                let pct = 100.0 * f;
                let r = Rect::from_min_max(
                    pos2(gr.right() + 4.0, y - 10.0),
                    pos2(rect.right(), y + 10.0),
                );
                c.text_in(
                    r,
                    Align2::LEFT_CENTER,
                    &format!("{pct:.0}%"),
                    ui_font(),
                    theme::axis_label(),
                );
            }
        }
        (OverlayMode::Shared, Some((lo, hi))) => {
            draw_y_labels(
                c,
                rect,
                gr,
                lo,
                hi,
                &st.y_fracs(ti, gr),
                true,
                theme::axis_label(),
                false,
            );
        }
        _ => {}
    }
}

/// 並べ替え用のつまみの範囲（行の左上）
/// 列が狭いときは、上端の目盛りの数字に重ならないように横長にして上へ寄せる
pub fn handle_rect(row: Rect) -> Rect {
    let (top, size) = if side_margin(row.width()) < GRAPH_SIDE_MAX {
        (1.0, egui::vec2(18.0, 11.0))
    } else {
        (7.0, egui::vec2(14.0, 18.0))
    };
    Rect::from_min_size(pos2(row.left() + 3.0, row.top() + top), size)
}

/// つまみ（点を 2 列 × 3 段）
pub fn draw_handle(p: &egui::Painter, row: Rect, active: bool) {
    let r = handle_rect(row);
    let (back, dot) = if active {
        (COLOR_DROP, Color32::WHITE)
    } else {
        (theme::tip_bg(), theme::handle_dot())
    };
    p.rect_filled(r, 3.0, back);
    let wide = r.width() > r.height();
    for a in [-3.0, 3.0] {
        for b in [-5.0, 0.0, 5.0] {
            let d = if wide {
                egui::vec2(b, a)
            } else {
                egui::vec2(a, b)
            };
            p.circle_filled(r.center() + d, 1.5, dot);
        }
    }
}

/// 重ねているグループの札（「重1」など）。つまみの下に出す（見出しの文字だけだと気づきにくい）
pub fn draw_group_tag(p: &egui::Painter, row: Rect, group: usize) {
    let r = handle_rect(row);
    let text = tr!(format!("重{group}"), format!("Ov{group}"));
    let galley = p.layout_no_wrap(text, FontId::proportional(11.0), Color32::WHITE);
    let size = galley.size() + egui::vec2(6.0, 2.0);
    let tag = Rect::from_min_size(pos2(r.left(), r.bottom() + 3.0), size);
    p.rect_filled(tag, 3.0, COLOR_DROP);
    p.galley(tag.min + egui::vec2(3.0, 1.0), galley, Color32::WHITE);
}

/// 並べ替えの挿入位置の線
pub fn draw_insert_line(p: &egui::Painter, area: Rect, y: f32) {
    let y = y.clamp(area.top() + 2.0, area.bottom() - 2.0);
    p.line_segment(
        [pos2(area.left(), y), pos2(area.right(), y)],
        egui::Stroke::new(4.0, COLOR_DROP),
    );
}

/// 選んでいるグラフの枠の色（橙）
const COLOR_SELECTED: Color32 = Color32::from_rgb(235, 130, 20);

/// 選んでいるグラフの枠
pub fn draw_selected_frame(p: &egui::Painter, row: Rect) {
    p.rect_stroke(
        row.shrink(1.0),
        0.0,
        egui::Stroke::new(2.0, COLOR_SELECTED),
        egui::StrokeKind::Inside,
    );
}

/// 合体先の行を囲む（ドロップすると重ねて 1 つにまとめる）
pub fn draw_merge_frame(p: &egui::Painter, row: Rect) {
    let r = row.shrink(2.0);
    p.rect_filled(r, 0.0, COLOR_DROP.gamma_multiply(0.18));
    p.rect_stroke(
        r,
        0.0,
        egui::Stroke::new(4.0, COLOR_DROP),
        egui::StrokeKind::Inside,
    );
}

/// データ未読込時の案内
pub fn draw_drop_hint(c: &mut Canvas, area: Rect) {
    let msg = tr!(
        "CSV / TSV ファイルをドロップしてください。\n\n\
               ファイル単体・フォルダ・ZIPに対応。\n\
               連番ファイルは自動的に連結されます。",
        "Drop CSV / TSV files here.\n\nSingle files, folders and ZIP are supported.\nNumbered files are joined automatically."
    );
    // 狭い窓では、いちばん長い行が収まる大きさまで文字を縮める
    let widest = msg
        .lines()
        .map(|line| c.text_width(line, FontId::proportional(26.0)))
        .fold(0.0, f32::max);
    let size = (26.0 * ((area.width() - 24.0) / widest.max(1.0))).clamp(8.0, 26.0);
    let font = FontId::proportional(size);
    let galley = c
        .painter
        .layout(msg.to_string(), font.clone(), theme::text(), f32::INFINITY);
    // 各行を中央揃えにするため 1 行ずつ置く
    let line_h = galley.size().y / msg.lines().count().max(1) as f32;
    let total_h = line_h * msg.lines().count() as f32;
    let mut y = area.top() + (area.height() - total_h) / 2.0;
    for line in msg.lines() {
        c.text(
            pos2(area.center().x, y),
            Align2::CENTER_TOP,
            line,
            font.clone(),
            theme::text(),
        );
        y += line_h;
    }
}

/// グラフ全体（背景・区切り線・各グラフ・重ね表示）を描く
pub fn draw_all_graphs(c: &mut Canvas, area: Rect, st: &DrawState, caches: &mut DrawCaches) {
    c.fill(area, theme::btnface());
    if area.width() > 0.0 && area.height() > 0.0 && st.graph_count > 0 {
        if st.sources.is_empty() {
            draw_drop_hint(c, area);
        } else {
            for gi in 0..st.graph_count {
                let row = row_rect(area, gi, st.graphs, st.graph_count);
                if row.height() <= 0.0 {
                    continue;
                }
                draw_graph(c, row, st, gi, caches);
                if row.top() > area.top() {
                    c.line(
                        (row.left(), row.top()),
                        (row.right(), row.top()),
                        2.0,
                        theme::graph_border(),
                    );
                }
                draw_overlay_series(c, row, st, gi);
            }
            for col in 1..column_count(st.graphs, st.graph_count) {
                let x = column_rect(area, col, st.graphs, st.graph_count).left();
                c.line(
                    (x, area.top()),
                    (x, area.bottom()),
                    2.0,
                    theme::graph_border(),
                );
            }
        }
    }
    c.line(
        (area.left(), area.top()),
        (area.left(), area.bottom()),
        1.0,
        theme::separator(),
    );
}

/// 目印の縦線と番号・メモ（画像の保存にも残るよう、グラフの図形と一緒に作る）
pub fn draw_marks(c: &mut Canvas, area: Rect, st: &DrawState, marks: &[Mark]) {
    if marks.is_empty() || st.sources.is_empty() {
        return;
    }
    for gi in 0..st.graph_count {
        let row = row_rect(area, gi, st.graphs, st.graph_count);
        if row.height() <= 0.0 {
            continue;
        }
        let Some((a, b)) = st.axis_range(gi).filter(|_| st.xy(gi).is_none()) else {
            continue;
        };
        let plot = st.plot_of(gi, row);
        let w = plot.width().trunc();
        if w <= 0.0 || plot.height() <= 0.0 || b <= a {
            continue;
        }
        for (n, m) in marks.iter().enumerate() {
            // 日時と行番号は値の範囲が重ならないので、種類の違う軸には出ない
            if m.ts < a || m.ts > b {
                continue;
            }
            let x = plot.left() + ((m.ts - a) / (b - a) * f64::from(w)).trunc() as f32;
            c.dotted((x, plot.top()), (x, plot.bottom()), theme::cursor2());
            let label = format!("{} {}", n + 1, m.memo);
            let room = plot.right() - x - 3.0;
            let label = fit_label(&label, room, |s| c.text_width(s, ui_font()));
            if c.text_width(&label, ui_font()) <= room {
                c.text(
                    pos2(x + 3.0, plot.top() + 2.0),
                    Align2::LEFT_TOP,
                    &label,
                    ui_font(),
                    theme::cursor2(),
                );
            }
        }
    }
}

// ------------------------------------------------------------
// 毎フレーム重ねる要素（クロスヘア・基準点・ツールチップ・選択矩形）
// ------------------------------------------------------------

/// 条件で探した区間の仮の帯（目印と同じく、横軸が時刻か行番号のグラフすべてに出す）
pub fn draw_event_spans(p: &Painter, area: Rect, st: &DrawState, spans: &[(f64, f64)]) {
    let fill = theme::cursor2().gamma_multiply(0.22);
    for gi in 0..st.graph_count {
        let row = row_rect(area, gi, st.graphs, st.graph_count);
        let Some((a, b)) = st.axis_range(gi).filter(|_| st.xy(gi).is_none()) else {
            continue;
        };
        let plot = st.plot_of(gi, row);
        if row.height() <= 0.0 || plot.width() <= 0.0 || plot.height() <= 0.0 || b <= a {
            continue;
        }
        let to_x = |t: f64| plot.left() + ((t - a) / (b - a) * f64::from(plot.width())) as f32;
        for &(s, e) in spans {
            if e < a || s > b {
                continue;
            }
            // 1 点だけの区間も見えるよう、幅は 2 以上にする
            let x0 = to_x(s).max(plot.left());
            let x1 = to_x(e).min(plot.right()).max(x0 + 2.0);
            p.rect_filled(Rect::from_x_y_ranges(x0..=x1, plot.y_range()), 0.0, fill);
        }
    }
}

/// クロスヘア（灰の点線）
pub fn draw_crosshair(p: &Painter, gr: Rect, x: f32) {
    if x < gr.left() || x > gr.right() || gr.height() <= 0.0 {
        return;
    }
    p.extend(Shape::dashed_line(
        &[px(x.trunc(), gr.top()), px(x.trunc(), gr.bottom())],
        Stroke::new(1.0, theme::graph_border()),
        2.0,
        2.0,
    ));
}

/// デュアルカーソルの基準点（青の破線）
pub fn draw_cursor2(p: &Painter, gr: Rect, x: f32) {
    if x < gr.left() || x > gr.right() || gr.height() <= 0.0 {
        return;
    }
    p.extend(Shape::dashed_line(
        &[
            pos2(x.trunc() + 0.5, gr.top()),
            pos2(x.trunc() + 0.5, gr.bottom()),
        ],
        Stroke::new(2.0, theme::cursor2()),
        6.0,
        4.0,
    ));
}

/// しきい値を超えた回数と合計時間を、グラフの右下（横軸の目盛りの上）に出す。row_axis は行番号のデータ
pub fn draw_breach_summary(p: &Painter, row: Rect, count: usize, total_ms: f64, row_axis: bool) {
    let total = super::state::length_text(total_ms, row_axis);
    let text = tr!(
        format!("超過 {count} 回・計 {total}"),
        format!("{count} violation(s), {total} in total")
    );
    let font = FontId::proportional(12.0);
    let galley = p.layout_no_wrap(text, font, theme::threshold());
    let at = pos2(
        row.right() - galley.size().x - 8.0,
        row.bottom() - galley.size().y - 26.0,
    );
    let bg = Rect::from_min_size(at, galley.size()).expand(2.0);
    p.rect_filled(bg, 2.0, theme::plot_bg().gamma_multiply(0.85));
    p.galley(at, galley, theme::threshold());
}

/// 選択矩形（青い点線）
pub fn draw_selection(p: &Painter, r: Rect) {
    let (l, t, rr, b) = (r.left(), r.top(), r.right() - 1.0, r.bottom() - 1.0);
    let pts = [px(l, t), px(rr, t), px(rr, b), px(l, b), px(l, t)];
    p.extend(Shape::dashed_line(
        &pts,
        Stroke::new(1.0, Color32::from_rgb(0, 0, 255)),
        2.0,
        2.0,
    ));
}

/// 吹き出しの中身。見出しの行（時刻など）と、色の印・名前・値の行
#[derive(Debug, PartialEq)]
pub struct Tip {
    pub head: Vec<String>,
    pub rows: Vec<TipRow>,
}

#[derive(Debug, PartialEq)]
pub struct TipRow {
    pub color: Option<Color32>,
    pub label: String,
    pub value: String,
}

/// 指している時刻と、各グラフの値
pub fn tooltip_text(st: &DrawState, area: Rect, mouse: Pos2, cursor2: Option<f64>) -> Option<Tip> {
    let hovered = graph_index_at(area, mouse, st.graphs, st.graph_count);
    let row = row_rect(area, hovered, st.graphs, st.graph_count);
    let plot = st.plot_of(hovered, row);
    let plot_left = plot.left();
    let plot_w = plot.width().trunc();
    // 枠の外は、データの範囲にない時刻になるので出さない
    // XY 表示のグラフの上は、横位置が時刻ではない
    if plot_w <= 0.0 || area.height() <= 0.0 || !plot.contains(mouse) || st.xy(hovered).is_some() {
        return None;
    }
    let rel_x = (mouse.x - plot_left).trunc();
    // 指しているグラフと同じ範囲。データがないグラフの上では、全ソースの範囲
    let (vmin, vmax) = match st.axis_range(hovered) {
        Some(range) => range,
        None => {
            // 日時と行番号が混ざらないよう、指しているグラフと同じ種類だけで範囲を決める
            let row_axis = st.data_of(hovered).is_some_and(|d| d.is_row_axis());
            // 行番号軸の値は負なので、0 を初期値にせず最初のデータの範囲から広げる
            st.sources
                .iter()
                .filter_map(|s| s.data.as_ref())
                .filter(|d| d.is_row_axis() == row_axis)
                .filter_map(|d| Some((d.first_ts()?, d.last_ts()?)))
                .reduce(|(a, b), (c, d)| (a.min(c), b.max(d)))?
        }
    };
    if vmax <= vmin {
        return None;
    }
    let to_ts = |a: f64, b: f64| a + f64::from(rel_x) / f64::from(plot_w) * (b - a);
    let ts = to_ts(vmin, vmax);
    let row_axis = is_row_ts(ts);
    let mut head = vec![format_timestamp_ms(ts)];
    if let Some(c2) = cursor2.filter(|&c| is_row_ts(c) == row_axis) {
        let delta = (ts - c2) / 1000.0;
        let delta = if row_axis {
            tr!(format!("{delta:.0}行"), format!("{delta:.0} rows"))
        } else {
            tr!(format!("{delta:.3}秒"), format!("{delta:.3} s"))
        };
        head.push(tr!(
            format!("基準: {} (ΔT: {delta})", format_timestamp_ms(c2)),
            format!("Ref: {} (ΔT: {delta})", format_timestamp_ms(c2))
        ));
    }
    let mut rows = Vec::with_capacity(st.graph_count);
    for gi in 0..st.graph_count {
        match st.data_col(gi) {
            None => rows.push(TipRow {
                color: None,
                label: format!("G{}", gi + 1),
                value: "---".to_string(),
            }),
            Some((d, col)) => {
                let (a, b) = st.effective_range(gi).unwrap_or((vmin, vmax));
                let idx = d.find_nearest(to_ts(a, b));
                let unit = st.unit_of(gi).map_or(String::new(), |u| format!(" {u}"));
                let val = idx.map_or("---".to_string(), |i| {
                    format!("{}{unit}", fmt_g(d.cols[col][i], 4))
                });
                let delta = match (cursor2, idx) {
                    (Some(c2), Some(i)) => d
                        .find_nearest(c2)
                        .map(|j| format!(" (ΔY: {})", fmt_g(d.cols[col][i] - d.cols[col][j], 4)))
                        .unwrap_or_default(),
                    _ => String::new(),
                };
                // 指しているグラフに重なっている線は、重ねた色で描かれている
                let color = if st.overlays_on(hovered).any(|oi| oi == gi) {
                    st.overlay_color(gi)
                } else {
                    graph_line_color(st.settings, st.graphs[gi].color)
                };
                rows.push(TipRow {
                    color: Some(color),
                    label: format!("G{} {}", gi + 1, d.names[col]),
                    value: format!("{val}{delta}"),
                });
            }
        }
    }
    Some(Tip { head, rows })
}

/// 吹き出しの内側の空き、色の印と名前の間、名前と値の間、区切り線の上下の空き
const TIP_PAD: egui::Vec2 = vec2(10.0, 8.0);
const TIP_MARK_GAP: f32 = 6.0;
const TIP_VALUE_GAP: f32 = 16.0;
const TIP_RULE_H: f32 = 9.0;

/// 吹き出しを描く（影の付いた角丸の箱。マウスの右下、はみ出すなら左上へ）
pub fn draw_tooltip(p: &Painter, client: Rect, mouse: Pos2, tip: &Tip) {
    let text = |s: &str, color: Color32| p.layout_no_wrap(s.to_string(), ui_font(), color);
    let head: Vec<_> = tip
        .head
        .iter()
        .map(|s| text(s, theme::axis_label()))
        .collect();
    let values: Vec<_> = tip
        .rows
        .iter()
        .map(|r| text(&r.value, theme::text()))
        .collect();
    // 色の印がある行が 1 つでもあれば、全部の行の名前を同じ位置にそろえる
    let mark_w = if tip.rows.iter().any(|r| r.color.is_some()) {
        LEGEND_MARK + TIP_MARK_GAP
    } else {
        0.0
    };
    let max = |w: &mut dyn Iterator<Item = f32>| w.fold(0.0, f32::max);
    let value_w = max(&mut values.iter().map(|g| g.size().x));
    let value_col = if value_w > 0.0 {
        TIP_VALUE_GAP + value_w
    } else {
        0.0
    };
    // 長い名前は、値が窓の外へ出ない幅に縮める
    let label_max = client.width() - TIP_PAD.x * 2.0 - mark_w - value_col;
    let rows: Vec<_> = tip
        .rows
        .iter()
        .zip(values)
        .map(|(r, value)| {
            let label = fit_label(&r.label, label_max, |s| text(s, theme::text()).size().x);
            (r.color, text(&label, theme::text()), value)
        })
        .collect();
    let label_w = max(&mut rows.iter().map(|r| r.1.size().x));
    let inner_w = max(&mut head.iter().map(|g| g.size().x)).max(mark_w + label_w + value_col);
    let rule_h = if head.is_empty() || rows.is_empty() {
        0.0
    } else {
        TIP_RULE_H
    };
    let inner_h = head.iter().map(|g| g.size().y).sum::<f32>()
        + rule_h
        + rows.iter().map(|r| r.1.size().y).sum::<f32>();
    let size = vec2(inner_w, inner_h) + TIP_PAD * 2.0;

    let mut x = mouse.x + 14.0;
    let mut y = mouse.y + 8.0;
    if x + size.x > client.right() {
        x = mouse.x - size.x - 8.0;
    }
    if y + size.y > client.bottom() {
        y = mouse.y - size.y - 4.0;
    }
    x = x.max(client.left());
    y = y.max(client.top());
    let r = Rect::from_min_size(pos2(x.round(), y.round()), size);
    let shadow = egui::Shadow {
        offset: [0, 3],
        blur: 10,
        spread: 0,
        color: Color32::from_black_alpha(60),
    };
    p.add(shadow.as_shape(r, 6.0));
    p.rect_filled(r, 6.0, theme::tip_bg());
    p.rect_stroke(
        r,
        6.0,
        Stroke::new(1.0, theme::separator()),
        egui::StrokeKind::Inside,
    );

    let inner = r.shrink2(TIP_PAD);
    let mut y = inner.top();
    for g in head {
        let h = g.size().y;
        p.galley(pos2(inner.left(), y), g, theme::axis_label());
        y += h;
    }
    if rule_h > 0.0 {
        let line_y = (y + rule_h / 2.0).floor() + 0.5;
        p.line_segment(
            [pos2(inner.left(), line_y), pos2(inner.right(), line_y)],
            Stroke::new(1.0, theme::separator()),
        );
        y += rule_h;
    }
    for (color, label, value) in rows {
        let h = label.size().y;
        if let Some(color) = color {
            let mid = (y + h / 2.0).round();
            p.line_segment(
                [
                    pos2(inner.left(), mid),
                    pos2(inner.left() + LEGEND_MARK, mid),
                ],
                Stroke::new(3.0, color),
            );
        }
        p.galley(pos2(inner.left() + mark_w, y), label, theme::text());
        p.galley(
            pos2(inner.right() - value.size().x, y),
            value,
            theme::text(),
        );
        y += h;
    }
}

#[cfg(test)]
mod axis_tests {
    use super::{auto_axis, fit_file_name, fit_label};

    #[test]
    fn file_name_is_shortened_to_fit() {
        // 1 文字を幅 1 とする
        let w = |s: &str| s.chars().count() as f32;
        let fit = |avail| fit_file_name("sample_10k.csv", avail, w);
        assert_eq!(fit(16.0).as_deref(), Some("- sample_10k.csv"));
        assert_eq!(fit(15.0).as_deref(), Some("- samp…_10k.csv"));
        assert_eq!(fit(11.0).as_deref(), Some("- sa…0k.csv"));
        assert_eq!(fit(9.0).as_deref(), Some("- s…k.csv"));
        assert_eq!(fit(8.0), None);
        // 拡張子が無い名前と、日本語の名前
        assert_eq!(
            fit_file_name("abcdefgh", 8.0, w).as_deref(),
            Some("- ab…fgh")
        );
        assert_eq!(
            fit_file_name("測定データ_02.csv", 12.0, w).as_deref(),
            Some("- 測定…_02.csv")
        );
    }

    #[test]
    fn long_label_is_cut_in_the_middle() {
        let w = |s: &str| s.chars().count() as f32;
        assert_eq!(fit_label("G1 volt", 7.0, w), "G1 volt");
        assert_eq!(fit_label("G1 CH00100000(G2)", 12.0, w), "G1 CH…00(G2)");
        assert_eq!(fit_label("温度センサー_01", 6.0, w), "温度…_01");
        assert_eq!(fit_label("abc", 0.5, w), "…");
    }

    #[test]
    fn narrow_plot_uses_short_labels() {
        let t = 1_700_000_000_000.0;
        let hour = 3_600_000.0;
        // 広ければ日付と秒まで、狭ければ時と分だけ
        assert_eq!(
            auto_axis(t, t + hour, 900.0, 5, 500.0),
            ("%#m/%#d %#H:%M:%S", 5)
        );
        assert_eq!(auto_axis(t, t + hour, 130.0, 5, 500.0), ("%#H:%M:%S", 2));
        assert_eq!(auto_axis(t, t + hour, 64.0, 5, 500.0), ("%#H:%M", 1));
        assert_eq!(auto_axis(t, t + hour, 30.0, 5, 500.0), ("%#H:%M", 0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(samples: &[(usize, f64)], break_gaps: bool) -> Vec<bool> {
        let mut bins = Binner::new(4, break_gaps);
        for &(p, v) in samples {
            bins.add(p, v);
        }
        bins.out.broken
    }

    #[test]
    fn block_summaries_give_the_same_columns() {
        let n = 20_000;
        // 欠けが塊の境目や中、塊全体にかかるようにする
        let v: Vec<f64> = (0..n)
            .map(|i| {
                let gap = i % 1000 < 3 || (5000..6000).contains(&i) || i % 511 == 0;
                if gap {
                    f64::NAN
                } else {
                    f64::from((i * 37) % 101)
                }
            })
            .collect();
        let d = data(0.0, &v);
        for (t_min, t_max, width) in [(0.0, 2.0e7, 7), (123_000.0, 9.0e6, 40), (0.0, 2.0e7, 900)] {
            for break_gaps in [false, true] {
                let bins = |blocks: &[Block]| {
                    let mut b = Binner::new(width + 1, break_gaps);
                    let rows = d.lower_bound(t_min)..d.upper_bound(t_max);
                    b.add_rows(rows, &d.ts, &d.cols[0], blocks, |t| {
                        ((t - t_min) / (t_max - t_min) * width as f64) as usize
                    });
                    (b.out.min, b.out.max, b.out.first, b.out.last, b.out.broken)
                };
                assert_eq!(bins(d.blocks(0)), bins(&[]));
            }
        }
    }

    #[test]
    fn xy_view_is_off_while_the_graph_is_merged() {
        let (sources, mut graphs) = merged(1_000_000.0);
        let settings = DisplaySettings::default();
        graphs[0].x_col = Some(0);
        graphs[1].x_col = Some(0);
        assert!(state(&sources, &graphs, &settings).xy(0).is_none());
        assert!(state(&sources, &graphs, &settings).xy(1).is_none());
        graphs[1].overlay = false;
        assert!(state(&sources, &graphs, &settings).xy(0).is_some());
        // 列がなくなったときは時刻の横軸
        graphs[0].x_col = Some(99);
        assert!(state(&sources, &graphs, &settings).xy(0).is_none());
    }

    #[test]
    fn xy_points_are_joined_in_order() {
        let at = |x: f32, y: f32| Some(pos2(x, y));
        let run = |points: &[Option<Pos2>], limit| {
            xy_paths(points.iter().copied(), 2.0, (0.0, 100.0), limit)
        };
        // 同じ区画の点はまとめ、欠けた点で線を切る
        let got = run(
            &[
                at(0.0, 0.0),
                at(0.5, 0.5),
                at(10.0, 0.0),
                None,
                at(20.0, 0.0),
                at(30.0, 0.0),
            ],
            10,
        )
        .unwrap();
        assert_eq!(got.len(), 2);
        assert_eq!(got[0], vec![pos2(0.0, 0.0), pos2(10.0, 0.0)]);
        // 往復して同じ所を通る線は 1 回だけ
        let back = [at(0.0, 0.0), at(10.0, 0.0), at(0.0, 0.0), at(10.0, 0.0)];
        assert_eq!(run(&back, 1).unwrap().len(), 1);
        // 枠の外は切り取る
        let out = run(&[at(0.0, 50.0), at(10.0, 150.0)], 10).unwrap();
        assert_eq!(out[0], vec![pos2(0.0, 50.0), pos2(5.0, 100.0)]);
        // 多すぎるときは引かない
        assert!(run(&[at(0.0, 0.0), at(10.0, 0.0), at(20.0, 0.0)], 1).is_none());
    }

    #[test]
    fn moving_average_skips_missing_values() {
        let nan = f64::NAN;
        let out = moving_average(&[2.0, 4.0, nan, 8.0, 10.0, 12.0], 3);
        // 欠けた所は欠けたまま。その後ろは、範囲内にある値だけで平均する
        assert!(out[2].is_nan());
        assert_eq!([out[0], out[1]], [2.0, 3.0]);
        assert_eq!([out[3], out[4], out[5]], [6.0, 9.0, 10.0]);
    }

    #[test]
    fn line_does_not_go_back_where_a_column_holds_several_rows() {
        let gr = Rect::from_min_max(pos2(0.0, 0.0), pos2(12.0, 1000.0));
        let painter = Painter::new(
            test_ctx().clone(),
            egui::LayerId::background(),
            Rect::EVERYTHING,
        );
        let heights = |values: Vec<f64>| {
            let d = data(0.0, &values);
            let mut c = Canvas::new(&painter);
            let (t_max, color) = (d.last_ts().unwrap(), Color32::BLACK);
            draw_line_series(
                &mut c,
                gr,
                &d,
                &d.cols[0],
                d.blocks(0),
                0.0,
                t_max,
                0.0,
                100.0,
                color,
                None,
                None,
                false,
                false,
            );
            c.shapes
                .iter()
                .flat_map(|s| match s {
                    Shape::Path(p) => p.points.iter().map(|q| q.y).collect(),
                    Shape::LineSegment { points, .. } => points.map(|q| q.y).to_vec(),
                    _ => Vec::new(),
                })
                .collect::<Vec<_>>()
        };
        // 画面の y は下向き。下がる線は y が減らず、上がる線は y が増えない
        let falling = heights((0..30).rev().map(f64::from).collect());
        assert!(falling.windows(2).all(|w| w[0] <= w[1]), "{falling:?}");
        let rising = heights((0..30).map(f64::from).collect());
        assert!(rising.windows(2).all(|w| w[0] >= w[1]), "{rising:?}");
        // Y 範囲の外は描かない（端に貼り付けると、値が頭打ちしたように見える）
        assert_eq!(heights(vec![200.0; 30]), Vec::<f32>::new());
        assert_eq!(heights(vec![-200.0; 30]), Vec::<f32>::new());
        // 範囲をまたぐ線は、端との交点で切る
        let crossing = heights((0..30).map(|i| f64::from(i) * 10.0 - 50.0).collect());
        let (top, bottom) = (gr.top() + 0.5, gr.bottom() + 0.5);
        assert!(crossing.iter().all(|&y| (top..=bottom).contains(&y)));
        assert!(crossing.contains(&top) && crossing.contains(&bottom));
    }

    #[test]
    fn line_breaks_only_where_a_column_follows_a_gap() {
        let nan = f64::NAN;
        let gap = [(0, 1.0), (1, nan), (2, 2.0), (3, 3.0)];
        assert_eq!(run(&gap, true), [false, false, true, false]);
        assert_eq!(run(&gap, false), [false; 4]);
        // 同じ列の中で終わる欠けは切らない
        let inside = [(0, 1.0), (0, nan), (0, 2.0), (1, 3.0)];
        assert_eq!(run(&inside, true), [false; 4]);
        // 列の終わりの欠けは、次の列の手前で切る
        let tail = [(0, 1.0), (0, nan), (1, 2.0)];
        assert_eq!(run(&tail, true), [false, true, false, false]);
    }

    #[test]
    fn line_stays_broken_when_the_column_has_another_gap() {
        let nan = f64::NAN;
        let s = [(0, 1.0), (1, nan), (2, 2.0), (2, nan), (2, 3.0)];
        assert_eq!(run(&s, true), [false, false, true, false]);
    }

    fn data(t0: f64, v: &[f64]) -> Arc<LogData> {
        let ts = (0..v.len()).map(|i| t0 + i as f64 * 1000.0).collect();
        Arc::new(LogData::new(
            "a.csv".into(),
            ts,
            vec![v.to_vec()],
            vec!["v".into()],
        ))
    }

    #[test]
    fn diff_gets_its_own_scale_column_beside_the_overlay_scale() {
        let sources = [Source {
            id: 1,
            data: Some(data(0.0, &[1.0, 2.0])),
            ..Source::default()
        }];
        let mut graphs = vec![GraphState::default(); 2];
        for g in &mut graphs {
            (g.src, g.col) = (Some(0), Some(0));
        }
        graphs[1].overlay = true;
        let settings = DisplaySettings::default();
        let width = |mode, diff_enabled| {
            // 重複スケールは重ね先（グラフ 1）が持つ
            let mut graphs = graphs.clone();
            graphs[0].overlay_mode = mode;
            let st = DrawState {
                sources: &sources,
                graphs: &graphs,
                graph_count: 2,
                settings: &settings,
                outlier_sigma: 3.0,
                diff_enabled,
                diff_a: 0,
                diff_b: 1,
                sync_time: false,
                sync_timescale: false,
                ctx: test_ctx(),
                thinned: &[],
            };
            let row = Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 300.0));
            st.plot_of(0, row).width()
        };
        let normal = width(OverlayMode::Shared, false);
        assert_eq!(width(OverlayMode::Shared, true), normal - GRAPH_SIDE_MAX);
        assert_eq!(width(OverlayMode::Normalize, true), normal - GRAPH_SIDE_MAX);
        // 絶対値統一は重ね側の右軸がないので、詰めない
        assert_eq!(width(OverlayMode::Absolute, true), normal);
    }

    #[test]
    fn legend_shows_only_the_name_and_shortens_it() {
        let w = |s: &str| s.chars().count() as f32;
        let e = LegendEntry {
            graph: None,
            line: Some(1),
            color: Color32::BLACK,
            label: "G2 volt".into(),
            file: Some("sample_10k.csv".into()),
        };
        let fit = |avail| legend_text(&e, avail, w);
        // ファイル名は見出しに出さず、マウスを乗せたときの全文にだけ入れる
        assert_eq!(fit(40.0).as_deref(), Some("G2 volt"));
        assert_eq!(e.tip_text(), "G2 volt - sample_10k.csv");
        assert_eq!(fit(8.0).as_deref(), Some("G2 volt"));
        assert_eq!(fit(4.0).as_deref(), Some("G2 …"));
        assert_eq!(fit(1.0), None);
    }

    #[test]
    fn legend_wraps_to_rows_and_lowers_only_that_plot() {
        assert_eq!(
            legend_rows(&[40.0, 40.0], 100.0, 3),
            vec![Range { start: 0, end: 2 }]
        );
        assert_eq!(legend_rows(&[60.0, 60.0, 30.0], 120.0, 3), [0..1, 1..3]);
        // 段が足りないときは均等に分ける
        assert_eq!(legend_rows(&[90.0; 5], 100.0, 2), [0..3, 3..5]);
        assert_eq!(legend_rows(&[], 100.0, 3), Vec::<Range<usize>>::new());

        let sources = [Source {
            id: 1,
            data: Some(data(0.0, &[1.0, 2.0])),
            ..Source::default()
        }];
        let mut graphs = vec![GraphState::default(); 3];
        for g in &mut graphs {
            (g.src, g.col) = (Some(0), Some(0));
        }
        (graphs[1].overlay, graphs[2].overlay) = (true, true);
        let settings = DisplaySettings::default();
        let st = state(&sources, &graphs, &settings);
        let size = |w, h| Rect::from_min_size(pos2(0.0, 0.0), vec2(w, h));
        let top = |gi, w, h| st.plot_of(gi, size(w, h)).top();
        assert_eq!(top(0, 900.0, 300.0), GRAPH_MT);
        assert_eq!(top(0, 240.0, 300.0), GRAPH_MT + 2.0 * LEGEND_ROW_H);
        // 重ね先でないグラフと、低いグラフは変えない
        assert_eq!(top(1, 240.0, 300.0), GRAPH_MT);
        assert_eq!(top(0, 240.0, 100.0), GRAPH_MT);
    }

    #[test]
    fn single_color_still_tells_overlaid_lines_apart() {
        let sources = [Source {
            id: 1,
            data: Some(data(0.0, &[1.0, 2.0])),
            ..Source::default()
        }];
        let mut graphs = vec![GraphState::default(); 3];
        for (i, g) in graphs.iter_mut().enumerate() {
            (g.src, g.col, g.color) = (Some(0), Some(0), i);
        }
        (graphs[1].overlay, graphs[2].overlay) = (true, true);
        let settings = DisplaySettings {
            color: super::super::state::ColorPreset::Single(1),
            ..Default::default()
        };
        let st = state(&sources, &graphs, &settings);
        let base = graph_line_color(&settings, 0);
        let (a, b) = (st.overlay_color(1), st.overlay_color(2));
        assert!(a != base && b != base && a != b);
        // グラフ別配色は、そのグラフの色のまま
        let settings = DisplaySettings::default();
        let st = state(&sources, &graphs, &settings);
        assert_eq!(st.overlay_color(2), graph_line_color(&settings, 2));
    }

    #[test]
    fn flat_difference_still_has_a_drawable_range() {
        let a = data(0.0, &[5.0, 5.0]);
        let (_, lo, hi) = diff_values(&a, 0, &a, 0);
        assert!(lo < 0.0 && hi > 0.0, "{lo} {hi}");
    }

    #[test]
    fn tooltip_time_follows_the_graph_under_the_mouse() {
        let t0 = 1_700_000_000_000.0;
        let hour = 3_600_000.0;
        let pair = |t: f64| {
            Arc::new(LogData::new(
                "a.csv".into(),
                vec![t, t + hour],
                vec![vec![1.0, 2.0]],
                vec!["v".into()],
            ))
        };
        let sources = [
            Source {
                id: 1,
                data: Some(pair(t0)),
                ..Source::default()
            },
            Source {
                id: 2,
                data: Some(pair(t0 + 2.0 * hour)),
                ..Source::default()
            },
        ];
        let mut graphs = vec![GraphState::default(); 1];
        graphs[0].src = Some(0);
        graphs[0].col = Some(0);
        let settings = DisplaySettings::default();
        let st = state(&sources, &graphs, &settings);
        let area = Rect::from_min_size(pos2(0.0, 0.0), vec2(1000.0, 400.0));
        let mouse = plot_rect(row_rect(area, 0, &graphs, 1)).center();
        let tip = tooltip_text(&st, area, mouse, None).unwrap();
        assert_eq!(tip.head, [format_timestamp_ms(t0 + hour / 2.0)]);
        // 枠の外（目盛りの余白）は、データの範囲外の時刻になるので出さない
        let gr = st.plot_of(0, row_rect(area, 0, &graphs, 1));
        for p in [
            pos2(gr.left() - 10.0, mouse.y),
            pos2(gr.right() + 2.0, mouse.y),
            pos2(mouse.x, gr.top() - 2.0),
            pos2(mouse.x, gr.bottom() + 2.0),
        ] {
            assert_eq!(tooltip_text(&st, area, p, None), None, "{p:?}");
        }
    }

    fn state<'a>(
        sources: &'a [Source],
        graphs: &'a [GraphState],
        settings: &'a DisplaySettings,
    ) -> DrawState<'a> {
        DrawState {
            sources,
            graphs,
            graph_count: graphs.len(),
            settings,
            outlier_sigma: 1.0,
            diff_enabled: false,
            diff_a: 0,
            diff_b: 1,
            sync_time: false,
            sync_timescale: false,
            ctx: test_ctx(),
            thinned: &[],
        }
    }

    /// 文字の幅を測れる画面（1 フレーム回すと、フォントが使える）
    fn test_ctx() -> &'static egui::Context {
        static CTX: std::sync::LazyLock<egui::Context> = std::sync::LazyLock::new(|| {
            let ctx = egui::Context::default();
            // 描かないので、文字の画像の更新は捨てる（捨てると明示しないと panic する）
            ctx.run_ui(Default::default(), |_| {})
                .textures_delta
                .clear();
            ctx
        });
        &CTX
    }

    #[test]
    fn tooltip_keeps_the_value_inside_the_window_with_a_long_name() {
        let client = Rect::from_min_size(pos2(0.0, 0.0), vec2(300.0, 200.0));
        let tip = Tip {
            head: Vec::new(),
            rows: vec![TipRow {
                color: Some(Color32::BLACK),
                label: format!("G1 CH001{}", "0".repeat(200)),
                value: "95.9".to_string(),
            }],
        };
        let mut out = test_ctx().run_ui(Default::default(), |ui| {
            let p = ui.painter().with_clip_rect(client);
            draw_tooltip(&p, client, pos2(150.0, 100.0), &tip);
        });
        out.textures_delta.clear();
        let texts: Vec<(String, f32)> = out
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                Shape::Text(t) => Some((t.galley.text().to_string(), t.pos.x + t.galley.size().x)),
                _ => None,
            })
            .collect();
        assert_eq!(texts.len(), 2, "{texts:?}");
        for (text, right) in &texts {
            assert!(*right <= client.right(), "{text} が窓の外 ({right})");
        }
        assert!(texts[0].0.contains('…'), "{texts:?}");
        assert!(texts[0].0.starts_with("G1 CH") && texts[0].0.ends_with('0'));
    }

    /// 0〜100 秒のグラフ 1 に、非表示にして重ねたグラフ 2（t0 から同じ長さ）
    fn merged(t0: f64) -> (Vec<Source>, Vec<GraphState>) {
        let values: Vec<f64> = (0..101).map(f64::from).collect();
        let sources = [0.0, t0]
            .iter()
            .enumerate()
            .map(|(i, &t)| Source {
                id: i as u64,
                data: Some(data(t, &values)),
                ..Source::default()
            })
            .collect();
        let mut graphs = vec![GraphState::default(); 2];
        for (i, g) in graphs.iter_mut().enumerate() {
            g.src = Some(i);
            g.col = Some(0);
        }
        assert!(super::super::state::merge_graph(&mut graphs, 1, 0));
        (sources, graphs)
    }

    #[test]
    fn every_line_gets_a_legend_entry_with_graph_and_source_numbers() {
        let (sources, mut graphs) = merged(0.0);
        let settings = DisplaySettings::default();
        let name = |st: &DrawState| {
            let (d, c) = st.data_col(0).unwrap();
            d.names[c].clone()
        };
        let st = state(&sources, &graphs, &settings);
        let n = name(&st);
        let entries = legend_entries(&st, 0);
        let labels: Vec<&str> = entries.iter().map(|e| e.label.as_str()).collect();
        assert_eq!(
            labels,
            [
                tr!(format!("G1 ソース1 {n}"), format!("G1 Src1 {n}")),
                tr!(format!("G2 ソース2 {n}"), format!("G2 Src2 {n}")),
            ]
        );
        // 外すのに使う番号は、自分の線にも重ねた線にも付く
        let lines: Vec<_> = entries.iter().map(|e| e.line).collect();
        assert_eq!(lines, [Some(0), Some(1)]);
        // 線が 1 本だけのグラフにも出す
        graphs[1].overlay = false;
        let st = state(&sources, &graphs, &settings);
        assert_eq!(legend_entries(&st, 0).len(), 1);
    }

    #[test]
    fn merged_graph_follows_the_zoom_of_its_target() {
        let (sources, mut graphs) = merged(1_000_000.0);
        let settings = DisplaySettings::default();
        (graphs[0].view_min, graphs[0].view_max) = (20_000.0, 40_000.0);
        // 期間が違えば、それぞれのデータの中の同じ割合の区間
        let st = state(&sources, &graphs, &settings);
        assert_eq!(st.effective_range(1), Some((1_020_000.0, 1_040_000.0)));
        // 日時同期中は同じ日時
        let mut st = state(&sources, &graphs, &settings);
        st.sync_time = true;
        assert_eq!(st.effective_range(1), Some((20_000.0, 40_000.0)));
        // 重ね先が全体表示なら、全体
        (graphs[0].view_min, graphs[0].view_max) = (0.0, 0.0);
        (graphs[1].view_min, graphs[1].view_max) = (1_010_000.0, 1_030_000.0);
        let st = state(&sources, &graphs, &settings);
        assert_eq!(st.effective_range(1), Some((1_000_000.0, 1_100_000.0)));
    }

    #[test]
    fn unselected_target_uses_the_range_of_its_overlay() {
        let (sources, mut graphs) = merged(1_000_000.0);
        let settings = DisplaySettings::default();
        graphs[0].col = None;
        // 操作（ズーム・基準点）で使う範囲が、画面の横軸と一致する
        for src in [Some(0), None] {
            graphs[0].src = src;
            let st = state(&sources, &graphs, &settings);
            assert_eq!(st.range_with_fallback(0), Some((1_000_000.0, 1_100_000.0)));
            assert_eq!(st.axis_range(0), st.range_with_fallback(0));
        }
        // ソースを選んでいない重ね先でも、ズームに重ねた線が追従する
        (graphs[0].view_min, graphs[0].view_max) = (1_020_000.0, 1_040_000.0);
        let st = state(&sources, &graphs, &settings);
        assert_eq!(st.axis_range(0), Some((1_020_000.0, 1_040_000.0)));
    }

    #[test]
    fn overlaid_line_is_drawn_on_its_frame() {
        let (sources, graphs) = merged(0.0);
        let settings = DisplaySettings::default();
        assert!(state(&sources, &graphs, &settings).is_drawn(1));
    }

    #[test]
    fn fixed_y_range_applies_to_overlaid_lines_too() {
        let (sources, mut graphs) = merged(0.0);
        let settings = DisplaySettings::default();
        graphs[0].ymin_text = "0".into();
        graphs[0].ymax_text = "1000".into();
        let st = state(&sources, &graphs, &settings);
        assert_eq!(st.absolute_scale(0), Some((0.0, 1000.0)));
    }

    #[test]
    fn one_sided_y_range_keeps_the_other_side_automatic() {
        let (sources, mut graphs) = merged(0.0);
        let settings = DisplaySettings::default();
        let (lo, hi) = state(&sources, &graphs, &settings).y_range(0);
        graphs[0].ymin_text = (lo - 9.0).to_string();
        assert_eq!(
            state(&sources, &graphs, &settings).y_range(0),
            (lo - 9.0, hi)
        );
        graphs[0].ymin_text.clear();
        graphs[0].ymax_text = (hi + 9.0).to_string();
        assert_eq!(
            state(&sources, &graphs, &settings).y_range(0),
            (lo, hi + 9.0)
        );
        // 自動の範囲より外の値だけを入れたときは、自動の幅を保つ
        graphs[0].ymax_text = (lo - 100.0).to_string();
        assert_eq!(
            state(&sources, &graphs, &settings).y_range(0),
            (lo - 100.0 - (hi - lo), lo - 100.0)
        );
    }

    #[test]
    fn hovering_a_shortened_legend_shows_every_line_in_full() {
        let (sources, graphs) = merged(0.0);
        let settings = DisplaySettings::default();
        let st = state(&sources, &graphs, &settings);
        // 全部読める幅では出さない
        let area = Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 300.0));
        let row = row_rect(area, 0, &graphs, st.graph_count);
        let gr = st.plot_of(0, row);
        assert_eq!(
            st.legend_tip(area, pos2(gr.center().x, gr.top() - 3.0)),
            None
        );
        let area = Rect::from_min_size(Pos2::ZERO, vec2(150.0, 300.0));
        let row = row_rect(area, 0, &graphs, st.graph_count);
        let gr = st.plot_of(0, row);
        let want: Vec<String> = legend_entries(&st, 0)
            .iter()
            .map(LegendEntry::tip_text)
            .collect();
        assert_eq!(want.len(), 2);
        let tip = st.legend_tip(area, pos2(gr.center().x, gr.top() - 3.0));
        let labels: Vec<String> = tip.unwrap().rows.into_iter().map(|r| r.label).collect();
        assert_eq!(labels, want);
        assert_eq!(st.legend_tip(area, gr.center()), None);
    }

    #[test]
    fn overlay_on_an_unselected_graph_gets_axes_and_a_legend() {
        let (sources, mut graphs) = merged(0.0);
        graphs[0].col = None;
        let settings = DisplaySettings::default();
        let st = state(&sources, &graphs, &settings);
        let (d, col) = st.data_col(1).unwrap();
        assert_eq!(st.y_range(0), d.raw_min_max(col));
        assert_eq!(st.axis_range(0), st.effective_range(1));
        assert_eq!(legend_entries(&st, 0).len(), 1);
    }

    #[test]
    fn legend_lists_overlaid_graphs_without_a_column() {
        let (sources, mut graphs) = merged(0.0);
        graphs[1].col = None;
        let settings = DisplaySettings::default();
        let st = state(&sources, &graphs, &settings);
        let labels: Vec<String> = legend_entries(&st, 0)
            .into_iter()
            .map(|e| e.label)
            .collect();
        assert_eq!(labels.len(), 2);
        assert_eq!(labels[1], tr!("G2 未選択", "G2 not selected"));
    }

    #[test]
    fn tooltip_rows_use_the_color_of_the_line_under_the_mouse() {
        let (sources, graphs) = merged(0.0);
        let settings = DisplaySettings {
            color: super::super::state::ColorPreset::Single(0),
            ..DisplaySettings::default()
        };
        let st = state(&sources, &graphs, &settings);
        let area = Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 300.0));
        let mouse = st
            .plot_of(0, row_rect(area, 0, &graphs, st.graph_count))
            .center();
        let rows = tooltip_text(&st, area, mouse, None).unwrap().rows;
        let colors: Vec<_> = rows.iter().map(|r| r.color).collect();
        // 単色の設定でも、重ねた線の行は線と同じ別の色になる
        assert_eq!(
            colors,
            [
                Some(graph_line_color(&settings, 0)),
                Some(st.overlay_color(1))
            ]
        );
        assert_eq!(rows[1].label, "G2 v");
        assert!(!rows[1].value.is_empty());
    }

    #[test]
    fn jump_uses_the_outlier_thresholds() {
        let mut values = vec![0.0; 100];
        values[80] = 50.0;
        let sources = [Source {
            id: 1,
            data: Some(data(0.0, &values)),
            ..Source::default()
        }];
        let mut graphs = vec![GraphState::default(); 1];
        graphs[0].src = Some(0);
        graphs[0].col = Some(0);
        graphs[0].outlier = true;
        (graphs[0].view_min, graphs[0].view_max) = (0.0, 10_000.0);
        let settings = DisplaySettings::default();
        let st = state(&sources, &graphs, &settings);
        assert_eq!(st.next_breach(0, true), Some((80_000.0, 10_000.0)));
    }

    #[test]
    fn cached_values_are_not_reused_for_new_data() {
        let mut slot = None;
        // 解放した場所に次のデータが置かれても、前の値を返さない
        for i in 0..100 {
            let v = f64::from(i);
            let new = data(0.0, &[v, v, v]);
            assert_eq!(cached_movavg(&mut slot, &new, 0, 2)[2], v, "{i} 回目");
        }
    }
    #[test]
    fn auto_time_labels_fill_the_width_and_keep_the_date_apart() {
        use hayanami::core::time::parse_datetime_to_ms as ms;
        let text = |from: &str, to: &str, w: f32| {
            let (labels, date) =
                auto_time_labels(ms(from.as_bytes()), ms(to.as_bytes()), w).unwrap();
            let labels: Vec<String> = labels.into_iter().map(|(_, s)| s).collect();
            (labels.join(" "), date)
        };
        let day = Some("9/14".to_string());
        assert_eq!(
            text("2026/09/14 12:44:39", "2026/09/14 12:46:59", 231.0),
            ("12:45 :30 12:46 :30".to_string(), day.clone())
        );
        assert_eq!(
            text("2026/09/14 12:44:15", "2026/09/14 12:44:55", 200.0),
            ("12:44:20 :30 :40 :50".to_string(), day.clone())
        );
        // 日をまたぐ所は日付を書く。日単位の間隔では左下の日付は要らない
        assert_eq!(
            text("2026/09/14 22:00:00", "2026/09/15 02:00:00", 300.0).0,
            "22:00 23:00 9/15 1:00 2:00"
        );
        assert_eq!(
            text("2026/09/14 00:00:00", "2026/09/17 00:00:00", 200.0),
            ("9/14 9/15 9/16 9/17".to_string(), None)
        );
        assert!(auto_time_labels(0.0, 1000.0, 10.0).is_none());
    }

    #[test]
    fn auto_axis_shows_milliseconds_below_a_second() {
        let t = 1_700_000_000_000.0;
        // 区切りが 0.5 秒以下になる幅では、同じ秒が並ぶのでミリ秒まで出す
        assert_eq!(
            auto_axis(t, t + 1_200.0, 1300.0, 16, 500.0).0,
            "%#m/%#d %#H:%M:%S.%f"
        );
        // 1 秒ずつ区切れる幅では出さない
        assert_eq!(
            auto_axis(t, t + 60_000.0, 1300.0, 16, 500.0).0,
            "%#m/%#d %#H:%M:%S"
        );
        // 本数を指定して等分する時は、区切りが 1 秒未満なら出す
        assert_eq!(
            auto_axis(t, t + 4_000.0, 1300.0, 5, 1000.0).0,
            "%#m/%#d %#H:%M:%S.%f"
        );
        // 1ms より細かくは区切らない（同じ時刻が並ばないようにする）
        assert_eq!(auto_axis(t, t + 1.0, 1300.0, 16, 500.0).1, 1);
    }
    #[test]
    fn edge_value_joins_the_points_outside_the_window() {
        let nan = f64::NAN;
        let ts = [0.0, 10.0, 20.0, 30.0];
        let v = [0.0, 100.0, nan, 300.0];
        // 端は、外側の点と内側の点を結んだ線の上の値（2 行目が端より後ろの最初の行）
        assert_eq!(edge_value(&ts, &v, &[], 5.0, 1, false), Some(50.0));
        // 値がない行は飛ばして結ぶ。線を切る設定では結ばない
        assert_eq!(edge_value(&ts, &v, &[], 25.0, 3, false), Some(250.0));
        assert_eq!(edge_value(&ts, &v, &[], 25.0, 3, true), None);
        // データの前後には線を延ばさない
        assert_eq!(edge_value(&ts, &v, &[], -5.0, 0, false), None);
        assert_eq!(edge_value(&ts, &v, &[], 35.0, 4, false), None);
    }

    #[test]
    fn skipping_empty_blocks_finds_the_same_values() {
        // 値のない塊が続く列で、飛ばしても 1 行ずつ探すのと同じ行になる
        let mut v = vec![f64::NAN; BLOCK_ROWS * 4 + 3];
        for i in [3, BLOCK_ROWS * 3 + 5, BLOCK_ROWS * 4 + 1] {
            v[i] = 1.0;
        }
        let d = data(0.0, &v);
        for at in 0..=v.len() {
            let before = (0..at).rev().find(|&i| v[i].is_finite());
            let after = (at..v.len()).find(|&i| v[i].is_finite());
            assert_eq!(last_finite_before(&v, d.blocks(0), at), before, "{at}");
            assert_eq!(first_finite_from(&v, d.blocks(0), at), after, "{at}");
        }
    }
}
