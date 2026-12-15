//! 散布図・ヒストグラム・FFT の別窓（モードレス）
//!
//! 集計は別スレッドで行い、世代番号で古い結果を捨てる（実行中に来た要求は完了後に最新の選択でやり直す）。

mod multi;

use self::multi::{ScatterMode, VIEW_DEFAULT, selected_vars};
use super::app::{App, CaptureAction, size_grip};
use super::dialogs::t_stats;
use super::graph::AUTO_Y_SPACING;
use super::graph::fit_label;
use super::graph::frac_px;
use super::graph::ui_font;
use super::platform;
use super::state::{
    GRID_AUTO, GRID_LINES_MAX, GRID_LINES_MIN, Source, format_elapsed, grid_divs, grid_label,
};
use super::theme;
use super::widgets::{column_combo, source_combo};
use egui::{
    Align2, Color32, ComboBox, Painter, PointerButton, Pos2, Rect, Sense, Shape, Stroke,
    StrokeKind, Ui, ViewportBuilder, ViewportId, pos2, vec2,
};
use hayanami::core::ticks::{nice_ticks, place_ticks};
use hayanami::tr;

use hayanami::core::analysis::{
    BinError, BinSpec, FftResult, FftWindow, HG_BINS_DEFAULT, HG_BINS_MAX, HG_BINS_MIN,
    HistogramResult, MultiResult, ScatterResult, auto_bin_count, compute_fft, compute_histogram,
    compute_multi, compute_scatter,
};
use hayanami::core::data::LogData;
use hayanami::core::export::write_table;
use hayanami::core::numfmt::{fmt_f, fmt_g, fmt_g_signed};
use hayanami::core::text::strtol_prefix;
use hayanami::core::time::format_timestamp_ms;
use std::sync::mpsc::{Receiver, channel};
use std::time::Instant;

/// 別窓の種類
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubKind {
    Scatter,
    Histogram,
    Fft,
}

/// 画像を取り込む画面
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureTarget {
    /// メイン画面
    Main,
    Sub(SubKind),
    /// 統計ダイアログ（「画像をコピー」）
    Stats,
}

impl CaptureTarget {
    pub fn viewport_id(self) -> ViewportId {
        match self {
            CaptureTarget::Main => ViewportId::ROOT,
            CaptureTarget::Sub(k) => k.viewport_id(),
            CaptureTarget::Stats => ViewportId::from_hash_of(("subwin", 3u8)),
        }
    }

    /// 別窓の題名（メイン画面は None）
    pub fn window_title(self) -> Option<&'static str> {
        match self {
            CaptureTarget::Main => None,
            CaptureTarget::Sub(k) => Some(k.title()),
            CaptureTarget::Stats => Some(t_stats()),
        }
    }
}

impl SubKind {
    fn title(self) -> &'static str {
        match self {
            SubKind::Scatter => tr!("散布図（XY相関分析）", "Scatter Plot (XY correlation)"),
            SubKind::Histogram => tr!(
                "ヒストグラム（度数分布）",
                "Histogram (frequency distribution)"
            ),
            SubKind::Fft => tr!("FFT（周波数解析）", "FFT (frequency analysis)"),
        }
    }

    pub fn viewport_id(self) -> ViewportId {
        ViewportId::from_hash_of(("subwin", self as u8))
    }
    /// 出力ファイル名に付ける名前
    pub fn file_tag(self) -> &'static str {
        match self {
            SubKind::Scatter => "scatter",
            SubKind::Histogram => "histogram",
            SubKind::Fft => "fft",
        }
    }
}

// プロットの余白
const ML: f32 = 66.0;
const MR: f32 = 20.0;
const MT: f32 = 10.0;
const MB: f32 = 34.0;
/// 目盛りの本数が「自動」のときに空ける区切りの最小幅。両端の数字と重ならない幅にする
const AUTO_X_SPACING: f32 = 100.0;

/// 集計結果
enum Output {
    Scatter(ScatterResult),
    Histogram(Result<HistogramResult, BinError>),
    Fft(Result<FftResult, String>),
    /// 散布図の 3 列以上の見せ方（どの見せ方の結果かも持つ）
    Multi(ScatterMode, MultiResult),
    Empty,
}

/// 散布図でホイールと左ドラッグが動かす軸
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ZoomAxes {
    Both,
    X,
    Y,
}

impl ZoomAxes {
    /// （X を動かすか, Y を動かすか）
    fn flags(self) -> (bool, bool) {
        (self != ZoomAxes::Y, self != ZoomAxes::X)
    }
}

struct Rebuilt {
    use_view_range: bool,
    range: (f64, f64),
    out: Output,
}

/// 3 窓共通の状態
pub struct SubWin {
    kind: SubKind,
    // 選択（ソースは通し番号で持ち、削除でずれても取り違えない）
    x_src: Option<u64>,
    x_col: Option<usize>,
    y_src: Option<u64>,
    y_col: Option<usize>,
    use_view_range: bool,
    grid_on: bool,
    grid_lines: usize,
    /// None は配色（ライト／ダーク）に合わせた既定色
    grid_color: Option<Color32>,
    bins: usize,
    bins_text: String,
    /// ヒストグラムの区分を、個数ではなく幅で指定する
    by_width: bool,
    width: f64,
    width_text: String,
    /// 区分の下限・上限の入力（空欄はデータに合わせる）
    lo_text: String,
    hi_text: String,
    /// 散布図の点を時刻の順に線でつなぐ
    connect: bool,
    zoom_axes: ZoomAxes,
    /// 散布図の見せ方
    mode: ScatterMode,
    /// 散布図の 3 本目以降の列（ソース, 列）
    extra: [(Option<u64>, Option<usize>); 3],
    /// Y を重ねるとき、列ごとの範囲を縦いっぱいにそろえる
    normalize: bool,
    /// 3D の向きと拡大率
    view: (f32, f32),
    view_scale: f32,
    /// 3D の高さ方向を Z にする（false は Y）
    z_up: bool,
    /// 散布図で拡大・移動した表示範囲（None は全体）
    sc_x: Option<(f64, f64)>,
    sc_y: Option<(f64, f64)>,
    window: FftWindow,
    /// FFT の振幅を dB で表示する
    db: bool,
    // 集計
    /// 実行中の集計（開始時刻と結果の受け口）
    job: Option<(Instant, Receiver<Rebuilt>)>,
    /// 実行中に選択が変わったので、終わったらやり直す
    pending: bool,
    /// 最後に集計を頼んだ内容（None なら次に必ず集計し直す）
    last_req: Option<String>,
    result_range: Option<(bool, (f64, f64))>,
    out: Output,
    // FFT のズーム・パン・ホバー
    zoom: Option<(f64, f64)>,
    pan: Option<(f32, f64, f64)>,
    hover: Option<Pos2>,
    status_msg: Option<(String, Instant)>,
    plot_rect: Rect,
    dense_tex: Option<(String, egui::TextureHandle)>,
}

impl SubWin {
    fn new(kind: SubKind) -> Self {
        Self {
            kind,
            x_src: None,
            x_col: None,
            y_src: None,
            y_col: None,
            use_view_range: false,
            grid_on: true,
            grid_lines: GRID_AUTO,
            grid_color: None,
            bins: HG_BINS_DEFAULT,
            bins_text: HG_BINS_DEFAULT.to_string(),
            by_width: false,
            width: 1.0,
            width_text: "1".to_string(),
            lo_text: String::new(),
            hi_text: String::new(),
            connect: false,
            zoom_axes: ZoomAxes::Both,
            mode: ScatterMode::Basic,
            extra: [(None, None); 3],
            normalize: false,
            view: VIEW_DEFAULT,
            view_scale: 1.0,
            z_up: true,
            sc_x: None,
            sc_y: None,
            window: FftWindow::Rect,
            db: false,
            job: None,
            pending: false,
            last_req: None,
            result_range: None,
            out: Output::Empty,
            zoom: None,
            pan: None,
            hover: None,
            status_msg: None,
            plot_rect: Rect::NOTHING,
            dense_tex: None,
        }
    }

    /// 列を選び直したら、前の列の区分と拡大は使わない
    fn column_changed(&mut self, sources: &[Source]) {
        self.zoom = None;
        (self.sc_x, self.sc_y) = (None, None);
        if self.kind != SubKind::Histogram {
            return;
        }
        let data = index_of(sources, self.x_src).and_then(|i| sources[i].data.as_ref());
        let col = data.and_then(|d| self.x_col.filter(|&c| c < d.column_count()));
        // ビン数はスタージェスの公式で自動計算し直す
        self.bins = auto_bin_count(data.filter(|_| col.is_some()).map_or(0, |d| d.count()));
        self.bins_text = self.bins.to_string();
        (self.lo_text, self.hi_text) = (String::new(), String::new());
        if let (Some(d), Some(c)) = (data, col) {
            let (min, max) = d.raw_min_max(c);
            self.set_width(nice_width((max - min) / self.bins as f64));
        }
    }

    fn set_width(&mut self, w: f64) {
        self.width = w;
        self.width_text = fmt_g(w, 6);
    }

    fn bin_spec(&self) -> BinSpec {
        if self.by_width {
            BinSpec::Width(self.width)
        } else {
            BinSpec::Count(self.bins)
        }
    }

    /// 区分の下限・上限の指定
    fn bounds(&self) -> (Option<f64>, Option<f64>) {
        let parse = |s: &str| s.trim().parse::<f64>().ok().filter(|v| v.is_finite());
        (parse(&self.lo_text), parse(&self.hi_text))
    }
}

/// 半端な幅を 1・2・5 の並びのきりのいい値へ切り上げる
fn nice_width(raw: f64) -> f64 {
    if !(raw > 0.0 && raw.is_finite()) {
        return 1.0;
    }
    let unit = 10f64.powf(raw.log10().floor());
    let r = raw / unit;
    let step = if r <= 1.0 {
        1.0
    } else if r <= 2.0 {
        2.0
    } else if r <= 5.0 {
        5.0
    } else {
        10.0
    };
    step * unit
}

/// 開いている別窓
#[derive(Default)]
pub struct SubWindows {
    pub wins: Vec<SubWin>,
}

impl SubWindows {
    fn get_mut(&mut self, k: SubKind) -> Option<&mut SubWin> {
        self.wins.iter_mut().find(|w| w.kind == k)
    }

    /// ソースの追加・削除（選択中のソースが消えたら未選択に戻すのは描画時に行う）
    pub fn sources_changed(&mut self) {
        for w in &mut self.wins {
            w.last_req = None;
        }
    }

    pub fn set_status(&mut self, k: SubKind, msg: String) {
        if let Some(w) = self.get_mut(k) {
            w.status_msg = Some((msg, Instant::now()));
        }
    }
}

fn index_of(sources: &[Source], id: Option<u64>) -> Option<usize> {
    let id = id?;
    sources.iter().position(|s| s.id == id)
}

impl App {
    /// 別窓を開く（開いていれば前面へ出して集計し直す）
    pub fn open_sub(&mut self, kind: SubKind) {
        if let Some(w) = self.subs.get_mut(kind) {
            w.last_req = None;
            self.ctx
                .send_viewport_cmd_to(kind.viewport_id(), egui::ViewportCommand::Focus);
            return;
        }
        if self.sources.is_empty() {
            platform::info(tr!(
                "読み込み済みのデータがありません。",
                "No data is loaded."
            ));
            return;
        }
        self.subs.wins.push(SubWin::new(kind));
    }

    /// （ソース番号, 列番号）を選んだ状態で別窓を開く。None の軸は今の選択のまま
    pub fn open_sub_with(
        &mut self,
        kind: SubKind,
        x: Option<(usize, usize)>,
        y: Option<(usize, usize)>,
    ) {
        self.open_sub(kind);
        let pick =
            |v: Option<(usize, usize)>| v.and_then(|(si, c)| Some((self.sources.get(si)?.id, c)));
        let (x, y) = (pick(x), pick(y));
        let Some(w) = self.subs.get_mut(kind) else {
            return;
        };
        if let Some((id, c)) = x {
            (w.x_src, w.x_col) = (Some(id), Some(c));
        }
        if let Some((id, c)) = y {
            (w.y_src, w.y_col) = (Some(id), Some(c));
        }
        w.column_changed(&self.sources);
    }

    /// そのソースを表示している先頭のグラフの表示範囲。なければソースの全範囲
    fn resolve_range(&self, src_idx: usize, d: &LogData) -> (f64, f64) {
        let st = self.draw_state();
        let first = (0..self.graph_count).find(|&gi| {
            let g = &self.graphs[gi];
            g.src == Some(src_idx) && g.col.is_some() && st.is_drawn(gi)
        });
        first
            .and_then(|gi| st.effective_range(gi))
            .unwrap_or_else(|| (d.first_ts().unwrap_or(0.0), d.last_ts().unwrap_or(0.0)))
    }

    pub fn show_sub_windows(&mut self, ctx: &egui::Context) {
        let mut wins = std::mem::take(&mut self.subs.wins);
        wins.retain_mut(|w| self.sub_window_ui(ctx, w));
        // 表示中に新しく開かれた窓があれば足す
        wins.append(&mut self.subs.wins);
        self.subs.wins = wins;
    }

    /// 集計を始める（実行中なら完了後にやり直す）
    fn launch(&self, w: &mut SubWin) {
        if w.job.is_some() {
            w.pending = true;
            return;
        }
        let use_vr = w.use_view_range;
        let xi = index_of(&self.sources, w.x_src);
        let yi = index_of(&self.sources, w.y_src);
        let xd = xi.and_then(|i| self.sources[i].data.clone());
        let yd = yi.and_then(|i| self.sources[i].data.clone());
        let range = match (&xd, xi) {
            (Some(d), Some(i)) if use_vr => self.resolve_range(i, d),
            (Some(d), _) => (d.first_ts().unwrap_or(0.0), d.last_ts().unwrap_or(0.0)),
            _ => (0.0, 0.0),
        };
        let (kind, x_col, y_col, window) = (w.kind, w.x_col, w.y_col, w.window);
        let (spec, (lo, hi)) = (w.bin_spec(), w.bounds());
        let (mode, vars) = (w.mode, selected_vars(w, &self.sources));
        let same = xi.is_some() && xi == yi;
        let (tx, rx) = channel();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let out = match kind {
                SubKind::Scatter if mode != ScatterMode::Basic => match vars {
                    Some(vars) => {
                        let vars: Vec<(&LogData, usize)> =
                            vars.iter().map(|(d, c)| (&**d, *c)).collect();
                        Output::Multi(mode, compute_multi(&vars, range.0, range.1))
                    }
                    None => Output::Empty,
                },
                SubKind::Scatter => match (xd, x_col, yd, y_col) {
                    (Some(dx), Some(cx), Some(dy), Some(cy))
                        if cx < dx.column_count()
                            && cy < dy.column_count()
                            && dx.count() > 0
                            && dy.count() > 0 =>
                    {
                        Output::Scatter(compute_scatter(&dx, cx, &dy, cy, same, range.0, range.1))
                    }
                    _ => Output::Empty,
                },
                SubKind::Histogram => match (xd, x_col) {
                    (Some(d), Some(c)) if c < d.column_count() && d.count() > 0 => {
                        let vr = use_vr.then_some(range);
                        Output::Histogram(compute_histogram(&d, c, spec, lo, hi, vr))
                    }
                    _ => Output::Empty,
                },
                SubKind::Fft => match (xd, x_col) {
                    (Some(d), Some(c)) if c < d.column_count() && d.count() > 0 => {
                        let (s, e) = if use_vr {
                            (d.lower_bound(range.0), d.upper_bound(range.1))
                        } else {
                            (0, d.count())
                        };
                        Output::Fft(compute_fft(&d, c, s, e, window))
                    }
                    _ => Output::Empty,
                },
            };
            let _ = tx.send(Rebuilt {
                use_view_range: use_vr,
                range,
                out,
            });
            ctx.request_repaint();
        });
        w.job = Some((Instant::now(), rx));
    }

    /// 選択か対象の区間が変わっていれば（last_req が None なら必ず）集計し直す
    fn refresh(&self, w: &mut SubWin) {
        // 区間はズームのほか、列・重ね・グラフ数の変更でも変わるので、値そのものを比べる
        let view_range = w.use_view_range.then(|| {
            let i = index_of(&self.sources, w.x_src)?;
            let d = self.sources[i].data.as_ref()?;
            Some(self.resolve_range(i, d))
        });
        let key = format!(
            "{:?}{:?}{:?}{:?}{:?}{:?}{:?}{:?}{:?}{:?}",
            index_of(&self.sources, w.x_src),
            w.x_col,
            index_of(&self.sources, w.y_src),
            w.y_col,
            view_range,
            w.bin_spec(),
            w.bounds(),
            w.window,
            w.mode,
            w.extra.map(|(s, c)| (index_of(&self.sources, s), c))
        );
        if w.last_req.as_deref() == Some(key.as_str()) {
            return;
        }
        w.last_req = Some(key);
        self.launch(w);
    }

    fn poll(&self, w: &mut SubWin) {
        let Some((_, rx)) = &w.job else { return };
        let Ok(r) = rx.try_recv() else { return };
        w.job = None;
        // 実行中に選択が変わっていたら、古い結果は捨ててやり直す
        if std::mem::take(&mut w.pending) {
            self.launch(w);
            return;
        }
        w.result_range = Some((r.use_view_range, r.range));
        w.out = r.out;
        w.dense_tex = None;
    }

    fn sub_window_ui(&mut self, ctx: &egui::Context, w: &mut SubWin) -> bool {
        // 消えたソースを選んでいたら未選択に戻す
        let extra = w.extra.iter_mut().map(|(s, c)| (s, c));
        for (src, col) in [(&mut w.x_src, &mut w.x_col), (&mut w.y_src, &mut w.y_col)]
            .into_iter()
            .chain(extra)
        {
            if src.is_some() && index_of(&self.sources, *src).is_none() {
                *src = None;
                *col = None;
            }
        }
        self.poll(w);
        self.refresh(w);
        let mut open = true;
        let builder = super::icon::with_app_icon(
            ViewportBuilder::default()
                .with_title(w.kind.title())
                .with_inner_size(if w.kind == SubKind::Scatter {
                    [660.0, 680.0]
                } else {
                    [620.0, 560.0]
                })
                .with_visible(super::dialogs::viewport_exists(ctx, w.kind.viewport_id())),
        );
        let sources = &self.sources;
        let mut capture: Option<CaptureAction> = None;
        ctx.show_viewport_immediate(w.kind.viewport_id(), builder, |ui, _| {
            if ui.input(|i| i.viewport().close_requested()) {
                open = false;
            }
            egui::Panel::bottom("sub_status")
                .exact_size(22.0)
                .show(ui, |ui| {
                    ui.label(status_text(w));
                    size_grip(ui);
                });
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE.fill(theme::btnface()).inner_margin(8.0))
                .show(ui, |ui| {
                    controls(ui, w, sources, &mut capture);
                    let plot = ui.available_rect_before_wrap();
                    w.plot_rect = plot;
                    let painter = ui.painter_at(plot);
                    match w.kind {
                        SubKind::Scatter if w.mode != ScatterMode::Basic => {
                            multi::show_multi(ui, &painter, plot, w);
                        }
                        SubKind::Scatter => {
                            scatter_input(ui, plot, w);
                            paint_scatter(ui, &painter, plot, w);
                        }
                        SubKind::Histogram => paint_histogram(&painter, plot, w),
                        SubKind::Fft => {
                            fft_input(ui, plot, w);
                            // 保存ボタンを押したフレームの画面が取り込まれるので、重ね描きを消す
                            paint_fft(&painter, plot, w, capture.is_none());
                        }
                    }
                });
            if w.job.is_some() {
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(300));
            }
        });
        if let Some(action) = capture {
            if action != CaptureAction::Clipboard && w.plot_rect.width() < 1.0 {
                platform::warn(tr!(
                    "画像ファイルの保存に失敗しました。",
                    "Failed to save the image file."
                ));
            } else {
                self.request_capture(CaptureTarget::Sub(w.kind), action, w.plot_rect);
            }
        }
        open
    }
}

fn status_text(w: &SubWin) -> String {
    if let Some((m, t)) = &w.status_msg
        && t.elapsed().as_secs_f32() < 3.0
    {
        return m.clone();
    }
    if let Some((t, _)) = &w.job {
        let verb = if matches!(w.kind, SubKind::Fft) {
            tr!("計算中", "Calculating")
        } else {
            tr!("集計中", "Counting")
        };
        return tr!(
            format!(
                "{verb}... 経過 {}",
                format_elapsed(t.elapsed().as_secs_f64())
            ),
            format!(
                "{verb}... {} elapsed",
                format_elapsed(t.elapsed().as_secs_f64())
            )
        );
    }
    match &w.out {
        Output::Scatter(r) => tr!(
            format!("準備完了　点数: {}件", r.points.len()),
            format!("Ready   Points: {}", r.points.len())
        ),
        Output::Histogram(Ok(_)) => tr!("準備完了", "Ready").to_string(),
        Output::Histogram(Err(e)) => bin_error_message(*e).to_string(),
        Output::Fft(Ok(r)) => tr!(
            format!("準備完了　スペクトル点数: {}件", r.freq.len()),
            format!("Ready   Spectrum points: {}", r.freq.len())
        ),
        Output::Fft(Err(e)) => e.clone(),
        Output::Multi(_, r) => tr!(
            format!("準備完了　点数: {}件", r.cols[0].len()),
            format!("Ready   Points: {}", r.cols[0].len())
        ),
        Output::Empty => match w.kind {
            SubKind::Scatter => tr!("準備完了　点数: 0件", "Ready   Points: 0").to_string(),
            SubKind::Fft => tr!(
                "準備完了　スペクトル点数: 0件",
                "Ready   Spectrum points: 0"
            )
            .to_string(),
            _ => tr!("準備完了", "Ready").to_string(),
        },
    }
}

/// 上部のコントロール（ソース・列の選択、目盛り線、集計範囲、情報、出力ボタン）
fn controls(ui: &mut Ui, w: &mut SubWin, sources: &[Source], capture: &mut Option<CaptureAction>) {
    let width = ui.available_width();
    let col_w = ((width - 36.0 - 8.0) / 2.0).trunc();
    let pick = |ui: &mut Ui,
                label: &str,
                src: &mut Option<u64>,
                col: &mut Option<usize>,
                id: &str|
     -> bool {
        let mut changed = false;
        ui.horizontal(|ui| {
            ui.add_sized([32.0, 22.0], egui::Label::new(label));
            let mut idx = index_of(sources, *src);
            if source_combo(ui, (id, "src"), col_w - 12.0, sources, &mut idx).changed() {
                *src = idx.map(|i| sources[i].id);
                *col = None;
                changed = true;
            }
            let names = idx
                .and_then(|i| sources[i].data.as_ref())
                .map(|d| d.names.as_slice());
            if column_combo(ui, (id, "col"), col_w - 12.0, names, col).changed() {
                changed = true;
            }
        });
        changed
    };
    match w.kind {
        SubKind::Scatter => {
            let before = w.mode;
            ui.horizontal(|ui| {
                ui.label(tr!("見せ方:", "View:"));
                for m in ScatterMode::ALL {
                    ui.radio_value(&mut w.mode, m, m.label());
                }
            });
            let (xl, yl) = w.mode.axis_names();
            let mut changed = before != w.mode;
            changed |= pick(ui, xl, &mut w.x_src, &mut w.x_col, "x");
            changed |= pick(ui, yl, &mut w.y_src, &mut w.y_col, "y");
            for (k, name) in w.mode.extra_names().iter().enumerate() {
                let (src, col) = &mut w.extra[k];
                changed |= pick(ui, name, src, col, ["e0", "e1", "e2"][k]);
            }
            if changed {
                w.column_changed(sources);
                w.dense_tex = None;
            }
            scatter_controls(ui, w);
        }
        SubKind::Histogram => {
            if pick(ui, tr!("列:", "Column:"), &mut w.x_src, &mut w.x_col, "x") {
                w.column_changed(sources);
            }
            histogram_controls(ui, w);
        }
        SubKind::Fft => {
            if pick(ui, tr!("列:", "Column:"), &mut w.x_src, &mut w.x_col, "x") {
                w.column_changed(sources);
            }
            ui.horizontal(|ui| {
                ui.add_sized([32.0, 22.0], egui::Label::new(tr!("窓:", "Window:")));
                let before = w.window;
                ComboBox::from_id_salt("fft_window")
                    .width(130.0)
                    .selected_text(window_label(w.window))
                    .show_ui(ui, |ui| {
                        for k in [FftWindow::Rect, FftWindow::Hanning, FftWindow::FlatTop] {
                            ui.selectable_value(&mut w.window, k, window_label(k));
                        }
                    });
                if w.window != before {
                    w.zoom = None;
                }
                if ui.button(tr!("ズーム解除", "Reset zoom")).clicked() {
                    w.zoom = None;
                }
                ui.checkbox(&mut w.db, tr!("dB 表示", "dB"));
            });
        }
    }
    ui.horizontal(|ui| {
        ui.checkbox(&mut w.grid_on, tr!("目盛り線", "Grid lines"));
        ComboBox::from_id_salt("grid_lines")
            .width(60.0)
            .selected_text(grid_label(w.grid_lines))
            .show_ui(ui, |ui| {
                for n in std::iter::once(GRID_AUTO).chain(GRID_LINES_MIN..=GRID_LINES_MAX) {
                    ui.selectable_value(&mut w.grid_lines, n, grid_label(n));
                }
            });
        ui.label(tr!("色...", "Color..."));
        let mut gc = w.grid_color.unwrap_or_else(theme::grid);
        if ui.color_edit_button_srgba(&mut gc).changed() {
            w.grid_color = Some(gc);
        }
    });
    // 切り替えは refresh のキーの違いで集計し直される
    ui.checkbox(
        &mut w.use_view_range,
        tr!(
            "表示中の区間のみ（メイン画面のズーム範囲に連動）",
            "Visible range only (follows the main view zoom)"
        ),
    );
    ui.label(range_label(w));
    ui.label(info_label(w));
    ui.horizontal(|ui| {
        let bw = ((width - 4.0 * 4.0) / 5.0).trunc();
        ui.spacing_mut().item_spacing.x = 4.0;
        if ui
            .add_sized([bw, 24.0], egui::Button::new(tr!("CSV保存", "Save CSV")))
            .clicked()
        {
            save_table(w, true);
        }
        if ui
            .add_sized([bw, 24.0], egui::Button::new(tr!("TSV保存", "Save TSV")))
            .clicked()
        {
            save_table(w, false);
        }
        if ui
            .add_sized([bw, 24.0], egui::Button::new(tr!("BMP保存", "Save BMP")))
            .clicked()
        {
            *capture = Some(CaptureAction::Bmp);
        }
        if ui
            .add_sized([bw, 24.0], egui::Button::new(tr!("PNG保存", "Save PNG")))
            .clicked()
        {
            *capture = Some(CaptureAction::Png);
        }
        if ui
            .add_sized(
                [bw, 24.0],
                egui::Button::new(tr!("クリップボード転送", "Copy to Clipboard")),
            )
            .clicked()
        {
            *capture = Some(CaptureAction::Clipboard);
        }
    });
    ui.add_space(4.0);
}

/// 区分の指定（個数か幅）と下限・上限
fn histogram_controls(ui: &mut Ui, w: &mut SubWin) {
    ui.horizontal(|ui| {
        ui.add_sized([46.0, 22.0], egui::Label::new(tr!("区分:", "Bins:")));
        if ui.radio(!w.by_width, tr!("個数", "Count")).clicked() && w.by_width {
            w.by_width = false;
        }
        let edit = egui::TextEdit::singleline(&mut w.bins_text).desired_width(52.0);
        if ui.add_enabled(!w.by_width, edit).changed()
            && let Some(v) = strtol_prefix(w.bins_text.as_bytes())
            && (HG_BINS_MIN..=HG_BINS_MAX).contains(&v)
        {
            w.bins = v as usize;
        }
        ui.add_space(12.0);
        if ui.radio(w.by_width, tr!("幅", "Width")).clicked() && !w.by_width {
            w.by_width = true;
            // 今の区分に近い、きりのいい幅から始める
            if let Output::Histogram(Ok(r)) = &w.out
                && !r.counts.is_empty()
            {
                let raw = (r.v_max - r.v_min) / r.counts.len() as f64;
                w.set_width(nice_width(raw));
            }
        }
        let edit = egui::TextEdit::singleline(&mut w.width_text).desired_width(72.0);
        if ui.add_enabled(w.by_width, edit).changed()
            && let Ok(v) = w.width_text.trim().parse::<f64>()
            && v > 0.0
            && v.is_finite()
        {
            w.width = v;
        }
    });
    // 空欄のときは、今の横軸の端の値を薄く出す
    let (auto_lo, auto_hi) = match &w.out {
        Output::Histogram(Ok(r)) if !r.counts.is_empty() && r.total > 0 => {
            let hint = |v: f64| {
                let v = fmt_g(v, 6);
                tr!(format!("自動 ({v})"), format!("auto ({v})"))
            };
            (hint(r.v_min), hint(r.v_max))
        }
        _ => {
            let auto = tr!("自動", "auto").to_string();
            (auto.clone(), auto)
        }
    };
    ui.horizontal(|ui| {
        ui.label(tr!("横軸の範囲（値）:", "X axis range (values):"));
        ui.add_space(4.0);
        ui.label(tr!("下限（左端）", "Min (left)"));
        ui.add(
            egui::TextEdit::singleline(&mut w.lo_text)
                .desired_width(110.0)
                .hint_text(auto_lo),
        );
        ui.label(tr!("〜 上限（右端）", "- Max (right)"));
        ui.add(
            egui::TextEdit::singleline(&mut w.hi_text)
                .desired_width(110.0)
                .hint_text(auto_hi),
        );
    });
}

/// 線つなぎと、拡大する軸の選択
fn scatter_controls(ui: &mut Ui, w: &mut SubWin) {
    let mode = w.mode;
    // 総当たりには、線もズームもない
    if mode == ScatterMode::Matrix {
        return;
    }
    ui.horizontal(|ui| {
        ui.checkbox(&mut w.connect, tr!("点を線でつなぐ", "Connect points"));
        ui.separator();
        if mode == ScatterMode::Space {
            ui.label(tr!("向き:", "View from:"));
            let quarter = std::f32::consts::FRAC_PI_2;
            let labels = if w.z_up {
                [
                    tr!("正面(XZ)", "Front (XZ)"),
                    tr!("上(XY)", "Top (XY)"),
                    tr!("横(YZ)", "Side (YZ)"),
                ]
            } else {
                [
                    tr!("正面(XY)", "Front (XY)"),
                    tr!("上(XZ)", "Top (XZ)"),
                    tr!("横(ZY)", "Side (ZY)"),
                ]
            };
            let views = [(0.0, 0.0), (0.0, quarter), (quarter, 0.0)];
            for (label, view) in labels
                .into_iter()
                .zip(views)
                .chain([(tr!("斜め", "Angled"), VIEW_DEFAULT)])
            {
                if ui.button(label).clicked() {
                    (w.view, w.view_scale) = (view, 1.0);
                }
            }
            ui.separator();
            ui.label(tr!("高さ:", "Up:"));
            ui.radio_value(&mut w.z_up, true, "Z");
            ui.radio_value(&mut w.z_up, false, "Y");
            return;
        }
        ui.label(tr!("ズーム:", "Zoom:"));
        ui.radio_value(&mut w.zoom_axes, ZoomAxes::Both, tr!("両方", "Both"));
        ui.radio_value(&mut w.zoom_axes, ZoomAxes::X, tr!("X軸のみ", "X only"));
        ui.radio_value(&mut w.zoom_axes, ZoomAxes::Y, tr!("Y軸のみ", "Y only"));
        let zoomed = w.sc_x.is_some() || w.sc_y.is_some();
        if ui
            .add_enabled(zoomed, egui::Button::new(tr!("ズーム解除", "Reset zoom")))
            .clicked()
        {
            (w.sc_x, w.sc_y) = (None, None);
        }
    });
    if mode == ScatterMode::Overlay
        && ui
            .checkbox(
                &mut w.normalize,
                tr!(
                    "列ごとの範囲にそろえる（大きさの違う列を見比べる）",
                    "Fit each column to the height"
                ),
            )
            .changed()
    {
        w.sc_y = None;
    }
}

fn bin_error_message(e: BinError) -> &'static str {
    match e {
        BinError::Reversed => tr!(
            "上限は下限より大きい値にしてください",
            "Max must be greater than min"
        ),
        BinError::TooMany => tr!(
            "区分が 500 を超えます。幅を大きくするか、範囲を狭めてください",
            "More than 500 bins. Use a larger width or a narrower range"
        ),
    }
}

fn window_label(k: FftWindow) -> &'static str {
    match k {
        FftWindow::Rect => tr!("矩形(生データ)", "Rectangular (raw)"),
        FftWindow::Hanning => tr!("ハニング", "Hanning"),
        FftWindow::FlatTop => tr!("フラットトップ", "Flat top"),
    }
}

fn range_label(w: &SubWin) -> String {
    match w.result_range.filter(|_| !matches!(w.out, Output::Empty)) {
        Some((vr, (a, b))) => tr!(
            format!(
                "集計範囲: {} ({} 〜 {})",
                if vr {
                    tr!(
                        "表示中の区間（メイン画面のズーム範囲）",
                        "visible range (main view zoom)"
                    )
                } else {
                    tr!("データ全域", "all data")
                },
                format_timestamp_ms(a),
                format_timestamp_ms(b)
            ),
            format!(
                "Range: {} ({} - {})",
                if vr {
                    tr!(
                        "表示中の区間（メイン画面のズーム範囲）",
                        "visible range (main view zoom)"
                    )
                } else {
                    tr!("データ全域", "all data")
                },
                format_timestamp_ms(a),
                format_timestamp_ms(b)
            )
        ),
        _ => tr!(
            "集計範囲: (列を選択すると表示されます)",
            "Range: (shown after selecting a column)"
        )
        .to_string(),
    }
}

fn info_label(w: &SubWin) -> String {
    match &w.out {
        Output::Scatter(r) if !r.points.is_empty() => {
            if r.has_regression {
                let rr = r.r_squared.sqrt() * if r.slope >= 0.0 { 1.0 } else { -1.0 };
                tr!(
                    format!(
                        "点数: {}件　相関係数 r = {} (R^2={})　近似直線: y = {} x {}",
                        r.points.len(),
                        fmt_f(rr, 3),
                        fmt_f(r.r_squared, 3),
                        fmt_g(r.slope, 4),
                        fmt_g_signed(r.intercept, 4)
                    ),
                    format!(
                        "Points: {}   r = {} (R^2={})   Fit: y = {} x {}",
                        r.points.len(),
                        fmt_f(rr, 3),
                        fmt_f(r.r_squared, 3),
                        fmt_g(r.slope, 4),
                        fmt_g_signed(r.intercept, 4)
                    )
                )
            } else {
                tr!(
                    format!("点数: {}件", r.points.len()),
                    format!("Points: {}", r.points.len())
                )
            }
        }
        Output::Histogram(Ok(r)) if r.total > 0 || r.outside > 0 => {
            let n = r.counts.len();
            let width = fmt_g((r.v_max - r.v_min) / n.max(1) as f64, 4);
            // 範囲内が 0 件のときの平均・標準偏差は 0 になるだけなので出さない
            let stats = r.total > 0;
            let mut text = tr!(
                format!("件数: {}件　ビン数: {n}　幅: {width}", r.total),
                format!("Count: {}   Bins: {n}   Width: {width}", r.total)
            );
            if stats {
                text += &tr!(
                    format!(
                        "　平均: {}　標準偏差: {}",
                        fmt_g(r.mean, 4),
                        fmt_g(r.std_dev, 4)
                    ),
                    format!(
                        "   Mean: {}   Std dev: {}",
                        fmt_g(r.mean, 4),
                        fmt_g(r.std_dev, 4)
                    )
                );
            }
            if r.outside > 0 {
                text += &tr!(
                    format!("　範囲外: {}件", r.outside),
                    format!("   Outside: {}", r.outside)
                );
            }
            text
        }
        Output::Multi(_, r) => tr!(
            format!("点数: {}件", r.cols[0].len()),
            format!("Points: {}", r.cols[0].len())
        ),
        Output::Fft(Ok(r)) if !r.freq.is_empty() => tr!(
            format!(
                "サンプリング周波数: {} {}　FFT点数(N): {}　スペクトル点数: {}",
                fmt_g(r.fs, 4),
                freq_unit(r),
                r.n,
                r.freq.len()
            ),
            format!(
                "Sampling frequency: {} {}   FFT size (N): {}   Spectrum points: {}",
                fmt_g(r.fs, 4),
                freq_unit(r),
                r.n,
                r.freq.len()
            )
        ),
        _ => String::new(),
    }
}

/// CSV/TSV 保存（デスクトップへ）
fn save_table(w: &SubWin, is_csv: bool) {
    let ext = if is_csv { "csv" } else { "tsv" };
    let path = platform::timestamped_desktop_path(
        &format!("{}_{}", platform::APP_NAME_EN, w.kind.file_tag()),
        ext,
    );
    let res = (|| -> std::io::Result<()> {
        let f = std::fs::File::create(&path)?;
        let mut bw = std::io::BufWriter::new(f);
        match &w.out {
            Output::Scatter(r) => write_table(
                &mut bw,
                &[&r.x_label, &r.y_label],
                r.points
                    .iter()
                    .map(|(x, y)| vec![fmt_g(*x, 6), fmt_g(*y, 6)]),
                is_csv,
            ),
            Output::Histogram(Ok(r)) => {
                let n = r.counts.len();
                let width = if n > 0 {
                    (r.v_max - r.v_min) / n as f64
                } else {
                    0.0
                };
                write_table(
                    &mut bw,
                    &[
                        tr!("ビン下限", "Bin low"),
                        tr!("ビン上限", "Bin high"),
                        tr!("度数", "Frequency"),
                    ],
                    (0..n).map(|i| {
                        vec![
                            fmt_g(r.v_min + i as f64 * width, 6),
                            fmt_g(r.v_min + (i + 1) as f64 * width, 6),
                            r.counts[i].to_string(),
                        ]
                    }),
                    is_csv,
                )
            }
            Output::Multi(_, r) => {
                let labels: Vec<&str> = r.labels.iter().map(String::as_str).collect();
                write_table(
                    &mut bw,
                    &labels,
                    (0..r.cols[0].len()).map(|i| {
                        r.cols
                            .iter()
                            .map(|c| {
                                if c[i].is_finite() {
                                    fmt_g(c[i], 6)
                                } else {
                                    String::new()
                                }
                            })
                            .collect()
                    }),
                    is_csv,
                )
            }
            Output::Fft(Ok(r)) => write_table(
                &mut bw,
                &[
                    &tr!(
                        format!("周波数({})", freq_unit(r)),
                        format!("Frequency ({})", freq_unit(r))
                    ),
                    tr!("振幅", "Amplitude"),
                ],
                r.freq
                    .iter()
                    .zip(&r.amp)
                    .map(|(f, a)| vec![fmt_g(*f, 6), fmt_g(*a, 6)]),
                is_csv,
            ),
            _ => write_table(&mut bw, &[], std::iter::empty(), is_csv),
        }
    })();
    match res {
        Ok(()) => platform::info(&platform::saved_message(&path)),
        Err(_) => platform::warn(tr!(
            "CSV/TSVファイルの保存に失敗しました。",
            "Failed to save the CSV/TSV file."
        )),
    }
}

// ------------------------------------------------------------
// 描画
// ------------------------------------------------------------

fn plot_area(plot: Rect) -> Rect {
    Rect::from_min_max(
        pos2(plot.left() + ML, plot.top() + MT),
        pos2(plot.right() - MR, plot.bottom() - MB),
    )
}

/// 1 つの軸の目盛り
#[derive(Default)]
struct AxisTicks {
    /// （軸上の位置 0〜1, 値）。目盛り線を出さないときは空
    at: Vec<(f64, f64)>,
    /// きりのいい値に置いた（両端の値は別に出さない）
    nice: bool,
}

/// X と Y の目盛り
struct Ticks {
    x: AxisTicks,
    y: AxisTicks,
}

/// 「自動」できりのいい値が 2 つ以上入るときはその位置、それ以外は等分
fn axis_ticks(lines: usize, len: f32, spacing: f32, range: (f64, f64), min_step: f64) -> AxisTicks {
    let divs = grid_divs(lines, len, spacing);
    let (lo, hi) = range;
    let values = if lines == GRID_AUTO {
        nice_ticks(lo, hi, divs, min_step)
    } else {
        Vec::new()
    };
    let (at, nice) = place_ticks(values, lo, hi, divs);
    AxisTicks { at, nice }
}

fn sub_ticks(w: &SubWin, area: Rect, x: (f64, f64), y: (f64, f64), y_min_step: f64) -> Ticks {
    if !w.grid_on {
        return Ticks {
            x: AxisTicks::default(),
            y: AxisTicks::default(),
        };
    }
    Ticks {
        x: axis_ticks(w.grid_lines, area.width(), AUTO_X_SPACING, x, 0.0),
        y: axis_ticks(w.grid_lines, area.height(), AUTO_Y_SPACING, y, y_min_step),
    }
}

/// 白地・目盛り線・枠（3 窓共通）
fn frame_and_grid(p: &Painter, area: Rect, w: &SubWin, ticks: &Ticks) {
    p.rect_filled(area, 0.0, theme::plot_bg());
    let (aw, ah) = (area.width() as i32, area.height() as i32);
    let stroke = Stroke::new(1.0, w.grid_color.unwrap_or_else(theme::grid));
    // 端の目盛りは枠線と重なるので、内側だけに引く
    for &(f, _) in &ticks.x.at {
        let px = frac_px(aw, f);
        if px <= 0 || px >= aw {
            continue;
        }
        let x = area.left() + px as f32 + 0.5;
        p.extend(Shape::dashed_line(
            &[pos2(x, area.top() + 1.0), pos2(x, area.bottom() - 1.0)],
            stroke,
            2.0,
            2.0,
        ));
    }
    for &(f, _) in &ticks.y.at {
        let px = frac_px(ah, f);
        if px <= 0 || px >= ah {
            continue;
        }
        let y = area.bottom() - px as f32 + 0.5;
        p.extend(Shape::dashed_line(
            &[pos2(area.left() + 1.0, y), pos2(area.right() - 1.0, y)],
            stroke,
            2.0,
            2.0,
        ));
    }
    p.rect_stroke(
        area,
        0.0,
        Stroke::new(1.0, theme::graph_border()),
        StrokeKind::Inside,
    );
}

/// 軸 1 本の文字
struct AxisText<'a> {
    /// 両端の値（きりのいい値の軸では出さない）
    lo: &'a str,
    hi: &'a str,
    /// 中間の目盛りの値の書き方
    mid: &'a dyn Fn(f64) -> String,
}

/// 軸ラベルと X 軸タイトル。きりのいい値の軸は目盛りの値だけ、
/// それ以外は両端の値（＋目盛り線ありなら中間の値）を出す
fn axis_labels(
    p: &Painter,
    area: Rect,
    ticks: &Ticks,
    x: AxisText,
    y: AxisText,
    // きりのいい値の X 軸で、右端の目盛りに添える単位
    x_unit: &str,
    title: &str,
) {
    let f = ui_font();
    let c = theme::axis_label();
    let lx = area.left() - ML + 4.0;
    let (aw, ah) = (area.width() as i32, area.height() as i32);
    let below = area.bottom() + 4.0;
    if !ticks.x.nice {
        p.text(
            pos2(area.left(), below),
            Align2::LEFT_TOP,
            x.lo,
            f.clone(),
            c,
        );
        p.text(
            pos2(area.right(), below),
            Align2::RIGHT_TOP,
            x.hi,
            f.clone(),
            c,
        );
    }
    for (i, &(t, v)) in ticks.x.at.iter().enumerate() {
        if !ticks.x.nice && (t <= 0.0 || t >= 1.0) {
            continue;
        }
        let px = area.left() + frac_px(aw, t) as f32;
        let mut s = if ticks.x.nice {
            fmt_g(v, 6)
        } else {
            (x.mid)(v)
        };
        if ticks.x.nice && i + 1 == ticks.x.at.len() && !x_unit.is_empty() {
            s = format!("{s} {x_unit}");
        }
        // 右端に寄った目盛りは、窓の外へはみ出さないように右そろえにする
        let align = if ticks.x.nice && area.right() - px < 24.0 {
            Align2::RIGHT_TOP
        } else {
            Align2::CENTER_TOP
        };
        p.text(pos2(px, below), align, s, f.clone(), c);
    }
    if !ticks.y.nice {
        p.text(pos2(lx, area.top()), Align2::LEFT_TOP, y.hi, f.clone(), c);
        p.text(
            pos2(lx, area.bottom()),
            Align2::LEFT_BOTTOM,
            y.lo,
            f.clone(),
            c,
        );
    }
    for &(t, v) in &ticks.y.at {
        if !ticks.y.nice && (t <= 0.0 || t >= 1.0) {
            continue;
        }
        let py = area.bottom() - frac_px(ah, t) as f32;
        let s = if ticks.y.nice {
            fmt_g(v, 6)
        } else {
            (y.mid)(v)
        };
        p.text(pos2(lx, py), Align2::LEFT_CENTER, s, f.clone(), c);
    }
    // 長い列名は、左右にはみ出さないようにプロットの幅に縮める
    let width = |s: &str| {
        p.layout_no_wrap(s.to_string(), f.clone(), theme::text())
            .size()
            .x
    };
    let title = fit_label(title, area.width(), width);
    p.text(
        pos2(area.center().x, area.bottom() + 16.0),
        Align2::CENTER_TOP,
        title,
        f,
        theme::text(),
    );
}

fn empty_message(p: &Painter, plot: Rect, msg: &str) {
    p.text(
        plot.center(),
        Align2::CENTER_CENTER,
        msg,
        ui_font(),
        theme::axis_label(),
    );
}

/// 散布図の全体表示の範囲（実データ範囲の上下 5% を余白にする）
fn scatter_full(r: &ScatterResult) -> ((f64, f64), (f64, f64)) {
    (pad_range((r.x_min, r.x_max)), pad_range((r.y_min, r.y_max)))
}

/// 範囲の上下に 5% の余白を足す
fn pad_range((lo, hi): (f64, f64)) -> (f64, f64) {
    let mut span = hi - lo;
    if span <= 0.0 {
        span = if hi.abs() > 0.0 { hi.abs() } else { 1.0 };
    }
    (lo - span * 0.05, hi + span * 0.05)
}

/// 範囲 (a, b) を、下端から ratio の位置を動かさずに factor 倍にする。
/// 全体の幅に対して細かすぎる・広すぎる範囲になるときは変えない
fn zoom_range((a, b): (f64, f64), ratio: f64, factor: f64, full: (f64, f64)) -> (f64, f64) {
    let anchor = a + ratio * (b - a);
    let span = (b - a) * factor;
    let whole = full.1 - full.0;
    // 軸の数字が区別できる細かさまで
    let min = (whole * 1e-6).max(a.abs().max(b.abs()) * 1e-12);
    if span < min || span > whole * 20.0 {
        return (a, b);
    }
    let lo = anchor - ratio * span;
    (lo, lo + span)
}

/// 線分のうち、幅 w・高さ h の枠に入る部分（入らなければ None）
fn clip_segment(p: (f64, f64), q: (f64, f64), w: f64, h: f64) -> Option<((f64, f64), (f64, f64))> {
    let (dx, dy) = (q.0 - p.0, q.1 - p.1);
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    for (d, room) in [(-dx, p.0), (dx, w - p.0), (-dy, p.1), (dy, h - p.1)] {
        if d == 0.0 {
            if room < 0.0 {
                return None;
            }
            continue;
        }
        let t = room / d;
        if d < 0.0 {
            t0 = t0.max(t);
        } else {
            t1 = t1.min(t);
        }
        if t0 > t1 {
            return None;
        }
    }
    let at = |t: f64| (p.0 + dx * t, p.1 + dy * t);
    Some((at(t0), at(t1)))
}

/// 画像に 1px の線を打つ（両端は画像の中）
fn draw_line(img: &mut egui::ColorImage, p: (f64, f64), q: (f64, f64), color: Color32) {
    let [w, h] = img.size;
    let steps = (q.0 - p.0).abs().max((q.1 - p.1).abs()).ceil().max(1.0) as usize;
    for i in 0..=steps {
        let t = i as f64 / steps as f64;
        let x = (p.0 + (q.0 - p.0) * t) as usize;
        let y = (p.1 + (q.1 - p.1) * t) as usize;
        if x < w && y < h {
            img.pixels[y * w + x] = color;
        }
    }
}

/// 散布図のホイールズーム・左ドラッグの移動・ダブルクリックでの解除。
/// 軸の数字の上でホイールを回すと、その軸だけを拡大する
fn scatter_input(ui: &Ui, plot: Rect, w: &mut SubWin) {
    let Output::Scatter(r) = &w.out else {
        return;
    };
    if r.points.is_empty() {
        return;
    }
    let (full_x, full_y) = scatter_full(r);
    zoom_input(ui, plot, plot_area(plot), w, full_x, full_y);
}

/// 平面の見せ方の操作。area は点を打つ枠、full_x・full_y は全体表示の範囲
fn zoom_input(
    ui: &Ui,
    plot: Rect,
    area: Rect,
    w: &mut SubWin,
    full_x: (f64, f64),
    full_y: (f64, f64),
) {
    if area.width() <= 0.0 || area.height() <= 0.0 {
        return;
    }
    let resp = ui.interact(
        plot,
        ui.make_persistent_id("scatter_plot"),
        Sense::click_and_drag(),
    );
    if resp.double_clicked() {
        (w.sc_x, w.sc_y) = (None, None);
        return;
    }
    if let Some(p) = resp.hover_pos() {
        let wheel: f32 = ui.input(|i| {
            i.events
                .iter()
                .filter_map(|e| match e {
                    egui::Event::MouseWheel { delta, .. } => Some(delta.y),
                    _ => None,
                })
                .sum()
        });
        if wheel != 0.0 {
            let (zx, zy) = if p.x < area.left() {
                (false, true)
            } else if p.y > area.bottom() {
                (true, false)
            } else {
                w.zoom_axes.flags()
            };
            let factor = if wheel > 0.0 { 0.8 } else { 1.25 };
            if zx {
                let ratio = f64::from((p.x - area.left()) / area.width()).clamp(0.0, 1.0);
                w.sc_x = Some(zoom_range(w.sc_x.unwrap_or(full_x), ratio, factor, full_x));
            }
            if zy {
                let ratio = f64::from((area.bottom() - p.y) / area.height()).clamp(0.0, 1.0);
                w.sc_y = Some(zoom_range(w.sc_y.unwrap_or(full_y), ratio, factor, full_y));
            }
        }
    }
    if resp.dragged_by(PointerButton::Primary) {
        let d = resp.drag_delta();
        let (mx, my) = w.zoom_axes.flags();
        if mx && d.x != 0.0 {
            let (a, b) = w.sc_x.unwrap_or(full_x);
            let shift = -f64::from(d.x / area.width()) * (b - a);
            w.sc_x = Some((a + shift, b + shift));
        }
        if my && d.y != 0.0 {
            let (a, b) = w.sc_y.unwrap_or(full_y);
            let shift = f64::from(d.y / area.height()) * (b - a);
            w.sc_y = Some((a + shift, b + shift));
        }
    }
}

fn paint_scatter(ui: &Ui, p: &Painter, plot: Rect, w: &mut SubWin) {
    let r = match &w.out {
        Output::Scatter(r) if !r.points.is_empty() => r,
        _ => {
            empty_message(
                p,
                plot,
                tr!(
                    "X軸・Y軸の列を選択してください（表示区間内にデータ点がありません）",
                    "Select columns for the X and Y axes (no data points in the range)"
                ),
            );
            return;
        }
    };
    let area = plot_area(plot);
    if area.width() <= 0.0 || area.height() <= 0.0 {
        return;
    }
    let (full_x, full_y) = scatter_full(r);
    let (x_lo, x_hi) = w.sc_x.unwrap_or(full_x);
    let (y_lo, y_hi) = w.sc_y.unwrap_or(full_y);
    let (xs, ys) = (x_hi - x_lo, y_hi - y_lo);
    let ticks = sub_ticks(w, area, (x_lo, x_hi), (y_lo, y_hi), 0.0);
    frame_and_grid(p, area, w, &ticks);
    let (aw, ah) = (area.width().trunc(), area.height().trunc());
    let (fw, fh) = (f64::from(aw), f64::from(ah));
    // データの値 → プロットの左上からの位置
    let to_px = |(x, y): (f64, f64)| ((x - x_lo) / xs * fw, fh - (y - y_lo) / ys * fh);
    let segments = || {
        r.points
            .windows(2)
            .filter_map(|s| clip_segment(to_px(s[0]), to_px(s[1]), fw, fh))
    };
    let screen = |(x, y): (f64, f64)| pos2(area.left() + x as f32, area.top() + y as f32);
    let connect = w.connect;
    let key = format!(
        "{area:?}{}{:?}{:?}{connect}",
        theme::is_dark(),
        (x_lo, x_hi),
        (y_lo, y_hi),
    );
    let color = theme::data1();
    let count = r.points.len();
    multi::draw_cloud(ui, p, area, &mut w.dense_tex, key, count, |put| {
        if connect {
            for (a, b) in segments() {
                put(multi::Mark::Line(a, b, color));
            }
        }
        for &pt in &r.points {
            put(multi::Mark::Dot(to_px(pt), color));
        }
    });
    if r.has_regression {
        let at = |x: f64| to_px((x, r.slope * x + r.intercept));
        if let Some((a, b)) = clip_segment(at(x_lo), at(x_hi), fw, fh) {
            p.line_segment(
                [screen(a), screen(b)],
                Stroke::new(2.0, Color32::from_rgb(220, 0, 0)),
            );
        }
    }
    let g = |v: f64| fmt_g(v, 6);
    // 両端の値は、全体表示ならデータの最小・最大、拡大中は見えている範囲
    let ends = |zoom: Option<(f64, f64)>, data: (f64, f64)| zoom.unwrap_or(data);
    let (ex, ey) = (
        ends(w.sc_x, (r.x_min, r.x_max)),
        ends(w.sc_y, (r.y_min, r.y_max)),
    );
    axis_labels(
        p,
        area,
        &ticks,
        AxisText {
            lo: &g(ex.0),
            hi: &g(ex.1),
            mid: &g,
        },
        AxisText {
            lo: &g(ey.0),
            hi: &g(ey.1),
            mid: &g,
        },
        "",
        &r.x_label,
    );
}

fn paint_histogram(p: &Painter, plot: Rect, w: &SubWin) {
    let r = match &w.out {
        Output::Histogram(Ok(r)) if !r.counts.is_empty() && r.total > 0 => r,
        other => {
            let msg = match other {
                Output::Histogram(Err(e)) => bin_error_message(*e),
                Output::Histogram(Ok(r)) if r.outside > 0 => tr!(
                    "指定した下限・上限の中に値がありません",
                    "No values between min and max"
                ),
                _ => tr!(
                    "列を選択してください（データがありません）",
                    "Select a column (no data)"
                ),
            };
            empty_message(p, plot, msg);
            return;
        }
    };
    let area = plot_area(plot);
    if area.width() <= 0.0 || area.height() <= 0.0 {
        return;
    }
    let max_count = r.max_count;
    // 件数は 1 件より細かく区切らない
    let ticks = sub_ticks(w, area, (r.v_min, r.v_max), (0.0, max_count as f64), 1.0);
    frame_and_grid(p, area, w, &ticks);
    let n = r.counts.len() as i64;
    let (aw, ah) = (area.width().trunc() as i64, area.height().trunc());
    for (b, &cnt) in r.counts.iter().enumerate() {
        let b = b as i64;
        let x1 = area.left() + (aw * b / n) as f32;
        let mut x2 = area.left() + (aw * (b + 1) / n) as f32;
        if x2 > x1 {
            x2 -= 1.0; // 隣のビンとの間に 1px の隙間
        }
        let bar_h = if r.max_count > 0 {
            (cnt as f64 / r.max_count as f64 * f64::from(ah)).trunc() as f32
        } else {
            0.0
        };
        if bar_h <= 0.0 {
            continue;
        }
        let rect = Rect::from_min_max(
            pos2(x1, area.bottom() - bar_h),
            pos2(x2.max(x1 + 1.0), area.bottom()),
        );
        p.rect_filled(rect, 0.0, theme::data1());
        p.rect_stroke(
            rect,
            0.0,
            Stroke::new(1.0, theme::graph_border()),
            StrokeKind::Inside,
        );
    }
    let g = |v: f64| fmt_g(v, 6);
    axis_labels(
        p,
        area,
        &ticks,
        AxisText {
            lo: &g(r.v_min),
            hi: &g(r.v_max),
            mid: &g,
        },
        AxisText {
            lo: "0",
            hi: &max_count.to_string(),
            mid: &|v| (v as i64).to_string(),
        },
        "",
        &r.label,
    );
}

/// FFT の表示範囲（ズームしていなければ全域）
/// 周波数の単位（行番号軸のデータは時間がないため「回/行」）
fn freq_unit(r: &FftResult) -> &'static str {
    if r.per_row {
        tr!("回/行", "cycles/row")
    } else {
        "Hz"
    }
}

fn fft_disp(r: &FftResult, zoom: Option<(f64, f64)>) -> (f64, f64) {
    let max_f = r.freq.last().copied().unwrap_or(0.0);
    let (a, b) = zoom.unwrap_or((0.0, max_f));
    if b <= a { (0.0, max_f) } else { (a, b) }
}

/// FFT のホイールズーム・左ドラッグのパン・ホバー
fn fft_input(ui: &Ui, plot: Rect, w: &mut SubWin) {
    let Output::Fft(Ok(r)) = &w.out else {
        return;
    };
    if r.freq.is_empty() {
        return;
    }
    let area = plot_area(plot);
    let aw = f64::from(area.width());
    if aw <= 0.0 {
        return;
    }
    let max_f = r.freq.last().copied().unwrap_or(0.0);
    let (pos, pressed, released, down, wheel) = ui.input(|i| {
        (
            i.pointer.hover_pos(),
            i.pointer.primary_pressed(),
            i.pointer.primary_released(),
            i.pointer.primary_down(),
            i.events
                .iter()
                .filter_map(|e| match e {
                    egui::Event::MouseWheel { delta, .. } => Some(delta.y),
                    _ => None,
                })
                .sum::<f32>(),
        )
    });
    w.hover = pos.filter(|p| plot.contains(*p));
    if let Some(p) = pos {
        if pressed && p.x >= area.left() && p.x <= area.right() && plot.contains(p) {
            let (a, b) = fft_disp(r, w.zoom);
            w.pan = Some((p.x, a, b));
        }
        if let Some((sx, a, b)) = w.pan
            && down
        {
            let shift = -f64::from(p.x - sx) / aw * (b - a);
            let (mut nmin, mut nmax) = (a + shift, b + shift);
            if nmin < 0.0 {
                nmax -= nmin;
                nmin = 0.0;
            }
            if nmax > max_f {
                nmin -= nmax - max_f;
                nmax = max_f;
            }
            w.zoom = Some((nmin.max(0.0), nmax));
        }
        if wheel != 0.0 && p.x >= area.left() && p.x <= area.right() && plot.contains(p) {
            let (a, b) = fft_disp(r, w.zoom);
            let pivot = a + f64::from(p.x - area.left()) / aw * (b - a);
            let factor = if wheel > 0.0 { 0.8 } else { 1.25 };
            let nmin = (pivot - (pivot - a) * factor).max(0.0);
            let nmax = (pivot + (b - pivot) * factor).min(max_f);
            if nmax - nmin >= 0.001 {
                w.zoom = Some((nmin, nmax));
            }
        }
    }
    if released {
        w.pan = None;
    }
}

/// dB 表示で出す縦の幅
const DB_RANGE: f64 = 100.0;

/// 振幅の dB（振幅 1 が 0 dB。0 は下限の外になる値）
fn amp_db(amp: f64) -> f64 {
    20.0 * amp.max(1e-30).log10()
}

fn paint_fft(p: &Painter, plot: Rect, w: &SubWin, overlays: bool) {
    let r = match &w.out {
        Output::Fft(Ok(r)) if !r.freq.is_empty() => r,
        Output::Fft(Err(e)) => {
            empty_message(p, plot, e);
            return;
        }
        _ => {
            empty_message(p, plot, tr!("列を選択してください", "Select a column"));
            return;
        }
    };
    let area = plot_area(plot);
    if area.width() <= 0.0 || area.height() <= 0.0 {
        return;
    }
    let (dmin, dmax) = fft_disp(r, w.zoom);
    let span = if dmax - dmin > 0.0 { dmax - dmin } else { 1.0 };
    let max_amp = if r.max_amp > 0.000001 { r.max_amp } else { 1.0 };
    // 縦軸の下端と上端。dB は最大から 100dB 下まで
    let level = |a: f64| if w.db { amp_db(a) } else { a };
    let top = level(max_amp);
    let bottom = if w.db { top - DB_RANGE } else { 0.0 };
    let ticks = sub_ticks(w, area, (dmin, dmin + span), (bottom, top), 0.0);
    frame_and_grid(p, area, w, &ticks);
    let (aw, ah) = (
        area.width().trunc() as i64,
        f64::from(area.height().trunc()),
    );
    // 1 ピクセル列ごとに最大の振幅で縦線を引く
    let mut idx = r
        .freq
        .iter()
        .position(|&f| f >= dmin)
        .unwrap_or(r.freq.len());
    for x in 0..=aw {
        let f_end = dmin + span * (x + 1) as f64 / aw as f64;
        let mut mx = 0.0f64;
        let mut has = false;
        while idx < r.freq.len() && r.freq[idx] < f_end {
            mx = mx.max(r.amp[idx]);
            has = true;
            idx += 1;
        }
        if has {
            let px = area.left() + x as f32 + 0.5;
            let h = ((level(mx) - bottom) / (top - bottom)).max(0.0);
            let py =
                (f64::from(area.bottom()) - (h * ah).trunc()).max(f64::from(area.top())) as f32;
            p.line_segment(
                [pos2(px, area.bottom()), pos2(px, py)],
                Stroke::new(1.0, theme::data1()),
            );
        }
    }
    axis_labels(
        p,
        area,
        &ticks,
        AxisText {
            lo: &format!("{} {}", fmt_g(dmin, 3), freq_unit(r)),
            hi: &format!("{} {}", fmt_g(dmax, 3), freq_unit(r)),
            mid: &|v| fmt_g(v, 3),
        },
        AxisText {
            lo: &fmt_g(bottom, 3),
            hi: &if w.db {
                format!("{} dB", fmt_g(top, 3))
            } else {
                fmt_g(top, 4)
            },
            mid: &|v| fmt_g(v, 3),
        },
        freq_unit(r),
        &r.label,
    );
    // クロスヘア＋ツールチップ
    if let Some(m) = w.hover.filter(|m| overlays && area.contains(*m)) {
        p.line_segment(
            [
                pos2(m.x.trunc() + 0.5, area.top()),
                pos2(m.x.trunc() + 0.5, area.bottom()),
            ],
            Stroke::new(1.0, Color32::from_rgb(255, 0, 0)),
        );
        let cur = (dmin + span * f64::from(m.x - area.left()) / f64::from(area.width())).max(0.0);
        let i = r
            .freq
            .iter()
            .position(|&f| f >= cur)
            .unwrap_or(r.freq.len() - 1);
        let value = if w.db {
            format!("{} dB", fmt_f(amp_db(r.amp[i]), 2))
        } else {
            fmt_g(r.amp[i], 6)
        };
        let tip = format!("{} {}\n{value}", fmt_f(cur, 3), freq_unit(r));
        let galley = p.layout_no_wrap(tip, ui_font(), theme::text());
        let size = galley.size() + vec2(12.0, 12.0);
        let mut x = m.x + 10.0;
        if x + size.x > area.right() {
            x = m.x - 10.0 - size.x;
        }
        let rect = Rect::from_min_size(pos2(x, area.top()), size);
        p.rect_filled(rect, 0.0, theme::value_tip_bg());
        p.rect_stroke(
            rect,
            0.0,
            Stroke::new(1.0, theme::value_tip_border()),
            StrokeKind::Inside,
        );
        p.galley(rect.min + vec2(6.0, 6.0), galley, theme::text());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn width_is_rounded_up_to_1_2_5() {
        assert_eq!(nice_width(0.0), 1.0);
        assert_eq!(nice_width(7.3), 10.0);
        assert_eq!(nice_width(13.0), 20.0);
        assert!((nice_width(0.031) - 0.05).abs() < 1e-12);
    }

    #[test]
    fn segments_are_cut_at_the_plot_edges() {
        let clip = |p, q| clip_segment(p, q, 100.0, 50.0);
        assert_eq!(
            clip((-100.0, 25.0), (200.0, 25.0)),
            Some(((0.0, 25.0), (100.0, 25.0)))
        );
        assert_eq!(
            clip((10.0, 10.0), (20.0, 20.0)),
            Some(((10.0, 10.0), (20.0, 20.0)))
        );
        assert_eq!(clip((-10.0, -10.0), (-5.0, 80.0)), None);
    }

    #[test]
    fn zoom_keeps_the_pointed_value_and_stops_at_limits() {
        let full = (0.0, 100.0);
        assert_eq!(zoom_range(full, 0.25, 0.8, full), (5.0, 85.0));
        let mut r = full;
        for _ in 0..500 {
            r = zoom_range(r, 0.3, 0.8, full);
            assert!(r.1 > r.0, "{r:?}");
        }
        for _ in 0..500 {
            r = zoom_range(r, 0.3, 1.25, full);
        }
        assert!(r.1 - r.0 <= 2000.0);
    }

    #[test]
    fn axis_title_stays_inside_the_plot_with_a_long_name() {
        let ctx = egui::Context::default();
        // 1 回目でフォントが使える
        ctx.run_ui(Default::default(), |_| {})
            .textures_delta
            .clear();
        let area = Rect::from_min_size(pos2(80.0, 10.0), vec2(300.0, 200.0));
        let title = format!("CH001{}_END", "0".repeat(200));
        let none = || AxisTicks {
            at: Vec::new(),
            nice: true,
        };
        let ticks = Ticks {
            x: none(),
            y: none(),
        };
        let mid = |v: f64| v.to_string();
        let axis = || AxisText {
            lo: "",
            hi: "",
            mid: &mid,
        };
        let mut out = ctx.run_ui(Default::default(), |ui| {
            axis_labels(ui.painter(), area, &ticks, axis(), axis(), "", &title);
        });
        out.textures_delta.clear();
        let texts: Vec<_> = out
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                Shape::Text(t) => Some((t.galley.text().to_string(), t.visual_bounding_rect())),
                _ => None,
            })
            .collect();
        assert_eq!(texts.len(), 1, "{texts:?}");
        let (text, r) = &texts[0];
        assert!(
            r.left() >= area.left() && r.right() <= area.right(),
            "{text} が枠の外 ({r:?})"
        );
        assert!(text.starts_with("CH") && text.contains('…') && text.ends_with("_END"));
    }
}
