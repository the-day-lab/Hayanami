//! 散布図で 3 列以上を扱う見せ方（色で表す・Y を重ねる・総当たり・3D）

use super::geom::{clip_segment, draw_line, pad_range};
use super::{
    AxisText, Output, SubWin, axis_labels, empty_message, frame_and_grid, index_of, plot_area,
    sub_ticks, wheel_delta, zoom_input,
};
use crate::gui::graph::{fit_label, ui_font};
use crate::gui::state::Source;
use crate::gui::theme;
use egui::{
    Align2, Color32, Painter, PointerButton, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2,
};
use hayanami::core::analysis::MultiResult;
use hayanami::core::data::LogData;
use hayanami::core::numfmt::fmt_g;
use hayanami::core::ticks::nice_ticks;
use hayanami::tr;
use std::sync::Arc;

/// 散布図の見せ方
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ScatterMode {
    /// X と Y の 2 列
    Basic,
    /// 3 列目を点の色にする
    Color,
    /// 同じ X に Y を複数重ねる
    Overlay,
    /// 選んだ列の全部の組み合わせを並べる
    Matrix,
    /// X・Y・Z の立体
    Space,
}

impl ScatterMode {
    pub(super) const ALL: [ScatterMode; 5] = [
        ScatterMode::Basic,
        ScatterMode::Color,
        ScatterMode::Overlay,
        ScatterMode::Matrix,
        ScatterMode::Space,
    ];

    pub(super) fn label(self) -> &'static str {
        match self {
            ScatterMode::Basic => tr!("2列", "2 columns"),
            ScatterMode::Color => tr!("3列目を色で", "Color by 3rd"),
            ScatterMode::Overlay => tr!("Yを重ねる", "Several Y"),
            ScatterMode::Matrix => tr!("総当たり", "All pairs"),
            ScatterMode::Space => tr!("3D", "3D"),
        }
    }

    /// マウスを乗せたときの説明
    pub(super) fn tip(self) -> &'static str {
        match self {
            ScatterMode::Basic => tr!(
                "X と Y の 2 列の散布図。相関係数と近似直線を出す",
                "Scatter of two columns, with the correlation and a fit line"
            ),
            ScatterMode::Color => tr!(
                "X・Y の点を、3 列目の値の色（青：小 → 赤：大）で塗る",
                "Colors each X-Y point by a 3rd column (blue: low, red: high)"
            ),
            ScatterMode::Overlay => tr!(
                "同じ X に対して、Y を最大 4 列まで重ねて見比べる",
                "Overlays up to 4 Y columns against the same X"
            ),
            ScatterMode::Matrix => tr!(
                "最大 5 列の全部の組み合わせを並べ、相関係数 r を添える",
                "Shows every pair of up to 5 columns, with the correlation r"
            ),
            ScatterMode::Space => tr!(
                "X・Y・Z の 3 列を立体で見る。ドラッグで回転、ホイールで拡大・縮小",
                "X, Y and Z as a 3D view. Drag to rotate, wheel to zoom"
            ),
        }
    }

    /// 1 本目・2 本目の選択欄の見出し
    pub(super) fn axis_names(self) -> (&'static str, &'static str) {
        match self {
            ScatterMode::Matrix => (tr!("列1:", "Col 1:"), tr!("列2:", "Col 2:")),
            _ => (tr!("X軸:", "X axis:"), tr!("Y軸:", "Y axis:")),
        }
    }

    /// 3 本目以降の選択欄の見出し
    pub(super) fn extra_names(self) -> &'static [&'static str] {
        match self {
            ScatterMode::Basic => &[],
            ScatterMode::Color => tr!(&["色:"], &["Color:"]),
            ScatterMode::Overlay => &["Y2:", "Y3:", "Y4:"],
            ScatterMode::Matrix => tr!(&["列3:", "列4:", "列5:"], &["Col 3:", "Col 4:", "Col 5:"]),
            ScatterMode::Space => tr!(&["Z軸:"], &["Z axis:"]),
        }
    }
}

/// 3D の向き（水平の回転, 見下ろす角度）の初期値
pub(super) const VIEW_DEFAULT: (f32, f32) = (0.5, 0.35);

/// 集計に使う列を、見せ方に応じた順に集める（足りないときは None）。先頭が X
pub(super) fn selected_vars(w: &SubWin, sources: &[Source]) -> Option<Vec<(Arc<LogData>, usize)>> {
    let get = |src: Option<u64>, col: Option<usize>| {
        let d = sources[index_of(sources, src)?].data.clone()?;
        let c = col.filter(|&c| c < d.column_count() && d.count() > 0)?;
        Some((d, c))
    };
    let x = get(w.x_src, w.x_col)?;
    let y = get(w.y_src, w.y_col);
    let extras = w
        .extra
        .iter()
        .take(w.mode.extra_names().len())
        .map(|&(s, c)| get(s, c));
    match w.mode {
        ScatterMode::Basic => None,
        // 3 列とも必要
        ScatterMode::Color | ScatterMode::Space => {
            let mut v = vec![x, y?];
            for e in extras {
                v.push(e?);
            }
            Some(v)
        }
        ScatterMode::Overlay | ScatterMode::Matrix => {
            let v: Vec<_> = std::iter::once(x)
                .chain(std::iter::once(y).chain(extras).flatten())
                .collect();
            (v.len() >= 2).then_some(v)
        }
    }
}

// ------------------------------------------------------------
// 点と線の描画
// ------------------------------------------------------------

/// 描くもの（位置は枠の左上から）
pub(super) enum Mark {
    Dot((f64, f64), Color32),
    Line((f64, f64), (f64, f64), Color32),
}

/// 点がこれより多いときは、画像にまとめて描く
const DENSE_COUNT: usize = 3000;

/// 点と線を枠 rect に描く。点が多いときは画像にし、key が変わるまで使い回す。
/// emit は描くものを順に渡す（線を先に渡すと、点が上になる）
pub(super) fn draw_cloud(
    ui: &Ui,
    p: &Painter,
    rect: Rect,
    cache: &mut Option<(String, egui::TextureHandle)>,
    key: String,
    count: usize,
    emit: impl Fn(&mut dyn FnMut(Mark)),
) {
    let (w, h) = (rect.width().trunc(), rect.height().trunc());
    let (fw, fh) = (f64::from(w), f64::from(h));
    let inside = |(x, y): (f64, f64)| x >= 0.0 && y >= 0.0 && x <= fw && y <= fh;
    if count <= DENSE_COUNT {
        let at = |(x, y): (f64, f64)| pos2(rect.left() + x as f32, rect.top() + y as f32);
        emit(&mut |m| match m {
            Mark::Dot(c, color) => {
                if inside(c) {
                    p.circle_filled(at(c), 2.0, color);
                }
            }
            Mark::Line(a, b, color) => {
                p.line_segment([at(a), at(b)], Stroke::new(1.0, color));
            }
        });
        return;
    }
    if cache.as_ref().is_none_or(|(k, _)| *k != key) {
        let (iw, ih) = (w as usize, h as usize);
        let mut img = egui::ColorImage::filled([iw, ih], Color32::TRANSPARENT);
        emit(&mut |m| match m {
            // 3×3 の点
            Mark::Dot((x, y), color) => {
                if !inside((x, y)) {
                    return;
                }
                let (cx, cy) = (x.floor() as i64, y.floor() as i64);
                for dy in -1..=1 {
                    for dx in -1..=1 {
                        let (xx, yy) = (cx + dx, cy + dy);
                        if xx >= 0 && yy >= 0 && (xx as usize) < iw && (yy as usize) < ih {
                            img.pixels[yy as usize * iw + xx as usize] = color;
                        }
                    }
                }
            }
            Mark::Line(a, b, color) => draw_line(&mut img, a, b, color),
        });
        let tex = ui
            .ctx()
            .load_texture("scatter_dense", img, egui::TextureOptions::NEAREST);
        *cache = Some((key, tex));
    }
    if let Some((_, tex)) = cache {
        p.image(
            tex.id(),
            Rect::from_min_size(rect.min, vec2(w, h)),
            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
            Color32::WHITE,
        );
    }
}

/// 値の大小の色（小さいほうから 青→水色→緑→黄→赤）。t は 0〜1
pub(super) fn heat(t: f64) -> Color32 {
    const STOPS: [(f64, f64, f64); 5] = [
        (40.0, 90.0, 230.0),
        (0.0, 180.0, 210.0),
        (40.0, 170.0, 70.0),
        (235.0, 180.0, 0.0),
        (225.0, 40.0, 40.0),
    ];
    let t = if t.is_finite() {
        t.clamp(0.0, 1.0) * 4.0
    } else {
        0.0
    };
    let i = (t as usize).min(3);
    let f = t - i as f64;
    let mix = |a: f64, b: f64| (a + (b - a) * f) as u8;
    let (a, b) = (STOPS[i], STOPS[i + 1]);
    Color32::from_rgb(mix(a.0, b.0), mix(a.1, b.1), mix(a.2, b.2))
}

/// 範囲の中の位置（0〜1）。幅がないときは中央
fn ratio(v: f64, (lo, hi): (f64, f64)) -> f64 {
    if hi > lo { (v - lo) / (hi - lo) } else { 0.5 }
}

/// 重ねる線の色
fn series_color(i: usize) -> Color32 {
    match i {
        0 => theme::data1(),
        // 暗い画面でも見えるよう、メインの画面の線と同じ明るさの調整を通す
        1 => theme::line_color(Color32::from_rgb(235, 130, 0)),
        2 => theme::line_color(Color32::from_rgb(30, 160, 80)),
        _ => theme::line_color(Color32::from_rgb(170, 70, 200)),
    }
}

/// 左上の凡例。長い列名は枠の幅に縮める
fn legend(p: &Painter, area: Rect, lines: &[(Color32, String)]) {
    let f = ui_font();
    let width = |s: &str| {
        p.layout_no_wrap(s.to_string(), f.clone(), theme::text())
            .size()
            .x
    };
    let mut y = area.top() + 4.0;
    for (color, text) in lines {
        let text = fit_label(text, area.width() - 16.0, width);
        let galley = p.layout_no_wrap(text, f.clone(), *color);
        let size = galley.size();
        let at = pos2(area.left() + 6.0, y);
        let back = Rect::from_min_size(at, size).expand2(vec2(3.0, 0.0));
        p.rect_filled(back, 0.0, theme::plot_bg().gamma_multiply(0.85));
        p.galley(at, galley, *color);
        y += size.y;
    }
}

/// 色と値の対応を示す縦の帯（area の右）
fn color_bar(p: &Painter, area: Rect, (lo, hi): (f64, f64)) {
    let bar = Rect::from_min_max(
        pos2(area.right() + 8.0, area.top() + 16.0),
        pos2(area.right() + 20.0, area.bottom() - 16.0),
    );
    if bar.height() <= 0.0 {
        return;
    }
    let steps = bar.height() as usize;
    for i in 0..steps {
        let y = bar.bottom() - i as f32;
        let color = heat(i as f64 / steps.max(2).saturating_sub(1) as f64);
        p.rect_filled(
            Rect::from_min_max(pos2(bar.left(), y - 1.0), pos2(bar.right(), y)),
            0.0,
            color,
        );
    }
    let f = ui_font();
    let c = theme::axis_label();
    p.text(
        pos2(area.right() + 6.0, area.top()),
        Align2::LEFT_TOP,
        fmt_g(hi, 4),
        f.clone(),
        c,
    );
    p.text(
        pos2(area.right() + 6.0, area.bottom()),
        Align2::LEFT_BOTTOM,
        fmt_g(lo, 4),
        f,
        c,
    );
}

/// 色の帯に使う右側の幅
const BAR_WIDTH: f32 = 46.0;

// ------------------------------------------------------------
// 見せ方ごとの描画と操作
// ------------------------------------------------------------

pub(super) fn show_multi(ui: &Ui, p: &Painter, plot: Rect, w: &mut SubWin) {
    // 描画中に w の他の項目を書き換えるので、集計結果はいったん取り出す
    let out = std::mem::replace(&mut w.out, Output::Empty);
    match &out {
        // 見せ方を切り替えた直後は、前の結果を描かない
        Output::Multi(mode, r) if *mode == w.mode && !r.cols[0].is_empty() => match w.mode {
            ScatterMode::Color | ScatterMode::Overlay => plane(ui, p, plot, w, r),
            ScatterMode::Matrix => matrix(ui, p, plot, w, r),
            ScatterMode::Space => space(ui, p, plot, w, r),
            ScatterMode::Basic => {}
        },
        _ => {
            let msg = match w.mode {
                ScatterMode::Color => tr!(
                    "X軸・Y軸・色の 3 列を選択してください",
                    "Select columns for X, Y and color"
                ),
                ScatterMode::Space => tr!(
                    "X軸・Y軸・Z軸の 3 列を選択してください",
                    "Select columns for X, Y and Z"
                ),
                ScatterMode::Overlay => tr!(
                    "X軸と、1 つ以上の Y の列を選択してください",
                    "Select X and at least one Y column"
                ),
                _ => tr!(
                    "列1 と、ほかに 1 つ以上の列を選択してください",
                    "Select column 1 and at least one more column"
                ),
            };
            empty_message(p, plot, msg);
        }
    }
    w.out = out;
}

/// X と Y の平面（色で表す・Y を重ねる）
fn plane(ui: &Ui, p: &Painter, plot: Rect, w: &mut SubWin, r: &MultiResult) {
    let color_mode = w.mode == ScatterMode::Color;
    let mut area = plot_area(plot);
    if color_mode {
        area.max.x -= BAR_WIDTH;
    }
    if area.width() <= 0.0 || area.height() <= 0.0 {
        return;
    }
    // Y にする列（色で表すときは 2 列目だけ）
    let ys: Vec<usize> = if color_mode {
        vec![1]
    } else {
        (1..r.cols.len()).collect()
    };
    let normalize = !color_mode && w.normalize;
    let y_data = if normalize {
        (0.0, 1.0)
    } else {
        ys.iter()
            .map(|&k| r.ranges[k])
            .reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))
            .unwrap_or((0.0, 1.0))
    };
    let full_x = pad_range(r.ranges[0]);
    let full_y = pad_range(y_data);
    zoom_input(ui, plot, area, w, full_x, full_y);
    let (x_lo, x_hi) = w.sc_x.unwrap_or(full_x);
    let (y_lo, y_hi) = w.sc_y.unwrap_or(full_y);
    let ticks = sub_ticks(w, area, (x_lo, x_hi), (y_lo, y_hi), 0.0);
    frame_and_grid(p, area, w, &ticks);

    let (fw, fh) = (
        f64::from(area.width().trunc()),
        f64::from(area.height().trunc()),
    );
    let at = |x: f64, y: f64| {
        (
            (x - x_lo) / (x_hi - x_lo) * fw,
            fh - (y - y_lo) / (y_hi - y_lo) * fh,
        )
    };
    let n = r.cols[0].len();
    let point = |k: usize, i: usize| -> Option<((f64, f64), Color32)> {
        let (x, mut y) = (r.cols[0][i], r.cols[k][i]);
        if !y.is_finite() {
            return None;
        }
        if normalize {
            y = ratio(y, r.ranges[k]);
        }
        let color = if color_mode {
            let c = r.cols[2][i];
            if !c.is_finite() {
                return None;
            }
            heat(ratio(c, r.ranges[2]))
        } else {
            series_color(k - 1)
        };
        Some((at(x, y), color))
    };
    let connect = w.connect;
    let key = format!(
        "{:?}{area:?}{}{:?}{:?}{connect}{normalize}",
        w.mode,
        theme::is_dark(),
        (x_lo, x_hi),
        (y_lo, y_hi),
    );
    draw_cloud(ui, p, area, &mut w.dense_tex, key, n * ys.len(), |put| {
        for &k in &ys {
            if connect {
                let mut prev: Option<(f64, f64)> = None;
                for (to, color) in (0..n).filter_map(|i| point(k, i)) {
                    if let Some(from) = prev
                        && let Some((a, b)) = clip_segment(from, to, fw, fh)
                    {
                        put(Mark::Line(a, b, color));
                    }
                    prev = Some(to);
                }
            }
            for (c, color) in (0..n).filter_map(|i| point(k, i)) {
                put(Mark::Dot(c, color));
            }
        }
    });

    let g = |v: f64| fmt_g(v, 6);
    let ex = w.sc_x.unwrap_or(r.ranges[0]);
    let ey = w.sc_y.unwrap_or(y_data);
    axis_labels(
        p,
        area,
        &ticks,
        AxisText {
            lo: &g(ex.0),
            hi: &g(ex.1),
            mid: &g,
            unit: "",
        },
        AxisText {
            lo: &g(ey.0),
            hi: &g(ey.1),
            mid: &g,
            unit: "",
        },
        &r.labels[0],
    );
    if color_mode {
        legend(
            p,
            area,
            &[(
                theme::text(),
                tr!(
                    format!("Y: {}　色: {}", r.labels[1], r.labels[2]),
                    format!("Y: {}   Color: {}", r.labels[1], r.labels[2])
                ),
            )],
        );
        color_bar(p, area, r.ranges[2]);
    } else {
        let lines: Vec<_> = ys
            .iter()
            .map(|&k| {
                let mut text = format!("● {}", r.labels[k]);
                if normalize {
                    text += &format!(" ({} 〜 {})", g(r.ranges[k].0), g(r.ranges[k].1));
                }
                (series_color(k - 1), text)
            })
            .collect();
        legend(p, area, &lines);
    }
}

/// 総当たり。i 行 j 列は、横が j 番目の列、縦が i 番目の列
fn matrix(ui: &Ui, p: &Painter, plot: Rect, w: &mut SubWin, r: &MultiResult) {
    const GAP: f32 = 4.0;
    let n = r.cols.len();
    let area = plot.shrink(2.0);
    let cw = ((area.width() - GAP * (n as f32 - 1.0)) / n as f32).trunc();
    let ch = ((area.height() - GAP * (n as f32 - 1.0)) / n as f32).trunc();
    if cw < 8.0 || ch < 8.0 {
        return;
    }
    // 枠の左上（area からの位置）
    let origin = |i: usize, j: usize| (j as f32 * (cw + GAP), i as f32 * (ch + GAP));
    let cell = |i: usize, j: usize| {
        let (x, y) = origin(i, j);
        Rect::from_min_size(area.min + vec2(x, y), vec2(cw, ch))
    };
    for i in 0..n {
        for j in 0..n {
            fill_frame(p, cell(i, j));
        }
    }
    let rows = r.cols[0].len();
    let ranges: Vec<_> = r.ranges.iter().map(|&v| pad_range(v)).collect();
    let (fw, fh) = (f64::from(cw), f64::from(ch));
    let key = format!("{:?}{area:?}{}{n}", w.mode, theme::is_dark());
    let count = rows * n * (n - 1);
    draw_cloud(ui, p, area, &mut w.dense_tex, key, count, |put| {
        for i in 0..n {
            for j in (0..n).filter(|&j| j != i) {
                let (ox, oy) = origin(i, j);
                for k in 0..rows {
                    let (x, y) = (r.cols[j][k], r.cols[i][k]);
                    if !x.is_finite() || !y.is_finite() {
                        continue;
                    }
                    let px = f64::from(ox) + ratio(x, ranges[j]) * fw;
                    let py = f64::from(oy) + fh - ratio(y, ranges[i]) * fh;
                    put(Mark::Dot((px, py), theme::data1()));
                }
            }
        }
    });
    let f = ui_font();
    for i in 0..n {
        for j in 0..n {
            let c = cell(i, j);
            let clip = p.with_clip_rect(c);
            if i == j {
                let width = |s: &str| {
                    clip.layout_no_wrap(s.to_string(), f.clone(), theme::text())
                        .size()
                        .x
                };
                let name = fit_label(&r.labels[i], c.width() - 8.0, width);
                clip.text(
                    c.center(),
                    Align2::CENTER_BOTTOM,
                    name,
                    f.clone(),
                    theme::text(),
                );
                let span = format!("{} 〜 {}", fmt_g(r.ranges[i].0, 4), fmt_g(r.ranges[i].1, 4));
                clip.text(
                    c.center(),
                    Align2::CENTER_TOP,
                    span,
                    f.clone(),
                    theme::axis_label(),
                );
            } else if let Some(v) = r.r[i][j] {
                let galley = clip.layout_no_wrap(format!("r={v:.2}"), f.clone(), theme::text());
                let at = c.min + vec2(4.0, 2.0);
                let back = Rect::from_min_size(at, galley.size());
                clip.rect_filled(back, 0.0, theme::plot_bg().gamma_multiply(0.85));
                clip.galley(at, galley, theme::text());
            }
        }
    }
}

/// 立体の中の点（各軸 -0.5〜0.5）を、向きに合わせて画面の右・上の成分にする。
/// 回転も見下ろしもないときは、X が右、Z が上（Y は奥）。高さは CAD と同じく Z
fn project([x, y, z]: [f64; 3], (yaw, pitch): (f32, f32)) -> (f64, f64) {
    let (sy, cy) = f64::from(yaw).sin_cos();
    let (sp, cp) = f64::from(pitch).sin_cos();
    let right = x * cy + y * sy;
    let depth = -x * sy + y * cy;
    (right, z * cp + depth * sp)
}

/// 3D の操作：左ドラッグで回転、ホイールで拡大、ダブルクリックで元の向き
fn space_input(ui: &Ui, plot: Rect, w: &mut SubWin) {
    let resp = ui.interact(
        plot,
        ui.make_persistent_id("scatter_space"),
        Sense::click_and_drag(),
    );
    if resp.double_clicked() {
        (w.view, w.view_scale) = (VIEW_DEFAULT, 1.0);
    }
    if resp.dragged_by(PointerButton::Primary) {
        let d = resp.drag_delta();
        let limit = std::f32::consts::FRAC_PI_2;
        w.view.0 -= d.x * 0.01;
        w.view.1 = (w.view.1 + d.y * 0.01).clamp(-limit, limit);
    }
    if resp.hovered() {
        let wheel = wheel_delta(ui);
        if wheel != 0.0 {
            let factor = if wheel > 0.0 { 1.25 } else { 0.8 };
            w.view_scale = (w.view_scale * factor).clamp(0.2, 20.0);
        }
    }
}

/// 背景と枠を塗る
fn fill_frame(p: &Painter, rect: Rect) {
    p.rect_filled(rect, 0.0, theme::plot_bg());
    p.rect_stroke(
        rect,
        0.0,
        Stroke::new(1.0, theme::graph_border()),
        StrokeKind::Inside,
    );
}

/// 3D。操作は space_input
fn space(ui: &Ui, p: &Painter, plot: Rect, w: &mut SubWin, r: &MultiResult) {
    let mut area = plot.shrink(2.0);
    area.max.x -= BAR_WIDTH;
    if area.width() <= 0.0 || area.height() <= 0.0 {
        return;
    }
    space_input(ui, plot, w);
    fill_frame(p, area);
    let (fw, fh) = (
        f64::from(area.width().trunc()),
        f64::from(area.height().trunc()),
    );
    let (view, z_up) = (w.view, w.z_up);
    let scale = fw.min(fh) * 0.62 * f64::from(w.view_scale);
    let place = |[a, b, c]: [f64; 3]| {
        // 高さを Y にするときは、Y と Z を入れ替えて投影する
        let v = if z_up { [a, b, c] } else { [a, c, b] };
        let (x, y) = project(v, view);
        (fw / 2.0 + x * scale, fh / 2.0 - y * scale)
    };
    // 枠の立方体。端の角から出る 3 辺を軸にする
    let screen = |(x, y): (f64, f64)| -> Pos2 { area.min + vec2(x as f32, y as f32) };
    let corner = |b: usize| [0, 1, 2].map(|axis| if b >> axis & 1 == 1 { 0.5 } else { -0.5 });
    let clip = p.with_clip_rect(area);
    for b in 0..8usize {
        for axis in 0..3 {
            if b >> axis & 1 == 1 {
                continue;
            }
            if b != 0 && !w.grid_on {
                continue;
            }
            let stroke = if b == 0 {
                Stroke::new(2.0, theme::axis_label())
            } else {
                Stroke::new(1.0, w.grid_color.unwrap_or_else(theme::grid))
            };
            clip.line_segment(
                [
                    screen(place(corner(b))),
                    screen(place(corner(b | 1 << axis))),
                ],
                stroke,
            );
        }
    }
    let n = r.cols[0].len();
    let point = |i: usize| -> Option<((f64, f64), Color32)> {
        let v = [0, 1, 2].map(|k| r.cols[k][i]);
        if !v.iter().all(|v| v.is_finite()) {
            return None;
        }
        let pos = [0, 1, 2].map(|k| ratio(v[k], r.ranges[k]) - 0.5);
        Some((place(pos), heat(ratio(v[2], r.ranges[2]))))
    };
    let connect = w.connect;
    let key = format!(
        "{:?}{area:?}{}{view:?}{}{connect}{z_up}",
        w.mode,
        theme::is_dark(),
        w.view_scale
    );
    draw_cloud(ui, p, area, &mut w.dense_tex, key, n, |put| {
        if connect {
            let mut prev: Option<(f64, f64)> = None;
            for (to, color) in (0..n).filter_map(point) {
                if let Some(from) = prev
                    && let Some((a, b)) = clip_segment(from, to, fw, fh)
                {
                    put(Mark::Line(a, b, color));
                }
                prev = Some(to);
            }
        }
        for (c, color) in (0..n).filter_map(point) {
            put(Mark::Dot(c, color));
        }
    });
    for (axis, name) in ["X", "Y", "Z"].iter().enumerate() {
        // 手前を向いて点にしか見えない軸の名前は、角に重なるので出さない
        if screen(place(corner(1 << axis))).distance(screen(place(corner(0)))) < 12.0 {
            continue;
        }
        let end = corner(1 << axis).map(|v| v * 1.08);
        clip.text(
            screen(place(end)),
            Align2::CENTER_CENTER,
            name,
            ui_font(),
            theme::text(),
        );
    }
    if w.grid_on {
        // 目盛りの数字。原点の角から出る 3 辺に沿って、立方体の外側へ少しずらして置く
        let center = screen(place([0.0; 3]));
        let tick_font = egui::FontId::proportional(10.0);
        for axis in 0..3 {
            let (a, b) = (screen(place(corner(0))), screen(place(corner(1 << axis))));
            let edge = b - a;
            // 手前を向いて点にしか見えない辺には置かない
            if edge.length() < 40.0 {
                continue;
            }
            let normal = vec2(-edge.y, edge.x).normalized();
            let range = r.ranges[axis];
            for v in nice_ticks(range.0, range.1, 5, 0.0) {
                let mut at = corner(0);
                at[axis] = ratio(v, range) - 0.5;
                let s = screen(place(at));
                let out = if normal.dot(s - center) >= 0.0 {
                    normal
                } else {
                    -normal
                };
                clip.text(
                    s + out * 10.0,
                    Align2::CENTER_CENTER,
                    fmt_g(v, 4),
                    tick_font.clone(),
                    theme::axis_label(),
                );
            }
        }
    }
    let lines: Vec<_> = ["X", "Y", "Z"]
        .iter()
        .enumerate()
        .map(|(k, axis)| {
            let (lo, hi) = r.ranges[k];
            (
                theme::text(),
                format!(
                    "{axis}: {} ({} 〜 {})",
                    r.labels[k],
                    fmt_g(lo, 4),
                    fmt_g(hi, 4)
                ),
            )
        })
        .collect();
    legend(p, area, &lines);
    color_bar(p, area, r.ranges[2]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heat_goes_from_blue_to_red() {
        assert_eq!(heat(0.0), Color32::from_rgb(40, 90, 230));
        assert_eq!(heat(1.0), Color32::from_rgb(225, 40, 40));
        assert_eq!(heat(f64::NAN), heat(0.0));
    }

    #[test]
    fn front_top_and_side_views() {
        let near = |a: (f64, f64), b: (f64, f64)| {
            assert!(
                (a.0 - b.0).abs() < 1e-6 && (a.1 - b.1).abs() < 1e-6,
                "{a:?}"
            )
        };
        let p = [0.1, 0.2, 0.3];
        let quarter = std::f32::consts::FRAC_PI_2;
        near(project(p, (0.0, 0.0)), (0.1, 0.3));
        near(project(p, (0.0, quarter)), (0.1, 0.2));
        near(project(p, (quarter, 0.0)), (0.2, 0.3));
    }
}
