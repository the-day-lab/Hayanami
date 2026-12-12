//! 散布図・ヒストグラム・FFT の別窓（モードレス）
//!
//! 集計は別スレッドで行い、世代番号で古い結果を捨てる（実行中に来た要求は完了後に最新の選択でやり直す）。

use super::app::{App, CaptureAction};
use super::graph::ui_font;
use super::platform;
use super::state::{GRID_LINES_MAX, GRID_LINES_MIN, Source, format_elapsed};
use super::theme;
use super::widgets::{column_combo, source_combo};
use egui::{
    Align2, Color32, ComboBox, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, Ui, ViewportBuilder,
    ViewportId, pos2, vec2,
};

use hayanami::core::analysis::{
    FftResult, FftWindow, HG_BINS_MAX, HG_BINS_MIN, HistogramResult, ScatterResult, auto_bin_count,
    compute_fft, compute_histogram, compute_scatter,
};
use hayanami::core::data::LogData;
use hayanami::core::export::write_table;
use hayanami::core::numfmt::{fmt_f, fmt_g, fmt_g_signed};
use hayanami::core::text::strtol_prefix;
use hayanami::core::time::format_timestamp_ms;
use std::sync::mpsc::{Receiver, channel};
use std::time::Instant;

/// 別窓の種類（画像の取り込み先の判別にも使う）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubKind {
    Scatter,
    Histogram,
    Fft,
    /// 統計ダイアログ（「画像をコピー」の取り込み先）
    Stats,
}

impl SubKind {
    pub fn viewport_id(self) -> ViewportId {
        ViewportId::from_hash_of(("subwin", self as u8))
    }
    /// 出力ファイル名に付ける名前
    pub fn file_tag(self) -> &'static str {
        match self {
            SubKind::Scatter => "scatter",
            SubKind::Histogram => "histogram",
            SubKind::Fft => "fft",
            SubKind::Stats => "stats",
        }
    }
}

// プロットの余白
const ML: f32 = 66.0;
const MR: f32 = 20.0;
const MT: f32 = 10.0;
const MB: f32 = 34.0;

/// 集計結果
enum Output {
    Scatter(ScatterResult),
    Histogram(HistogramResult),
    Fft(Result<FftResult, String>),
    Empty,
}

struct Rebuilt {
    generation: u64,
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
    window: FftWindow,
    // 集計
    generation: u64,
    running: Option<Instant>,
    pending: bool,
    last_req: Option<String>,
    rx: Option<Receiver<Rebuilt>>,
    result_range: Option<(bool, (f64, f64))>,
    out: Output,
    // FFT のズーム・パン・ホバー
    zoom: Option<(f64, f64)>,
    pan: Option<(f32, f64, f64)>,
    hover: Option<Pos2>,
    status_msg: Option<(String, Instant)>,
    plot_rect: Rect,
    dense_tex: Option<(String, egui::TextureHandle)>,
    force: bool,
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
            grid_lines: 3,
            grid_color: None,
            bins: 10,
            bins_text: "10".into(),
            window: FftWindow::Rect,
            generation: 0,
            running: None,
            pending: false,
            last_req: None,
            rx: None,
            result_range: None,
            out: Output::Empty,
            zoom: None,
            pan: None,
            hover: None,
            status_msg: None,
            plot_rect: Rect::NOTHING,
            dense_tex: None,
            force: true,
        }
    }

    fn title(&self) -> &'static str {
        match self.kind {
            SubKind::Scatter => "散布図（XY相関分析）",
            SubKind::Histogram => "ヒストグラム（度数分布）",
            SubKind::Fft | SubKind::Stats => "FFT（周波数解析）",
        }
    }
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
            w.force = true;
        }
    }

    /// メイン画面の表示範囲が変わった（「表示中の区間のみ」の窓だけ集計し直す）
    pub fn view_range_changed(&mut self) {
        for w in &mut self.wins {
            if w.use_view_range {
                w.force = true;
            }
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
            w.force = true;
            self.ctx
                .send_viewport_cmd_to(kind.viewport_id(), egui::ViewportCommand::Focus);
            return;
        }
        if self.sources.is_empty() {
            platform::info("読み込み済みのデータがありません。");
            return;
        }
        self.subs.wins.push(SubWin::new(kind));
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
        if w.running.is_some() {
            w.pending = true;
            return;
        }
        let gen_ = w.generation;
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
        let (kind, x_col, y_col, bins, window) = (w.kind, w.x_col, w.y_col, w.bins, w.window);
        let same = xi.is_some() && xi == yi;
        let (tx, rx) = channel();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let out = match kind {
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
                        Output::Histogram(compute_histogram(&d, c, bins, use_vr.then_some(range)))
                    }
                    _ => Output::Empty,
                },
                SubKind::Fft | SubKind::Stats => match (xd, x_col) {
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
                generation: gen_,
                use_view_range: use_vr,
                range,
                out,
            });
            ctx.request_repaint();
        });
        w.rx = Some(rx);
        w.running = Some(Instant::now());
    }

    /// 選択が変わっていれば（または強制なら）集計し直す
    fn refresh(&self, w: &mut SubWin) {
        let key = format!(
            "{:?}{:?}{:?}{:?}{}{}{:?}",
            index_of(&self.sources, w.x_src),
            w.x_col,
            index_of(&self.sources, w.y_src),
            w.y_col,
            w.use_view_range,
            w.bins,
            w.window
        );
        if !w.force && w.last_req.as_deref() == Some(key.as_str()) {
            return;
        }
        w.force = false;
        w.last_req = Some(key);
        w.generation += 1;
        self.launch(w);
    }

    fn poll(&self, w: &mut SubWin) {
        let Some(rx) = &w.rx else { return };
        let Ok(r) = rx.try_recv() else { return };
        w.rx = None;
        w.running = None;
        if r.generation == w.generation {
            w.result_range = Some((r.use_view_range, r.range));
            w.out = r.out;
            w.dense_tex = None;
        }
        if w.pending {
            w.pending = false;
            self.launch(w);
        }
    }

    fn sub_window_ui(&mut self, ctx: &egui::Context, w: &mut SubWin) -> bool {
        // 消えたソースを選んでいたら未選択に戻す
        for (src, col) in [(&mut w.x_src, &mut w.x_col), (&mut w.y_src, &mut w.y_col)] {
            if src.is_some() && index_of(&self.sources, *src).is_none() {
                *src = None;
                *col = None;
            }
        }
        self.poll(w);
        self.refresh(w);
        let mut open = true;
        let mut builder = ViewportBuilder::default()
            .with_title(w.title())
            .with_inner_size([620.0, 560.0])
            .with_visible(super::dialogs::viewport_exists(ctx, w.kind.viewport_id()));
        if let Some(icon) = super::icon::app_icon() {
            builder = builder.with_icon(icon);
        }
        let sources = self.sources.clone();
        let mut capture: Option<(CaptureAction, Rect)> = None;
        ctx.show_viewport_immediate(w.kind.viewport_id(), builder, |ui, _| {
            if ui.input(|i| i.viewport().close_requested()) {
                open = false;
            }
            egui::Panel::bottom("sub_status")
                .exact_size(22.0)
                .show(ui, |ui| {
                    ui.label(status_text(w));
                });
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE.fill(theme::btnface()).inner_margin(8.0))
                .show(ui, |ui| {
                    controls(ui, w, &sources, &mut capture);
                    let plot = ui.available_rect_before_wrap();
                    w.plot_rect = plot;
                    let painter = ui.painter_at(plot);
                    let capturing = self
                        .capture_pending
                        .is_some_and(|c| c.target == Some(w.kind));
                    match w.kind {
                        SubKind::Scatter => paint_scatter(ui, &painter, plot, w),
                        SubKind::Histogram => paint_histogram(&painter, plot, w),
                        SubKind::Fft | SubKind::Stats => {
                            fft_input(ui, plot, w);
                            paint_fft(&painter, plot, w, !capturing);
                        }
                    }
                });
            if w.running.is_some() {
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(300));
            }
        });
        if let Some((action, rect)) = capture {
            if action == CaptureAction::Bmp && rect.width() < 1.0 {
                platform::warn("BMPファイルの保存に失敗しました。");
            } else {
                self.request_capture(Some(w.kind), action, w.plot_rect);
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
    if let Some(t) = w.running {
        let verb = if matches!(w.kind, SubKind::Fft) {
            "計算中"
        } else {
            "集計中"
        };
        return format!(
            "{verb}... 経過 {}",
            format_elapsed(t.elapsed().as_secs_f64())
        );
    }
    match &w.out {
        Output::Scatter(r) => format!("準備完了　点数: {}件", r.points.len()),
        Output::Histogram(_) => "準備完了".to_string(),
        Output::Fft(Ok(r)) => format!("準備完了　スペクトル点数: {}件", r.freq.len()),
        Output::Fft(Err(e)) => e.clone(),
        Output::Empty => match w.kind {
            SubKind::Scatter => "準備完了　点数: 0件".to_string(),
            SubKind::Fft => "準備完了　スペクトル点数: 0件".to_string(),
            _ => "準備完了".to_string(),
        },
    }
}

/// 上部のコントロール（ソース・列の選択、目盛り線、集計範囲、情報、出力ボタン）
fn controls(
    ui: &mut Ui,
    w: &mut SubWin,
    sources: &[Source],
    capture: &mut Option<(CaptureAction, Rect)>,
) {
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
            if source_combo(ui, (id, "src"), col_w - 12.0, sources, &mut idx) {
                *src = idx.map(|i| sources[i].id);
                *col = None;
                changed = true;
            }
            let names = idx
                .and_then(|i| sources[i].data.as_ref())
                .map(|d| d.names.clone());
            if column_combo(ui, (id, "col"), col_w - 12.0, names.as_deref(), col) {
                changed = true;
            }
        });
        changed
    };
    match w.kind {
        SubKind::Scatter => {
            pick(ui, "X軸:", &mut w.x_src, &mut w.x_col, "x");
            pick(ui, "Y軸:", &mut w.y_src, &mut w.y_col, "y");
        }
        SubKind::Histogram => {
            if pick(ui, "列:", &mut w.x_src, &mut w.x_col, "x") {
                // 列を選び直したらビン数を自動計算し直す（スタージェスの公式）
                let count = index_of(sources, w.x_src)
                    .and_then(|i| sources[i].data.as_ref())
                    .filter(|_| w.x_col.is_some())
                    .map_or(0, |d| d.count());
                w.bins = auto_bin_count(count);
                w.bins_text = w.bins.to_string();
            }
            ui.horizontal(|ui| {
                ui.add_sized([46.0, 22.0], egui::Label::new("ビン数:"));
                if ui
                    .add(egui::TextEdit::singleline(&mut w.bins_text).desired_width(62.0))
                    .changed()
                    && let Some(v) = strtol_prefix(w.bins_text.as_bytes())
                    && (HG_BINS_MIN..=HG_BINS_MAX).contains(&v)
                {
                    w.bins = v as usize;
                }
            });
        }
        SubKind::Fft | SubKind::Stats => {
            if pick(ui, "列:", &mut w.x_src, &mut w.x_col, "x") {
                w.zoom = None;
            }
            ui.horizontal(|ui| {
                ui.add_sized([32.0, 22.0], egui::Label::new("窓:"));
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
                if ui.button("ズーム解除").clicked() {
                    w.zoom = None;
                }
            });
        }
    }
    ui.horizontal(|ui| {
        ui.checkbox(&mut w.grid_on, "目盛り線");
        ComboBox::from_id_salt("grid_lines")
            .width(60.0)
            .selected_text(format!("{}本", w.grid_lines))
            .show_ui(ui, |ui| {
                for n in GRID_LINES_MIN..=GRID_LINES_MAX {
                    ui.selectable_value(&mut w.grid_lines, n, format!("{n}本"));
                }
            });
        ui.label("色...");
        let mut gc = w.grid_color.unwrap_or_else(theme::grid);
        if ui.color_edit_button_srgba(&mut gc).changed() {
            w.grid_color = Some(gc);
        }
    });
    let before = w.use_view_range;
    ui.checkbox(
        &mut w.use_view_range,
        "表示中の区間のみ（メイン画面のズーム範囲に連動）",
    );
    if before != w.use_view_range {
        w.force = true;
    }
    ui.label(range_label(w));
    ui.label(info_label(w));
    ui.horizontal(|ui| {
        let bw = ((width - 4.0 * 3.0) / 4.0).trunc();
        ui.spacing_mut().item_spacing.x = 4.0;
        if ui
            .add_sized([bw, 24.0], egui::Button::new("CSV保存"))
            .clicked()
        {
            save_table(w, true);
        }
        if ui
            .add_sized([bw, 24.0], egui::Button::new("TSV保存"))
            .clicked()
        {
            save_table(w, false);
        }
        if ui
            .add_sized([bw, 24.0], egui::Button::new("BMP保存"))
            .clicked()
        {
            *capture = Some((CaptureAction::Bmp, w.plot_rect));
        }
        if ui
            .add_sized([bw, 24.0], egui::Button::new("クリップボード転送"))
            .clicked()
        {
            *capture = Some((CaptureAction::Clipboard, w.plot_rect));
        }
    });
    ui.add_space(4.0);
}

fn window_label(k: FftWindow) -> &'static str {
    match k {
        FftWindow::Rect => "矩形(生データ)",
        FftWindow::Hanning => "ハニング",
        FftWindow::FlatTop => "フラットトップ",
    }
}

fn result_label(w: &SubWin) -> Option<&str> {
    match &w.out {
        Output::Scatter(r) => Some(&r.x_label),
        Output::Histogram(r) => Some(&r.label),
        Output::Fft(Ok(r)) => Some(&r.label),
        Output::Fft(Err(_)) => Some("err"),
        Output::Empty => None,
    }
}

fn range_label(w: &SubWin) -> String {
    match (result_label(w), w.result_range) {
        (Some(_), Some((vr, (a, b)))) => format!(
            "集計範囲: {} ({} 〜 {})",
            if vr {
                "表示中の区間（メイン画面のズーム範囲）"
            } else {
                "データ全域"
            },
            format_timestamp_ms(a),
            format_timestamp_ms(b)
        ),
        _ => "集計範囲: (列を選択すると表示されます)".to_string(),
    }
}

fn info_label(w: &SubWin) -> String {
    match &w.out {
        Output::Scatter(r) if !r.points.is_empty() => {
            if r.has_regression {
                let rr = r.r_squared.sqrt() * if r.slope >= 0.0 { 1.0 } else { -1.0 };
                format!(
                    "点数: {}件　相関係数 r = {} (R^2={})　近似直線: y = {} x {}",
                    r.points.len(),
                    fmt_f(rr, 3),
                    fmt_f(r.r_squared, 3),
                    fmt_g(r.slope, 4),
                    fmt_g_signed(r.intercept, 4)
                )
            } else {
                format!("点数: {}件", r.points.len())
            }
        }
        Output::Histogram(r) if r.total > 0 => format!(
            "件数: {}件　ビン数: {}　平均: {}　標準偏差: {}",
            r.total,
            r.counts.len(),
            fmt_g(r.mean, 4),
            fmt_g(r.std_dev, 4)
        ),
        Output::Fft(Ok(r)) if !r.freq.is_empty() => format!(
            "サンプリング周波数: {} {}　FFT点数(N): {}　スペクトル点数: {}",
            fmt_g(r.fs, 4),
            freq_unit(r),
            r.n,
            r.freq.len()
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
            Output::Histogram(r) => {
                let n = r.counts.len();
                let width = if n > 0 {
                    (r.v_max - r.v_min) / n as f64
                } else {
                    0.0
                };
                write_table(
                    &mut bw,
                    &["ビン下限", "ビン上限", "度数"],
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
            Output::Fft(Ok(r)) => write_table(
                &mut bw,
                &[&format!("周波数({})", freq_unit(r)), "振幅"],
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
        Err(_) => platform::warn("CSV/TSVファイルの保存に失敗しました。"),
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

/// 白地・目盛り線・枠（3 窓共通）
fn frame_and_grid(p: &Painter, area: Rect, w: &SubWin) {
    p.rect_filled(area, 0.0, theme::plot_bg());
    if w.grid_on && w.grid_lines > 0 {
        let divs = w.grid_lines as i32 + 1;
        let (aw, ah) = (area.width().trunc() as i32, area.height().trunc() as i32);
        for i in 1..divs {
            let x = area.left() + (aw * i / divs) as f32 + 0.5;
            p.extend(Shape::dashed_line(
                &[pos2(x, area.top() + 1.0), pos2(x, area.bottom() - 1.0)],
                Stroke::new(1.0, w.grid_color.unwrap_or_else(theme::grid)),
                2.0,
                2.0,
            ));
            let y = area.bottom() - (ah * i / divs) as f32 + 0.5;
            p.extend(Shape::dashed_line(
                &[pos2(area.left() + 1.0, y), pos2(area.right() - 1.0, y)],
                Stroke::new(1.0, w.grid_color.unwrap_or_else(theme::grid)),
                2.0,
                2.0,
            ));
        }
    }
    p.rect_stroke(
        area,
        0.0,
        Stroke::new(1.0, theme::graph_border()),
        StrokeKind::Inside,
    );
}

/// 軸ラベル（X 両端・Y 上下＋目盛り線ありなら中間）と X 軸タイトル
#[allow(clippy::too_many_arguments)]
fn axis_labels(
    p: &Painter,
    plot: Rect,
    area: Rect,
    w: &SubWin,
    x_lo: &str,
    x_hi: &str,
    y_hi: &str,
    y_lo: &str,
    mid_x: &dyn Fn(f64) -> String,
    mid_y: &dyn Fn(f64) -> String,
    title: &str,
) {
    let f = ui_font();
    let c = theme::axis_label();
    let lx = area.left() - ML + 4.0;
    p.text(
        pos2(area.left(), area.bottom() + 4.0),
        Align2::LEFT_TOP,
        x_lo,
        f.clone(),
        c,
    );
    p.text(
        pos2(area.right(), area.bottom() + 4.0),
        Align2::RIGHT_TOP,
        x_hi,
        f.clone(),
        c,
    );
    p.text(pos2(lx, area.top()), Align2::LEFT_TOP, y_hi, f.clone(), c);
    p.text(
        pos2(lx, area.bottom()),
        Align2::LEFT_BOTTOM,
        y_lo,
        f.clone(),
        c,
    );
    if w.grid_on && w.grid_lines > 0 {
        let divs = w.grid_lines as i32 + 1;
        let (aw, ah) = (area.width().trunc() as i32, area.height().trunc() as i32);
        for i in 1..divs {
            let t = f64::from(i) / f64::from(divs);
            let x = area.left() + (aw * i / divs) as f32;
            p.text(
                pos2(x, area.bottom() + 4.0),
                Align2::CENTER_TOP,
                mid_x(t),
                f.clone(),
                c,
            );
            let y = area.bottom() - (ah * i / divs) as f32;
            p.text(pos2(lx, y), Align2::LEFT_CENTER, mid_y(t), f.clone(), c);
        }
    }
    p.text(
        pos2(area.center().x, area.bottom() + 16.0),
        Align2::CENTER_TOP,
        title,
        f,
        theme::text(),
    );
    let _ = plot;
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

fn paint_scatter(ui: &Ui, p: &Painter, plot: Rect, w: &mut SubWin) {
    let Output::Scatter(r) = &w.out else {
        empty_message(
            p,
            plot,
            "X軸・Y軸の列を選択してください（表示区間内にデータ点がありません）",
        );
        return;
    };
    if r.points.is_empty() {
        empty_message(
            p,
            plot,
            "X軸・Y軸の列を選択してください（表示区間内にデータ点がありません）",
        );
        return;
    }
    let area = plot_area(plot);
    if area.width() <= 0.0 || area.height() <= 0.0 {
        return;
    }
    frame_and_grid(p, area, w);
    // 実データ範囲の上下 5% を余白にする
    let mut xr = r.x_max - r.x_min;
    if xr <= 0.0 {
        xr = if r.x_max.abs() > 0.0 {
            r.x_max.abs()
        } else {
            1.0
        };
    }
    let mut yr = r.y_max - r.y_min;
    if yr <= 0.0 {
        yr = if r.y_max.abs() > 0.0 {
            r.y_max.abs()
        } else {
            1.0
        };
    }
    let (x_lo, x_hi) = (r.x_min - xr * 0.05, r.x_max + xr * 0.05);
    let (y_lo, y_hi) = (r.y_min - yr * 0.05, r.y_max + yr * 0.05);
    let (xs, ys) = (x_hi - x_lo, y_hi - y_lo);
    let (aw, ah) = (area.width().trunc(), area.height().trunc());
    if r.points.len() > 3000 {
        // 点が多いときは 3×3 の点を画像に打ってまとめて描く
        let key = format!(
            "{:?}{}{}{}",
            area,
            r.points.len(),
            w.generation,
            theme::is_dark()
        );
        if w.dense_tex.as_ref().is_none_or(|(k, _)| *k != key) {
            let (iw, ih) = (aw as usize, ah as usize);
            let mut img = egui::ColorImage::filled([iw, ih], Color32::TRANSPARENT);
            for &(x, y) in &r.points {
                let cx = ((x - x_lo) / xs * f64::from(aw)) as i64;
                let cy = ah as i64 - ((y - y_lo) / ys * f64::from(ah)) as i64;
                for dy in -1..=1 {
                    for dx in -1..=1 {
                        let (xx, yy) = (cx + dx, cy + dy);
                        if xx >= 0 && yy >= 0 && (xx as usize) < iw && (yy as usize) < ih {
                            img.pixels[yy as usize * iw + xx as usize] = theme::data1();
                        }
                    }
                }
            }
            let tex = ui
                .ctx()
                .load_texture("scatter_dense", img, egui::TextureOptions::NEAREST);
            w.dense_tex = Some((key, tex));
        }
        if let Some((_, tex)) = &w.dense_tex {
            p.image(
                tex.id(),
                Rect::from_min_size(area.min, vec2(aw, ah)),
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        }
    } else {
        for &(x, y) in &r.points {
            let px = area.left() + ((x - x_lo) / xs * f64::from(aw)).trunc() as f32;
            let py = area.bottom() - ((y - y_lo) / ys * f64::from(ah)).trunc() as f32;
            if area.contains(pos2(px, py)) {
                p.circle_filled(pos2(px, py), 2.0, theme::data1());
            }
        }
    }
    if r.has_regression {
        let clip = p.with_clip_rect(area);
        let y1 = r.slope * x_lo + r.intercept;
        let y2 = r.slope * x_hi + r.intercept;
        let py1 =
            (f64::from(area.bottom()) - (y1 - y_lo) / ys * f64::from(ah)).clamp(-1e5, 1e5) as f32;
        let py2 =
            (f64::from(area.bottom()) - (y2 - y_lo) / ys * f64::from(ah)).clamp(-1e5, 1e5) as f32;
        clip.line_segment(
            [pos2(area.left(), py1), pos2(area.right(), py2)],
            Stroke::new(2.0, Color32::from_rgb(220, 0, 0)),
        );
    }
    let g = |v: f64| fmt_g(v, 6);
    axis_labels(
        p,
        plot,
        area,
        w,
        &g(r.x_min),
        &g(r.x_max),
        &g(r.y_max),
        &g(r.y_min),
        &|t| g(x_lo + xs * t),
        &|t| g(y_lo + ys * t),
        &r.x_label,
    );
}

fn paint_histogram(p: &Painter, plot: Rect, w: &SubWin) {
    let r = match &w.out {
        Output::Histogram(r) if !r.counts.is_empty() && r.total > 0 => r,
        _ => {
            empty_message(p, plot, "列を選択してください（データがありません）");
            return;
        }
    };
    let area = plot_area(plot);
    if area.width() <= 0.0 || area.height() <= 0.0 {
        return;
    }
    frame_and_grid(p, area, w);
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
    let max_count = r.max_count;
    axis_labels(
        p,
        plot,
        area,
        w,
        &g(r.v_min),
        &g(r.v_max),
        &max_count.to_string(),
        "0",
        &|t| g(r.v_min + (r.v_max - r.v_min) * t),
        &|t| ((max_count as f64 * t) as i64).to_string(),
        &r.label,
    );
}

/// FFT の表示範囲（ズームしていなければ全域）
/// 周波数の単位（行番号軸のデータは時間がないため「回/行」）
fn freq_unit(r: &FftResult) -> &'static str {
    if r.per_row { "回/行" } else { "Hz" }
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

fn paint_fft(p: &Painter, plot: Rect, w: &SubWin, overlays: bool) {
    let r = match &w.out {
        Output::Fft(Ok(r)) if !r.freq.is_empty() => r,
        Output::Fft(Err(e)) => {
            empty_message(p, plot, e);
            return;
        }
        _ => {
            empty_message(p, plot, "列を選択してください");
            return;
        }
    };
    let area = plot_area(plot);
    if area.width() <= 0.0 || area.height() <= 0.0 {
        return;
    }
    frame_and_grid(p, area, w);
    let (dmin, dmax) = fft_disp(r, w.zoom);
    let span = if dmax - dmin > 0.0 { dmax - dmin } else { 1.0 };
    let max_amp = if r.max_amp > 0.000001 { r.max_amp } else { 1.0 };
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
            let py = (f64::from(area.bottom()) - (mx / max_amp * ah).trunc())
                .max(f64::from(area.top())) as f32;
            p.line_segment(
                [pos2(px, area.bottom()), pos2(px, py)],
                Stroke::new(1.0, theme::data1()),
            );
        }
    }
    axis_labels(
        p,
        plot,
        area,
        w,
        &format!("{} {}", fmt_g(dmin, 3), freq_unit(r)),
        &format!("{} {}", fmt_g(dmax, 3), freq_unit(r)),
        &fmt_g(max_amp, 4),
        "0",
        &|t| fmt_g(dmin + span * t, 3),
        &|t| fmt_g(max_amp * t, 3),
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
        let tip = format!("{} {}\n{}", fmt_f(cur, 3), freq_unit(r), fmt_g(r.amp[i], 6));
        let galley = p.layout_no_wrap(tip, ui_font(), Color32::BLACK);
        let size = galley.size() + vec2(12.0, 12.0);
        let mut x = m.x + 10.0;
        if x + size.x > area.right() {
            x = m.x - 10.0 - size.x;
        }
        let rect = Rect::from_min_size(pos2(x, area.top()), size);
        p.rect_filled(rect, 0.0, Color32::from_rgb(255, 255, 210));
        p.rect_stroke(
            rect,
            0.0,
            Stroke::new(1.0, Color32::BLACK),
            StrokeKind::Inside,
        );
        p.galley(rect.min + vec2(6.0, 6.0), galley, Color32::BLACK);
    }
}
