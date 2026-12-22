//! メイン画面

use super::config::{self, Config, LanguageMode};
use super::dialogs::Modal;
use super::graph::{DrawCaches, DrawState, column_count};
use super::import::{ImportEvent, ImportManager};
use super::layout::{self, Layout, LayoutGraph};
use super::state::{
    DisplaySettings, GraphState, MAX_SOURCES, Mark, OUTLIER_SIGMA_DEFAULT, Source, WaitingLine,
    ensure_slots, file_stamps, format_elapsed, group_overlays, thinned,
};
use super::subwin::{CaptureTarget, SubKind, SubWindows};
use super::theme::ThemeMode;
use super::{msgbox, platform};
use egui::{Button, Pos2, Rect};
use hayanami::core::export::{ExportBlock, ExportProgress, ExportScope, write_blocks};
use hayanami::core::expr;
use hayanami::core::grouping::group_files;
use hayanami::core::image::RgbImage;
use hayanami::core::lang::set_english;
use hayanami::core::scan::{expand_paths, unique_temp_dir};
use hayanami::core::stats::RegionSnapshot;
use hayanami::tr;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

/// 左ドラッグのパン
pub struct PanDrag {
    pub start_x: f32,
    pub gi: usize,
    pub start: Vec<Option<(f64, f64)>>,
}

/// 境界線ドラッグ（高さ配分）
pub struct ResizeDrag {
    pub i: usize,
    pub j: usize,
    pub top: f32,
    pub bottom: f32,
}

/// 画像として取り込む対象
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureAction {
    Bmp,
    Png,
    Pdf,
    Clipboard,
}

/// 追記の自動追従で、ファイルを調べ直す間隔
const FOLLOW_INTERVAL: std::time::Duration = std::time::Duration::from_secs(2);

/// 画像の取り込みの返事を待つ時間
const CAPTURE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

/// 画像取り込みの依頼（どの画面のどこを、何に使うか）
#[derive(Debug, Clone, Copy)]
pub struct CaptureRequest {
    /// 依頼した時刻
    at: std::time::Instant,
    pub target: CaptureTarget,
    pub action: CaptureAction,
    pub rect: Rect,
    pub ppp: f32,
}

/// 「はい・いいえ」の答え待ちの操作（MessageBox と違い確認で止まらないため、答えが出るまで覚えておく）
pub enum Confirm {
    /// データクリア
    Clear,
    /// データ整理の「削除」（ソース番号）
    Delete(Vec<usize>),
    /// 結合のあと、元データを一覧から消すか（ソース番号）
    RemoveMerged(Vec<usize>),
}

/// 間引いたデータの写し（元のデータ・残す列・間隔が同じなら使い回す）
struct ThinEntry {
    src: std::sync::Weak<hayanami::core::data::LogData>,
    keep: Vec<usize>,
    step: usize,
    data: Arc<hayanami::core::data::LogData>,
}

impl ThinEntry {
    fn is(&self, d: &Arc<hayanami::core::data::LogData>, keep: &[usize], step: usize) -> bool {
        std::ptr::eq(self.src.as_ptr(), Arc::as_ptr(d)) && self.keep == keep && self.step == step
    }
}

/// CSV/TSV 出力の実行中ジョブ
struct ExportJob {
    progress: Arc<ExportProgress>,
    rx: Receiver<Result<PathBuf, String>>,
}

pub struct App {
    pub sources: Vec<Source>,
    next_source_id: u64,
    pub graphs: Vec<GraphState>,
    pub graph_count: usize,
    /// 選んでいるグラフ（枠を持つグラフの番号。最後に選んだものが末尾）。真ん中のパネルの欄はこれらに効く
    pub selected: Vec<usize>,
    /// 間引いたデータ（グラフの番号ごと）と、その写しの置き場
    pub thinned: Vec<Option<Arc<hayanami::core::data::LogData>>>,
    thin_pool: Vec<ThinEntry>,
    /// 最後に読んだレイアウトの演算列（ファイル名, 列名, 式）。あとから読み込んだデータにも作る
    waiting_derived: Vec<(String, String, String)>,
    /// レイアウトから読んだ列の単位（ファイル名, 列名, 単位）。同じ名前のファイルを読み込んだら付ける
    waiting_units: Vec<(String, String, String)>,
    /// 列一覧で絞り込むソース（None はすべて）と列名の絞り込み、クリックで選んだ行（ソース, 列）
    pub list_source: Option<usize>,
    pub list_filter: String,
    pub list_pick: Option<(usize, usize)>,
    /// 列一覧からグラフ領域へドラッグ中の行（ソース, 列）
    pub list_drag: Option<(usize, usize)>,
    /// 目印（時刻の順）
    pub marks: Vec<Mark>,
    pub sync_scale: bool,
    pub sync_timescale: bool,
    pub sync_pan: bool,
    pub sync_time: bool,
    pub sigma_text: String,
    pub outlier_sigma: f64,
    pub diff_enabled: bool,
    pub diff_a: usize,
    pub diff_b: usize,
    pub settings: DisplaySettings,
    pub status: String,
    pub import: ImportManager,
    export: Option<ExportJob>,

    // グラフ上の操作
    pub mouse: Option<Pos2>,
    pub drag: Option<PanDrag>,
    pub resize: Option<ResizeDrag>,
    /// 並べ替えでドラッグ中のグラフ番号
    pub reorder: Option<usize>,
    /// 持っているグラフを見出しから持ち出した（離すと重ねを外す）
    pub split_drag: bool,
    /// つまんでいるグラフの半透明の写し（番号, 大きさ, 左上を原点にした図形）
    pub ghost: Option<(usize, egui::Vec2, Vec<egui::Shape>)>,
    pub right_drag: Option<(usize, Pos2, Pos2)>,
    pub cursor2: Option<f64>,
    pub graph_focused: bool,
    /// グラフの右クリックメニューを開いた位置
    pub menu_pos: Option<egui::Pos2>,
    pub graph_area: Rect,
    /// 左の操作パネルを開いているか（閉じると細い操作列だけになる）
    pub panel_open: bool,
    /// 列一覧を開いているか（閉じると細い帯になる）
    pub list_open: bool,
    /// 最後に egui へ伝えた画面の明暗の選択
    applied_theme: Option<super::theme::ThemeMode>,
    /// 明暗の切替直後に、描画の保存分を作り直す残りフレーム数
    theme_settle: u8,

    pub draw_caches: DrawCaches,
    pub shape_cache: Option<(String, Vec<egui::Shape>)>,

    pub modal: Option<Modal>,
    /// 条件で探す窓（モーダルではない。開いたままメイン画面を操作できる）
    pub events: Option<super::tools::EventsDlg>,
    /// 近似線の窓（モーダルではない）
    pub trend: Option<super::trend::TrendDlg>,
    pub help_open: Option<usize>,
    pub subs: SubWindows,
    pub region_a: Option<RegionSnapshot>,

    // 画像の取り込み
    pub capture_tx: Sender<(CaptureRequest, Arc<egui::ColorImage>)>,
    capture_rx: Receiver<(CaptureRequest, Arc<egui::ColorImage>)>,
    pub capture_pending: Option<CaptureRequest>,
    /// 「はい・いいえ」の答え待ちの操作
    pub pending_confirm: Option<Confirm>,
    /// 「ファイルを開く」が選ばれた（ファイル選択は ui の最後で開く）
    open_requested: bool,
    /// ファイルが書き足されたら自動で読み込み直すか（その回だけ）
    pub follow: bool,
    /// 最後にファイルを調べた時刻
    follow_checked: std::time::Instant,
    /// この起動で貼り付けた表の数（一時ファイルの名前に使う）
    pasted: usize,
    /// レイアウトの保存（真）・読込（偽）が選ばれた（ファイル選択は ui の最後で開く）
    layout_request: Option<bool>,
    /// 起動時の位置合わせが済んだか
    placed: bool,
    /// 窓の下地の色を指定したときの明暗（未指定は None）
    window_bg_dark: Option<bool>,
    /// 表示言語の選び方（設定ファイルに保存する）
    language: LanguageMode,
    /// 今の窓の位置と大きさ（終了時に保存する。起動直後は前回の値）
    window: Option<super::win32::WindowPlace>,
    /// 最近開いたファイル・フォルダ・レイアウト（新しい順。設定ファイルに保存する）
    recent: Vec<PathBuf>,
    /// 表示範囲の履歴（Alt+← / Alt+→、マウスの戻る・進むボタン）
    view_history: super::history::ViewHistory,
    /// 取り消し（Ctrl+Z）の履歴と、記録を始めたときのソースの並び（変わったら履歴を消す）
    undo: super::history::History<UndoState>,
    undo_sources: Vec<u64>,
    /// ビューのタブ（グラフの並びを別々に持つ）
    pub tabs: super::tabs::ViewTabs,
    pub ctx: egui::Context,
}

/// 取り消しで戻す内容（グラフの並び・列・入力欄・目印）。表示範囲は含めない（表示範囲の履歴が受け持つ）
#[derive(Clone, PartialEq)]
pub struct UndoState {
    graphs: Vec<GraphState>,
    graph_count: usize,
    marks: Vec<Mark>,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, config: Config) -> Self {
        let ctx = cc.egui_ctx.clone();
        let (capture_tx, capture_rx) = channel();
        Self {
            sources: Vec::new(),
            next_source_id: 1,
            graphs: GraphState::initial(config.grid_x, config.grid_y),
            // グラフ数は置いた線の数で決まる。始めは中身のない枠 1 つ
            graph_count: 1,
            selected: Vec::new(),
            thinned: Vec::new(),
            thin_pool: Vec::new(),
            waiting_derived: Vec::new(),
            waiting_units: Vec::new(),
            list_source: None,
            list_filter: String::new(),
            list_pick: None,
            list_drag: None,
            marks: Vec::new(),
            sync_scale: false,
            sync_timescale: false,
            sync_pan: false,
            sync_time: false,
            sigma_text: format!("{OUTLIER_SIGMA_DEFAULT:.1}"),
            outlier_sigma: OUTLIER_SIGMA_DEFAULT,
            diff_enabled: false,
            diff_a: 0,
            diff_b: 1,
            settings: config.settings,
            status: tr!("準備完了", "Ready").to_string(),
            import: ImportManager::new(ctx.clone()),
            export: None,
            mouse: None,
            drag: None,
            resize: None,
            reorder: None,
            split_drag: false,
            ghost: None,
            right_drag: None,
            cursor2: None,
            graph_focused: false,
            menu_pos: None,
            graph_area: Rect::NOTHING,
            panel_open: config.panel_open,
            list_open: config.list_open,
            applied_theme: None,
            theme_settle: 0,
            draw_caches: DrawCaches::default(),
            shape_cache: None,
            modal: None,
            events: None,
            trend: None,
            help_open: None,
            subs: SubWindows::default(),
            region_a: None,
            capture_tx,
            capture_rx,
            capture_pending: None,
            pending_confirm: None,
            open_requested: false,
            follow: false,
            follow_checked: std::time::Instant::now(),
            pasted: 0,
            layout_request: None,
            placed: false,
            window_bg_dark: None,
            language: config.language,
            window: config.window,
            recent: config.recent,
            view_history: super::history::ViewHistory::default(),
            undo: super::history::History::default(),
            undo_sources: Vec::new(),
            tabs: super::tabs::ViewTabs::default(),
            ctx,
        }
    }

    /// 確認に答えが出ていれば、続きを行う（「はい」のときだけ）
    fn poll_confirm(&mut self) {
        let Some(yes) = platform::confirm_answer() else {
            return;
        };
        let Some(c) = self.pending_confirm.take() else {
            return;
        };
        if !yes {
            return;
        }
        match c {
            Confirm::Clear => self.do_clear_data(),
            Confirm::Delete(idx) => {
                self.remove_sources(&idx);
                // 番号がずれるので、データ整理の選択を外す
                if let Some(Modal::DataManage(s)) = &mut self.modal {
                    s.clear_selection();
                }
            }
            Confirm::RemoveMerged(idx) => self.remove_sources(&idx),
        }
    }

    /// 描画用の状態のまとめ
    pub fn draw_state(&self) -> DrawState<'_> {
        DrawState {
            sources: &self.sources,
            graphs: &self.graphs,
            graph_count: self.graph_count,
            settings: &self.settings,
            outlier_sigma: self.outlier_sigma,
            diff_enabled: self.diff_enabled,
            diff_a: self.diff_a,
            diff_b: self.diff_b,
            sync_time: self.sync_time,
            sync_timescale: self.sync_timescale,
            ctx: &self.ctx,
            thinned: &self.thinned,
        }
    }

    /// 選んでいるグラフ（使えない番号を除く。最後に選んだものが末尾）
    pub fn selected_graphs(&self) -> Vec<usize> {
        unique(
            self.selected
                .iter()
                .copied()
                .filter(|&gi| gi < self.graph_count && self.graphs[gi].is_frame(gi)),
        )
    }

    /// 最後に選んだグラフ（操作パネルの見出しと欄に出す）。なければ None
    pub fn selected_graph(&self) -> Option<usize> {
        self.selected_graphs().last().copied()
    }

    /// グラフ gi を選ぶ。add なら今の選択に足す（選んであれば外す）
    pub fn select_graph(&mut self, gi: usize, add: bool) {
        self.selected = self.selected_graphs();
        if !add {
            self.selected = vec![gi];
        } else if let Some(k) = self.selected.iter().position(|&s| s == gi) {
            self.selected.remove(k);
        } else {
            self.selected.push(gi);
        }
    }

    /// 番号が変わったあと、選択を新しい番号へ追わせる（消えたものは外す）
    pub fn follow_selection(&mut self, map: impl Fn(usize) -> Option<usize>) {
        self.selected = unique(self.selected.iter().filter_map(|&s| map(s)));
    }

    /// 重ねた線を重ね先のすぐ後ろの番号へ並べ直す（ドラッグ中はしない）
    fn group_overlay_numbers(&mut self) {
        if self.reorder.is_some() || self.list_drag.is_some() || self.graph_count == 0 {
            return;
        }
        if let Some(moved) = group_overlays(&mut self.graphs[..self.graph_count]) {
            self.after_move(&moved);
        }
    }

    /// 間引きを指定したグラフの、間引いたデータを用意する（重ねた線は重ね先の指定に従う）
    pub(super) fn refresh_thinned(&mut self) {
        type Want = Option<(Arc<hayanami::core::data::LogData>, Vec<usize>, usize)>;
        let count = self.graph_count;
        // 1 フレームに数回呼ぶ。どの枠も間引いていなければ（ふつうはこれ）、何も作らずに抜ける
        if !self.graphs[..count]
            .iter()
            .enumerate()
            .any(|(gi, g)| g.is_frame(gi) && g.thin_step().is_some())
        {
            self.thinned.clear();
            self.thin_pool.clear();
            return;
        }
        let want: Vec<Want> = (0..count)
            .map(|gi| {
                let g = &self.graphs[gi];
                let frame = if g.is_frame(gi) {
                    gi
                } else {
                    g.overlay_to.min(count - 1)
                };
                let step = self.graphs[frame].thin_step()?;
                let d = self.sources.get(g.src?)?.data.as_ref()?;
                let mut keep = vec![g.col?];
                keep.extend(g.x_col.filter(|x| Some(*x) != g.col));
                Some((d.clone(), keep, step))
            })
            .collect();
        let mut pool = std::mem::take(&mut self.thin_pool);
        let mut used = vec![false; pool.len()];
        self.thinned = want
            .into_iter()
            .map(|w| {
                let (d, keep, step) = w?;
                if let Some(k) = pool.iter().position(|e| e.is(&d, &keep, step)) {
                    used[k] = true;
                    return Some(pool[k].data.clone());
                }
                let data = Arc::new(thinned(&d, &keep, step));
                pool.push(ThinEntry {
                    src: Arc::downgrade(&d),
                    keep,
                    step,
                    data: data.clone(),
                });
                used.push(true);
                Some(data)
            })
            .collect();
        self.thin_pool = pool
            .into_iter()
            .zip(used)
            .filter_map(|(e, u)| u.then_some(e))
            .collect();
    }

    /// 表示範囲をリセット（全グラフをデータ全体表示へ）
    pub fn reset_view(&mut self) {
        for g in &mut self.graphs {
            g.set_view(0.0, 0.0);
        }
    }

    /// 全グラフの表示範囲（履歴に使う）
    fn views(&self) -> super::history::Views {
        self.graphs
            .iter()
            .map(|g| (g.view_min, g.view_max))
            .collect()
    }

    /// グラフの番号で持っている計算済みの値と、取り消し・表示範囲の履歴を捨てる（ビューを切り替えたとき）
    pub(super) fn forget_graph_caches(&mut self) {
        self.draw_caches = DrawCaches::default();
        self.shape_cache = None;
        self.undo.reset();
        self.view_history.reset();
        self.subs.sources_changed();
    }

    /// ビューのタブの帯（タブが 2 つ以上のときだけ出す）。中身の `CentralPanel` より先に呼ぶ
    fn view_tabs_bar(&mut self, ui: &mut egui::Ui, modal_open: bool) {
        if self.tabs.list.len() < 2 {
            return;
        }
        egui::Panel::top("view_tabs")
            .frame(
                egui::Frame::NONE
                    .fill(super::theme::btnface())
                    .inner_margin(egui::Margin::symmetric(6, 3)),
            )
            .show(ui, |ui| {
                ui.add_enabled_ui(!modal_open, |ui| {
                    ui.horizontal(|ui| {
                        let mut go = None;
                        let mut close = None;
                        for (i, tab) in self.tabs.list.iter().enumerate() {
                            let r = ui
                                .selectable_label(i == self.tabs.current, &tab.name)
                                .on_hover_text(tr!("右クリックで閉じる", "Right-click to close"));
                            if r.clicked() {
                                go = Some(i);
                            }
                            r.context_menu(|ui| {
                                if ui
                                    .button(tr!("このビューを閉じる", "Close this view"))
                                    .clicked()
                                {
                                    ui.close();
                                    close = Some(i);
                                }
                            });
                        }
                        if ui
                            .small_button("+")
                            .on_hover_text(tr!("ビューを追加", "Add a view"))
                            .clicked()
                        {
                            self.add_view_tab();
                        }
                        if let Some(i) = go {
                            self.switch_view_tab(i);
                        }
                        if let Some(i) = close {
                            self.close_view_tab(i);
                        }
                    });
                });
            });
    }

    /// 取り消しの履歴に残す今の状態（表示範囲と近似線は除く。近似線は近似の窓や表示範囲から作り直す値のため）
    fn undo_state(&self) -> UndoState {
        UndoState {
            graphs: self
                .graphs
                .iter()
                .map(|g| GraphState {
                    view_min: 0.0,
                    view_max: 0.0,
                    trend: None,
                    ..g.clone()
                })
                .collect(),
            graph_count: self.graph_count,
            marks: self.marks.clone(),
        }
    }

    /// 操作を 1 手取り消す（redo ならやり直す）。動けなければ音で知らせる。
    /// 表示範囲は今のままにする
    pub fn step_undo(&mut self, redo: bool) {
        let cur = self.undo_state();
        let to = if redo {
            self.undo.forward(&cur)
        } else {
            self.undo.back(&cur)
        };
        let Some(to) = to else {
            super::win32::beep();
            return;
        };
        for (i, mut g) in to.graphs.into_iter().enumerate() {
            if let Some(old) = self.graphs.get_mut(i) {
                (g.view_min, g.view_max) = (old.view_min, old.view_max);
                // 近似線は今のままにする（線が変わったものは描かれない）
                g.trend = old.trend.take();
            }
            match self.graphs.get_mut(i) {
                Some(slot) => *slot = g,
                None => self.graphs.push(g),
            }
        }
        self.graph_count = to.graph_count;
        self.marks = to.marks;
        let count = self.graph_count;
        self.selected.retain(|&g| g < count);
    }

    /// 表示範囲を 1 手戻す（forward なら進める）。動けなければ音で知らせる
    pub fn step_view_history(&mut self, forward: bool) {
        let cur = self.views();
        let to = if forward {
            self.view_history.forward(&cur)
        } else {
            self.view_history.back(&cur)
        };
        let Some(to) = to else {
            super::win32::beep();
            return;
        };
        for (g, (a, b)) in self.graphs.iter_mut().zip(to) {
            g.set_view(a, b);
        }
    }

    /// 「グラフ高さリセット」
    pub fn reset_heights(&mut self) {
        for g in &mut self.graphs {
            g.height_ratio = 1.0;
        }
    }

    // ------------------------------------------------------------
    // 取り込み
    // ------------------------------------------------------------

    /// ドロップ・ファイル選択されたパスを読み込む
    pub fn load_paths(&mut self, paths: Vec<PathBuf>) {
        let (layouts, data): (Vec<PathBuf>, Vec<PathBuf>) =
            paths.into_iter().partition(|p| layout::is_layout_path(p));
        if !data.is_empty() {
            let (logs, zips) = expand_paths(&data);
            for z in zips {
                self.import.start_zip(z);
            }
            self.reset_view();
            self.load_file_groups(logs);
        }
        // レイアウトはデータを積んだあとに当てはめる（読み込み中のデータへは、届いたときに線を結び付ける）。
        // いくつも渡されたら最後のもの
        if let Some(path) = layouts.last() {
            self.load_layout(path);
        }
    }

    /// 利用者が開いたファイル（ドロップ・ファイルを開く・起動時の引数・履歴）を読み込み、履歴に残す
    pub fn open_paths(&mut self, paths: Vec<PathBuf>) {
        for p in paths.iter().rev() {
            // レイアウトは読めたときだけ残す（load_layout の中で）
            if !layout::is_layout_path(p) {
                self.remember(p);
            }
        }
        self.load_paths(paths);
    }

    /// 「最近使ったファイル」の先頭に入れる（同じものは前の位置から外す）
    fn remember(&mut self, path: &std::path::Path) {
        let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
        let same = |p: &PathBuf| p.as_os_str().eq_ignore_ascii_case(path.as_os_str());
        self.recent.retain(|p| !same(p));
        self.recent.insert(0, path);
        self.recent.truncate(config::RECENT_MAX);
    }

    /// 貼り付けた表の文字を一時ファイルに書いて読み込む（Excel などからのコピーはタブ区切り）
    pub fn load_clipboard_text(&mut self, text: &str) {
        if text.lines().count() < 2 {
            self.status = tr!(
                "クリップボードに表がありません",
                "There is no table in the clipboard"
            )
            .to_string();
            return;
        }
        // 名前の末尾を「_数字」にしない（連番として 1 つにつながれないように）
        self.pasted += 1;
        let ext = if text.contains('\t') { "tsv" } else { "csv" };
        let name = tr!(
            format!("貼り付け{}.{ext}", self.pasted),
            format!("pasted{}.{ext}", self.pasted)
        );
        let path = unique_temp_dir().and_then(|dir| {
            self.import.add_temp_dir(dir.clone());
            let path = dir.join(name);
            std::fs::write(&path, text).ok()?;
            Some(path)
        });
        match path {
            Some(path) => self.load_paths(vec![path]),
            None => platform::warn(tr!(
                "一時ファイルを作れませんでした。",
                "Could not create a temporary file."
            )),
        }
    }

    /// ファイル群をシリーズごとにまとめてジョブを積む
    pub fn load_file_groups(&mut self, files: Vec<String>) {
        if files.is_empty() {
            return;
        }
        if self.sources.len() >= MAX_SOURCES {
            platform::warn(tr!(
                "ソースの最大数（32）に達しました。",
                "The maximum number of sources (32) has been reached."
            ));
            return;
        }
        let mut groups = group_files(files);
        let room = MAX_SOURCES - self.sources.len();
        if groups.len() > room {
            platform::warn(&tr!(
                format!(
                    "ソースの最大数（{MAX_SOURCES}）を超えるため、{}件は読み込みませんでした。",
                    groups.len() - room
                ),
                format!(
                    "{} file(s) were not loaded because the maximum number of sources ({MAX_SOURCES}) would be exceeded.",
                    groups.len() - room
                )
            ));
            groups.truncate(room);
        }
        for group in groups {
            let id = self.push_source(None);
            if let Some(s) = self.sources.last_mut() {
                s.files = group.clone();
                s.stamp = file_stamps(&group);
            }
            self.import.enqueue(id, group, Default::default());
        }
    }

    /// 読み込み直す（配置・表示範囲・しきい値などはそのまま）
    pub fn reload(&mut self, indices: &[usize]) {
        for &i in indices {
            let Some(s) = self.sources.get_mut(i) else {
                continue;
            };
            if s.data.is_none() || s.files.is_empty() {
                continue;
            }
            s.stamp = file_stamps(&s.files);
            self.import
                .enqueue(s.id, s.files.clone(), s.read_next.unwrap_or(s.read));
        }
    }

    /// F5：全部を読み込み直す
    pub fn reload_all(&mut self) {
        if self.import.is_busy() {
            return;
        }
        if self.sources.iter().all(|s| s.files.is_empty()) {
            platform::info(tr!(
                "読み込み直せるデータがありません。",
                "There is no data to reload."
            ));
            return;
        }
        self.reload(&(0..self.sources.len()).collect::<Vec<_>>());
    }

    /// 追記の自動追従：大きさか更新日時が変わったファイルがあれば読み込み直す
    fn poll_follow(&mut self, ctx: &egui::Context) {
        if !self.follow {
            return;
        }
        ctx.request_repaint_after(FOLLOW_INTERVAL);
        if self.follow_checked.elapsed() < FOLLOW_INTERVAL
            || self.import.is_busy()
            || self.export.is_some()
        {
            return;
        }
        self.follow_checked = std::time::Instant::now();
        let changed: Vec<usize> = (0..self.sources.len())
            .filter(|&i| {
                let s = &self.sources[i];
                let now = file_stamps(&s.files);
                // 書き換えの途中で一時的に見えないファイルは、次の回に回す
                !s.files.is_empty() && now.iter().all(Option::is_some) && now != s.stamp
            })
            .collect();
        self.reload(&changed);
    }

    /// 読み込み直したデータに入れ替える。読めなかったときは前の内容のまま
    fn finish_reload(
        &mut self,
        idx: usize,
        data: Result<Option<hayanami::core::data::LogData>, String>,
        time: &str,
        opts: hayanami::core::parser::ReadOptions,
    ) {
        // 読み込み設定を変えた読み込みなら、読めたら新しい指定にする（読めなければ前の設定のまま）。
        // 先に積まれていた前の指定での読み込み（追記の追従など）は、指定の切り替えに使わない
        let src = &mut self.sources[idx];
        let changed = src.read_next.take_if(|r| *r == opts);
        let readable = matches!(&data, Ok(Some(d)) if d.count() > 0);
        if let Some(r) = changed.filter(|_| readable) {
            src.read = r;
        } else if changed.is_some() {
            platform::warn(tr!(
                "この読み込み設定では表を読めませんでした。前の設定と内容のままです。",
                "No table could be read with these read settings. The previous settings and data are kept."
            ));
        }
        let Ok(Some(mut new)) = data else {
            self.status = tr!(
                format!("読み込み直しに失敗しました。前の内容のままです({time})"),
                format!("Reload failed. The previous data is kept ({time})")
            );
            return;
        };
        if new.count() == 0 {
            return;
        }
        let Some(old) = self.sources[idx].data.clone() else {
            return;
        };
        // 横軸が日付と行番号の間で変わったら、時間ずらしの量・表示範囲・履歴は前の単位のものなので使えない
        let axis_changed = old.is_row_axis() != new.is_row_axis();
        if axis_changed {
            self.sources[idx].offset_ms = 0.0;
        }
        new.shift_time(self.sources[idx].offset_ms);
        // 演算列を作り直す（列がなくなって計算できないものは飛ばす）
        let mut lost = Vec::new();
        for (name, formula) in &self.sources[idx].derived {
            match expr::evaluate(&new, formula) {
                Ok(values) => {
                    new.push_column(name, values);
                }
                Err(_) => lost.push(name.as_str()),
            }
        }
        // 読み込み設定で列名が変わると式の列が見つからなくなるので、黙って消さずに知らせる
        if changed.is_some() && !lost.is_empty() {
            platform::warn(&tr!(
                format!(
                    "列の名前が変わったため、次の演算列を計算できませんでした：\n{}",
                    lost.join(", ")
                ),
                format!(
                    "These calculated columns could not be computed because the column names changed:\n{}",
                    lost.join(", ")
                )
            ));
        }
        // 末尾を表示していたグラフは、増えた分だけ表示を進める
        let grown = old.last_ts().zip(new.last_ts()).map(|(a, b)| (a, b - a));
        // 列の並びが変わっても、同じ名前の列を選び続ける（今の列の番号 → 新しい番号）
        // 読み込み設定を変えて列名が変わったときは、同じ位置の列を選び続ける
        // （名前で決まった列には位置で割り当てない。2 つのグラフが同じ列を指さないように）
        let by_name: Vec<Option<usize>> = old
            .names
            .iter()
            .map(|name| new.names.iter().position(|n| n == name))
            .collect();
        let mut taken = vec![false; new.names.len()];
        for &c in by_name.iter().flatten() {
            taken[c] = true;
        }
        let by_place = changed.is_some();
        let remap: Vec<Option<usize>> = by_name
            .iter()
            .enumerate()
            .map(|(i, c)| c.or_else(|| (by_place && taken.get(i) == Some(&false)).then_some(i)))
            .collect();
        let same_name = |c: Option<usize>| c.and_then(|c| remap.get(c).copied().flatten());
        let id = self.sources[idx].id;
        // しまってあるビューのグラフも付け替える
        self.tabs.remap_columns(id, same_name);
        if remap.iter().enumerate().any(|(i, c)| *c != Some(i)) {
            // 取り消しの履歴は古い列の番号で持っているので使えない
            self.undo.reset();
        }
        // 横軸が日付と行番号の間で変わったら、目盛りの単位が変わるので表示範囲を全体に戻す
        // 重ねた線は別のデータのグラフにもあるので、表示範囲はどのグラフも全体に戻す
        if axis_changed {
            for g in &mut self.graphs {
                g.set_view(0.0, 0.0);
            }
            self.tabs.reset_views();
            self.view_history.reset();
            self.undo.reset();
        }
        for g in &mut self.graphs {
            if g.src != Some(idx) {
                continue;
            }
            (g.col, g.x_col) = (same_name(g.col), same_name(g.x_col));
            if let Some((end, delta)) = grown.filter(|_| !axis_changed)
                && self.follow
                && g.view_max > g.view_min
                && g.view_max >= end
                && delta > 0.0
            {
                g.set_view(g.view_min + delta, g.view_max + delta);
            }
        }
        let name = new.display_name().to_string();
        self.sources[idx].data = Some(Arc::new(new));
        self.sources[idx].rev += 1;
        self.draw_caches = DrawCaches::default();
        self.shape_cache = None;
        self.subs.sources_changed();
        self.status = tr!(
            format!("{name} を読み込み直しました({time})"),
            format!("{name} reloaded ({time})")
        );
    }

    /// ソースを末尾に足して、その通し番号を返す（data が None は読込中）
    fn push_source(&mut self, data: Option<Arc<hayanami::core::data::LogData>>) -> u64 {
        let id = self.next_source_id;
        self.next_source_id += 1;
        self.sources.push(Source {
            id,
            data,
            ..Source::default()
        });
        id
    }

    fn handle_parsed(
        &mut self,
        id: u64,
        data: Result<Option<hayanami::core::data::LogData>, String>,
        elapsed: f64,
        opts: hayanami::core::parser::ReadOptions,
    ) {
        self.import.job_finished(id);
        let Some(idx) = self.sources.iter().position(|s| s.id == id) else {
            return;
        };
        let remaining = self.import.remaining();
        let time = format_elapsed(elapsed);
        if self.sources[idx].data.is_some() {
            self.finish_reload(idx, data, &time, opts);
            return;
        }
        match data {
            Ok(Some(d)) => {
                let name = d.display_name().to_string();
                self.status = if remaining > 0 {
                    tr!(
                        format!("{name} 読込完了({time}) / 残り{remaining}件読み込み中..."),
                        format!("{name} loaded ({time}) / loading {remaining} more...")
                    )
                } else {
                    tr!(
                        format!("{name} 読込完了({time})"),
                        format!("{name} loaded ({time})")
                    )
                };
                let has_rows = d.count() > 0;
                self.sources[idx].data = Some(Arc::new(d));
                self.bind_waiting(idx);
                if has_rows {
                    // 未選択のグラフへ自動で割り当てる（レイアウトの結び付け待ちは除く）
                    if let Some(g) = self.graphs[..self.graph_count]
                        .iter_mut()
                        .find(|g| g.src.is_none() && g.waiting.is_none())
                    {
                        g.src = Some(idx);
                        (g.col, g.x_col) = (None, None);
                    }
                }
                self.subs.sources_changed();
            }
            Ok(None) => {
                self.status = tr!(
                    format!("読込失敗（対応形式のデータなし）({time})"),
                    format!("Load failed (no data in a supported format) ({time})")
                );
                self.remove_sources(&[idx]);
            }
            Err(e) => {
                self.status = tr!(
                    format!("読込中止（メモリ不足）({time})"),
                    format!("Load canceled (out of memory) ({time})")
                );
                platform::warn(&tr!(
                    format!(
                        "{e}\n他のアプリや読み込み済みのデータを閉じてから、もう一度読み込んでください。"
                    ),
                    format!("{e}\nClose other applications or loaded data, then try again.")
                ));
                self.remove_sources(&[idx]);
            }
        }
    }

    /// 指定のソースを削除し、各グラフの選択を詰め直す
    pub fn remove_sources(&mut self, remove: &[usize]) {
        let mut old_to_new = vec![None; self.sources.len()];
        let mut kept = Vec::new();
        let mut forgotten = Vec::new();
        for (i, s) in std::mem::take(&mut self.sources).into_iter().enumerate() {
            if remove.contains(&i) {
                forgotten.push(s.id);
                continue;
            }
            old_to_new[i] = Some(kept.len());
            kept.push(s);
        }
        self.sources = kept;
        self.import.forget(&forgotten);
        // 消したデータから計算した値を持ち続けない
        self.draw_caches = DrawCaches::default();
        for g in &mut self.graphs {
            if let Some(old) = g.src {
                g.src = old_to_new.get(old).copied().flatten();
                if g.src.is_none() {
                    (g.col, g.x_col) = (None, None);
                }
            }
        }
        self.drop_lines_without_data();
        self.subs.sources_changed();
    }

    /// ソースの並びを変える。order[新しい位置] = 今の番号。グラフが持つ番号も付け替える
    pub fn reorder_sources(&mut self, order: &[usize]) {
        let n = self.sources.len();
        let mut seen = vec![false; n];
        // 全部の番号が 1 回ずつ入っているときだけ受け付ける
        if order.len() != n
            || order
                .iter()
                .any(|&i| i >= n || std::mem::replace(&mut seen[i], true))
        {
            return;
        }
        let mut old_to_new = vec![0; n];
        for (new, &old) in order.iter().enumerate() {
            old_to_new[old] = new;
        }
        let mut old: Vec<Option<_>> = std::mem::take(&mut self.sources)
            .into_iter()
            .map(Some)
            .collect();
        self.sources = order.iter().filter_map(|&i| old[i].take()).collect();
        for g in &mut self.graphs {
            g.src = g.src.and_then(|s| old_to_new.get(s).copied());
        }
        // 番号で持っている計算済みの値・描画の保存分は作り直す
        self.draw_caches = DrawCaches::default();
        self.shape_cache = None;
        self.subs.sources_changed();
    }

    /// 結合などでソースを追加する
    pub fn add_source(&mut self, data: hayanami::core::data::LogData) {
        self.push_source(Some(Arc::new(data)));
        self.bind_waiting(self.sources.len() - 1);
        self.subs.sources_changed();
    }

    /// レイアウトから読んだ単位のうち、ソース idx のファイル名のものを付ける。
    /// overwrite が偽なら、もう単位のある列は変えない
    fn apply_waiting_units(&mut self, idx: usize, overwrite: bool) {
        let Some(s) = self.sources.get_mut(idx) else {
            return;
        };
        let Some(file) = s.data.as_ref().map(|d| d.display_name().to_string()) else {
            return;
        };
        for (_, n, u) in self
            .waiting_units
            .iter()
            .filter(|(f, _, _)| f.eq_ignore_ascii_case(&file))
        {
            if overwrite || s.unit(n).is_none() {
                s.set_unit(n, u);
            }
        }
    }

    /// 読み込んだソース idx へ、レイアウトの結び付け待ちの線をつなぐ（先に演算列を作る）
    fn bind_waiting(&mut self, idx: usize) {
        let Some(name) = self
            .sources
            .get(idx)
            .and_then(|s| s.data.as_ref())
            .map(|d| d.display_name().to_string())
        else {
            return;
        };
        // レイアウトの単位を付ける（もう付けてある列は変えない）
        self.apply_waiting_units(idx, false);
        let derived: Vec<(String, String)> = self
            .waiting_derived
            .iter()
            .filter(|(file, _, _)| file.eq_ignore_ascii_case(&name))
            .map(|(_, n, f)| (n.clone(), f.clone()))
            .collect();
        for (n, formula) in derived {
            let exists = self.sources[idx]
                .data
                .as_ref()
                .is_some_and(|d| d.names.contains(&n));
            if !exists {
                // 列がなくて計算できないときは、作らずに進む
                let _ = self.add_derived(idx, &n, &formula);
            }
        }
        let Some(data) = self.sources[idx].data.clone() else {
            return;
        };
        for g in &mut self.graphs[..self.graph_count] {
            let Some((col, x_col)) = g.waiting.as_ref().and_then(|w| w.find_in(&data)) else {
                continue;
            };
            (g.src, g.col, g.x_col, g.waiting) = (Some(idx), Some(col), x_col, None);
        }
    }

    /// ソース idx のデータを書き換える（計算済みの値と描画の保存分は作り直す）
    pub fn modify_data(&mut self, idx: usize, f: impl FnOnce(&mut hayanami::core::data::LogData)) {
        let Some(data) = self.sources.get_mut(idx).and_then(|s| s.data.as_mut()) else {
            return;
        };
        // ほかでも使っている（別窓の集計中など）ときは、写しを作ってから書き換える
        f(Arc::make_mut(data));
        self.draw_caches = DrawCaches::default();
        self.shape_cache = None;
        self.subs.sources_changed();
    }

    /// ソース idx の時間ずらしを offset ミリ秒にする。日時が 1970 年より前になるときは偽
    pub fn set_offset(&mut self, idx: usize, offset: f64) -> bool {
        let Some(s) = self.sources.get(idx) else {
            return true;
        };
        let (delta, Some(d)) = (offset - s.offset_ms, s.data.as_ref()) else {
            return true;
        };
        if delta == 0.0 {
            return true;
        }
        // 負の時刻は行番号軸の印なので、境目をまたがせない
        let ok = d.first_ts().zip(d.last_ts()).is_none_or(|(a, b)| {
            if d.is_row_axis() {
                b + delta < 0.0
            } else {
                a + delta >= 0.0
            }
        });
        if !ok || !delta.is_finite() {
            return false;
        }
        self.modify_data(idx, |d| d.shift_time(delta));
        self.sources[idx].offset_ms = offset;
        self.sources[idx].rev += 1;
        true
    }

    /// ソース idx に演算列を足す。戻り値は付けた列名
    pub fn add_derived(&mut self, idx: usize, name: &str, formula: &str) -> Result<String, String> {
        let data = self
            .sources
            .get(idx)
            .and_then(|s| s.data.as_ref())
            .ok_or_else(|| tr!("データがありません。", "There is no data.").to_string())?;
        let values = expr::evaluate(data, formula)?;
        let mut added = String::new();
        self.modify_data(idx, |d| added = d.push_column(name, values));
        self.sources[idx]
            .derived
            .push((added.clone(), formula.to_string()));
        Ok(added)
    }

    /// ソース idx の演算列 col の名前を new にする。同じソースのほかの演算列の式の [古い名前] も書き換える
    pub fn rename_derived(&mut self, idx: usize, col: usize, new: &str) -> Result<(), String> {
        let new = new.trim();
        let (Some(src), Some(d)) = (
            self.sources.get(idx),
            self.sources.get(idx).and_then(|s| s.data.as_ref()),
        ) else {
            return Err(tr!("データがありません。", "There is no data.").into());
        };
        let Some(old) = d.names.get(col).cloned() else {
            return Err(tr!("列がありません。", "There is no such column.").into());
        };
        if new == old {
            return Ok(());
        }
        if new.is_empty() {
            return Err(tr!("名前を入れてください。", "Enter a name.").into());
        }
        if d.names.iter().any(|n| n == new) {
            return Err(tr!(
                format!("「{new}」はもうあります。別の名前にしてください。"),
                format!("\"{new}\" already exists. Choose another name.")
            ));
        }
        let Some(pos) = src.derived.iter().position(|(n, _)| *n == old) else {
            return Err(tr!(
                "名前を変えられるのは、足した演算列だけです。",
                "Only added calculated columns can be renamed."
            )
            .into());
        };
        let new = new.to_string();
        // 式は名前を変える前の列名で読む（別の列名の一部は書き換えない）
        let names = d.names.clone();
        self.modify_data(idx, |d| d.names[col] = new.clone());
        let src = &mut self.sources[idx];
        for (_, formula) in src.derived.iter_mut() {
            *formula = expr::rename_column(formula, &names, &old, &new);
        }
        // 単位も新しい名前へ移す
        for (n, _) in src.units.iter_mut().filter(|(n, _)| *n == old) {
            n.clone_from(&new);
        }
        src.derived[pos].0 = new;
        Ok(())
    }

    /// ソース idx の列 col に単位を付ける（空なら外す）
    pub fn set_unit(&mut self, idx: usize, col: usize, unit: &str) -> Result<(), String> {
        let Some(s) = self.sources.get_mut(idx) else {
            return Err(tr!("データがありません。", "There is no data.").into());
        };
        let Some(name) = s.data.as_ref().and_then(|d| d.names.get(col).cloned()) else {
            return Err(tr!("列がありません。", "There is no such column.").into());
        };
        if unit.contains(['\r', '\n']) {
            return Err(tr!("単位は 1 行で書きます。", "Write the unit on one line.").into());
        }
        s.set_unit(&name, unit);
        // 凡例の幅などを測り直す
        self.shape_cache = None;
        Ok(())
    }

    /// 「データクリア」
    pub fn clear_data(&mut self) {
        if self.sources.is_empty() {
            return;
        }
        if self.import.is_busy() {
            platform::warn(tr!(
                "データ読み込み中はクリアできません。\n読み込み完了後に再度お試しください。",
                "Cannot clear while data is loading.\nTry again after loading finishes."
            ));
            return;
        }
        if self.export.is_some() {
            platform::warn(tr!(
                "CSV/TSV出力中はクリアできません。\n出力完了後に再度お試しください。",
                "Cannot clear while exporting CSV/TSV.\nTry again after the export finishes."
            ));
            return;
        }
        // 答えは確認を閉じたフレームで poll_confirm が受け取り、「はい」なら do_clear_data へ
        self.pending_confirm = Some(Confirm::Clear);
        platform::confirm(tr!(
            "読み込んだデータを全て消去します。よろしいですか？",
            "All loaded data will be cleared. Continue?"
        ));
    }

    /// データクリアの本体（確認で「はい」のとき）
    fn do_clear_data(&mut self) {
        // 確認の間に読み込み・出力が始まっていたら消さない
        if self.import.is_busy() || self.export.is_some() {
            return;
        }
        self.sources.clear();
        self.marks.clear();
        // 全部消すので、レイアウトの結び付け待ちも忘れる
        self.waiting_derived.clear();
        self.waiting_units.clear();
        for g in &mut self.graphs {
            g.src = None;
            (g.col, g.x_col) = (None, None);
            g.waiting = None;
            g.set_view(0.0, 0.0);
        }
        // 線がなくなったグラフを外す（中身のない枠 1 つに戻る）
        self.drop_lines_without_data();
        self.draw_caches = DrawCaches::default();
        self.subs.sources_changed();
    }

    /// 「データ整理」を開く前の確認
    pub fn check_can_manage(&self) -> bool {
        if self.sources.is_empty() {
            platform::info(tr!(
                "読み込み済みのデータがありません。",
                "No data is loaded."
            ));
            return false;
        }
        if self.import.is_busy() {
            platform::warn(tr!(
                "データ読み込み中はデータ整理を開けません。\n読み込み完了後に再度お試しください。",
                "Cannot open Data Management while data is loading.\nTry again after loading finishes."
            ));
            return false;
        }
        if self.export.is_some() {
            platform::warn(tr!(
                "CSV/TSV出力中はデータ整理を開けません。\n出力完了後に再度お試しください。",
                "Cannot open Data Management while exporting CSV/TSV.\nTry again after the export finishes."
            ));
            return false;
        }
        true
    }

    // ------------------------------------------------------------
    // CSV/TSV 出力
    // ------------------------------------------------------------

    /// 先頭の表示中グラフの表示範囲
    fn top_visible_graph_range(&self) -> Option<(f64, f64)> {
        let st = self.draw_state();
        (0..self.graph_count).find_map(|gi| {
            let g = &self.graphs[gi];
            if !g.is_frame(gi) || g.src.is_none() || g.col.is_none() {
                return None;
            }
            Some(
                st.range_with_fallback(gi)
                    .unwrap_or((g.view_min, g.view_max)),
            )
        })
    }

    /// 「CSV/TSV 形式で保存」
    pub fn export_data(&mut self, is_csv: bool, scope: ExportScope) {
        if self.export.is_some() {
            platform::warn(tr!(
                "CSV/TSV出力を実行中です。完了までお待ちください。",
                "A CSV/TSV export is running. Please wait until it finishes."
            ));
            return;
        }
        if self.import.is_busy() {
            platform::warn(tr!(
                "データ読み込み中は出力できません。\n読み込み完了後に再度お試しください。",
                "Cannot export while data is loading.\nTry again after loading finishes."
            ));
            return;
        }
        if self.sources.is_empty() {
            platform::info(tr!(
                "読み込み済みのデータがありません。",
                "No data is loaded."
            ));
            return;
        }
        let mut blocks = Vec::new();
        match scope {
            ExportScope::All | ExportScope::ViewRange => {
                let range = if scope == ExportScope::ViewRange {
                    match self.top_visible_graph_range() {
                        Some(r) => Some(r),
                        None => {
                            platform::info(tr!(
                                "表示中のグラフがありません。",
                                "No graph is visible."
                            ));
                            return;
                        }
                    }
                } else {
                    None
                };
                for s in &self.sources {
                    let Some(d) = &s.data else { continue };
                    if d.count() == 0 || d.column_count() == 0 {
                        continue;
                    }
                    let blk = ExportBlock::all_columns(d.clone(), range);
                    if blk.len > 0 {
                        blocks.push(blk);
                    }
                }
            }
            ExportScope::VisibleGraphs => {
                let st = self.draw_state();
                for (gi, g) in self.graphs.iter().take(self.graph_count).enumerate() {
                    let Some((d, col)) = st.data_col(gi).filter(|_| st.is_drawn(gi)) else {
                        continue;
                    };
                    if d.count() == 0 {
                        continue;
                    }
                    let range = st.effective_range(gi).unwrap_or((g.view_min, g.view_max));
                    let blk = ExportBlock::new(d.clone(), vec![col], Some(range));
                    if blk.len > 0 {
                        blocks.push(blk);
                    }
                }
            }
        }
        if blocks.is_empty() {
            platform::info(tr!(
                "出力対象のデータがありません（指定範囲内にデータがありません）。",
                "There is no data to export (no data in the selected range)."
            ));
            return;
        }
        let kind = if is_csv { "csv" } else { "tsv" };
        let path = platform::timestamped_desktop_path(
            &format!("{}_{kind}_{}", platform::APP_NAME_EN, scope.suffix()),
            kind,
        );
        let progress = Arc::new(ExportProgress::default());
        let (tx, rx) = channel();
        let p2 = progress.clone();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let result = (|| {
                let f = std::fs::File::create(&path).map_err(|_| {
                    tr!("ファイルを開けませんでした。", "Could not open the file.").to_string()
                })?;
                let mut w = std::io::BufWriter::with_capacity(1 << 20, f);
                write_blocks(&mut w, &blocks, is_csv, &p2).map_err(|e| {
                    tr!(
                        format!("書き込みに失敗しました。\n{e}"),
                        format!("Writing failed.\n{e}")
                    )
                })?;
                Ok(path)
            })();
            let _ = tx.send(result);
            ctx.request_repaint();
        });
        self.export = Some(ExportJob { progress, rx });
    }

    // ------------------------------------------------------------
    // レイアウト
    // ------------------------------------------------------------

    /// 今のレイアウト
    fn layout(&self) -> Layout {
        let graphs = self.graphs[..self.graph_count]
            .iter()
            .map(|g| {
                let data = g.src.and_then(|i| self.sources.get(i)?.data.as_ref());
                // 結び付けを待っている線は、レイアウトにあったファイル名・列名のまま残す
                if let (None, Some(w)) = (data, &g.waiting) {
                    return LayoutGraph {
                        state: g.clone(),
                        source: Some((w.index, w.file.clone())),
                        column: Some(w.column.clone()),
                        x_column: w.x_column.clone(),
                    };
                }
                LayoutGraph {
                    state: g.clone(),
                    source: g
                        .src
                        .zip(data)
                        .map(|(i, d)| (i, d.display_name().to_string())),
                    column: g.col.zip(data).and_then(|(c, d)| d.names.get(c).cloned()),
                    x_column: g.x_col.zip(data).and_then(|(c, d)| d.names.get(c).cloned()),
                }
            })
            .collect();
        let derived = self
            .sources
            .iter()
            .filter_map(|s| Some((s.data.as_ref()?, &s.derived)))
            .flat_map(|(d, list)| {
                list.iter().map(|(name, formula)| {
                    (d.display_name().to_string(), name.clone(), formula.clone())
                })
            })
            .collect();
        let units = self
            .sources
            .iter()
            .filter_map(|s| Some((s.data.as_ref()?, &s.units)))
            .flat_map(|(d, list)| {
                list.iter()
                    .map(|(name, unit)| (d.display_name().to_string(), name.clone(), unit.clone()))
            })
            .collect();
        Layout {
            marks: self.marks.clone(),
            derived,
            units,
            graph_count: self.graph_count,
            sync_scale: self.sync_scale,
            sync_timescale: self.sync_timescale,
            sync_pan: self.sync_pan,
            sync_time: self.sync_time,
            sigma_text: self.sigma_text.clone(),
            diff_enabled: self.diff_enabled,
            diff_a: self.diff_a,
            diff_b: self.diff_b,
            graphs,
        }
    }

    /// レイアウトを当てはめる。データが見つからなかったグラフは未選択にする
    fn apply_layout(&mut self, layout: Layout) -> usize {
        self.graph_count = layout.graph_count;
        ensure_slots(&mut self.graphs, layout.graphs.len().max(self.graph_count));
        self.selected.clear();
        self.sync_scale = layout.sync_scale;
        self.sync_timescale = layout.sync_timescale;
        self.sync_pan = layout.sync_pan;
        self.sync_time = layout.sync_time;
        if let Ok(v) = layout.sigma_text.trim().parse::<f64>()
            && v >= 0.0
        {
            self.outlier_sigma = v;
            self.sigma_text = layout.sigma_text.clone();
        }
        self.diff_enabled = layout.diff_enabled;
        self.diff_a = layout.diff_a;
        self.diff_b = layout.diff_b;
        // 演算列を先に作る（同じ名前の列があるデータには作らない）。あとから読み込むデータにも作る
        self.waiting_derived.clone_from(&layout.derived);
        for (file, name, formula) in &layout.derived {
            for i in 0..self.sources.len() {
                let wanted = self.sources[i].data.as_ref().is_some_and(|d| {
                    d.display_name().eq_ignore_ascii_case(file) && !d.names.contains(name)
                });
                if wanted {
                    // 列がなくて計算できないときは、作らずに進む（グラフの側で数える）
                    let _ = self.add_derived(i, name, formula);
                }
            }
        }
        // 単位は、読み込み済みのデータに付け（レイアウトの単位で上書き）、あとから読み込むデータにも付ける
        self.waiting_units.clone_from(&layout.units);
        for i in 0..self.sources.len() {
            self.apply_waiting_units(i, true);
        }
        self.shape_cache = None;
        if !layout.marks.is_empty() {
            self.marks = layout.marks;
        }
        let mut missing = 0;
        for (i, saved) in layout.graphs.into_iter().enumerate() {
            let (src, col) = layout::resolve(&self.sources, &saved);
            // 相手のデータがまだないときは、ファイル名・列名で待つ（読み込んだときに結び付ける）
            let waiting = match (&saved.source, &saved.column, col) {
                (Some((index, file)), Some(column), None) => Some(WaitingLine {
                    index: *index,
                    file: file.clone(),
                    column: column.clone(),
                    x_column: saved.x_column.clone(),
                }),
                _ => None,
            };
            missing += usize::from(waiting.is_some());
            let x_col = saved.x_column.as_ref().and_then(|name| {
                let data = self.sources.get(src?)?.data.as_ref()?;
                data.names.iter().position(|n| n == name)
            });
            let (src, x_col) = if waiting.is_some() {
                (None, None)
            } else {
                (src, x_col)
            };
            self.graphs[i] = GraphState {
                src,
                col,
                x_col,
                waiting,
                ..saved.state
            };
        }
        // 先頭のグラフは常に左の列で、ほかへ重ねない
        self.graphs[0].overlay = false;
        self.graphs[0].column = 0;
        self.reset_view();
        if self.sync_time {
            self.sync_all_to_top();
        }
        missing
    }

    fn save_layout(&mut self, path: &std::path::Path) {
        match std::fs::write(path, self.layout().to_text()) {
            Ok(()) => {
                self.status = tr!("レイアウトを保存しました", "Layout saved").to_string();
            }
            Err(e) => platform::warn(&tr!(
                format!("レイアウトを保存できませんでした。\n{e}"),
                format!("Could not save the layout.\n{e}")
            )),
        }
    }

    fn load_layout(&mut self, path: &std::path::Path) {
        let Some(layout) = std::fs::read_to_string(path)
            .ok()
            .and_then(|t| Layout::parse(&t))
        else {
            platform::warn(tr!(
                "レイアウトのファイルを読み込めませんでした。",
                "Could not read the layout file."
            ));
            return;
        };
        self.remember(path);
        let missing = self.apply_layout(layout);
        self.status = if missing == 0 {
            tr!("レイアウトを読み込みました", "Layout loaded").to_string()
        } else {
            tr!(
                format!(
                    "レイアウトを読み込みました（{missing} 本の線はデータがまだありません。該当するファイルを読み込むと表示します）"
                ),
                format!(
                    "Layout loaded ({missing} line(s) have no data yet; they appear when the matching file is loaded)"
                )
            )
        };
    }

    // ------------------------------------------------------------
    // 画像（BMP・PDF・クリップボード）
    // ------------------------------------------------------------

    /// 画面の指定範囲を次のフレームで取り込む（重ね描き要素は消して撮る）
    pub fn request_capture(&mut self, target: CaptureTarget, action: CaptureAction, rect: Rect) {
        if rect.width() < 1.0 || rect.height() < 1.0 || self.capture_pending.is_some() {
            return;
        }
        let req = CaptureRequest {
            at: std::time::Instant::now(),
            target,
            action,
            rect,
            // 別窓は別の画面にあると拡大率が違うので、取り込む窓のものを使う
            ppp: self
                .ctx
                .input_for(target.viewport_id(), |i| i.pixels_per_point),
        };
        self.capture_pending = Some(req);
        // 別窓は poll_events で取り込む（eframe は別窓の取り込み依頼に返事をしない）
        if target != CaptureTarget::Main {
            self.ctx.request_repaint();
            return;
        }
        let tx = self.capture_tx.clone();
        let ctx = self.ctx.clone();
        self.ctx.send_viewport_cmd_to(
            target.viewport_id(),
            egui::ViewportCommand::Screenshot(egui::ScreenshotCallback::new(move |img| {
                let _ = tx.send((req, img));
                ctx.request_repaint();
            })),
        );
        self.ctx.request_repaint();
        self.ctx.request_repaint_after(CAPTURE_TIMEOUT);
    }

    fn crop(img: &egui::ColorImage, rect: Rect, ppp: f32) -> Option<RgbImage> {
        let [iw, ih] = img.size;
        let x0 = ((rect.left() * ppp).round().max(0.0) as usize).min(iw);
        let y0 = ((rect.top() * ppp).round().max(0.0) as usize).min(ih);
        let x1 = ((rect.right() * ppp).round().max(0.0) as usize).min(iw);
        let y1 = ((rect.bottom() * ppp).round().max(0.0) as usize).min(ih);
        if x1 <= x0 || y1 <= y0 {
            return None;
        }
        let (w, h) = (x1 - x0, y1 - y0);
        let mut rgb = Vec::with_capacity(w * h * 3);
        for y in y0..y1 {
            for x in x0..x1 {
                let c = img.pixels[y * iw + x];
                rgb.extend_from_slice(&[c.r(), c.g(), c.b()]);
            }
        }
        Some(RgbImage {
            width: w,
            height: h,
            rgb,
        })
    }

    fn finish_capture(&mut self, req: CaptureRequest, img: &egui::ColorImage) {
        self.capture_pending = None;
        let Some(rgb) = Self::crop(img, req.rect, req.ppp) else {
            return;
        };
        let base = match req.target {
            CaptureTarget::Sub(k) => format!("{}_{}", platform::APP_NAME_EN, k.file_tag()),
            CaptureTarget::Main | CaptureTarget::Stats => platform::APP_NAME_EN.to_string(),
        };
        let save = |ext: &str, bytes: Vec<u8>, failed: &str| {
            let path = platform::timestamped_desktop_path(&format!("{base}_{ext}"), ext);
            match std::fs::write(&path, bytes) {
                Ok(()) => platform::info(&platform::saved_message(&path)),
                Err(_) => platform::warn(failed),
            }
        };
        match req.action {
            CaptureAction::Bmp => save(
                "bmp",
                hayanami::core::image::encode_bmp(&rgb),
                tr!(
                    "BMPファイルの保存に失敗しました。",
                    "Failed to save the BMP file."
                ),
            ),
            CaptureAction::Png => {
                let failed = tr!(
                    "PNGファイルの保存に失敗しました。",
                    "Failed to save the PNG file."
                );
                match hayanami::core::image::encode_png(&rgb) {
                    Some(bytes) => save("png", bytes, failed),
                    None => platform::warn(failed),
                }
            }
            CaptureAction::Pdf => save(
                "pdf",
                hayanami::core::image::encode_pdf(&rgb),
                tr!(
                    "PDFファイルの保存に失敗しました。",
                    "Failed to save the PDF file."
                ),
            ),
            CaptureAction::Clipboard if req.target == CaptureTarget::Stats => {
                // 統計ダイアログの「画像をコピー」
                if platform::clipboard_set_image(&rgb) {
                    platform::info_titled(
                        tr!(
                            "統計情報欄の画像をクリップボードにコピーしました。",
                            "The statistics image was copied to the clipboard."
                        ),
                        tr!("コピー完了", "Copied"),
                    );
                } else {
                    platform::error_titled(
                        tr!("画像のコピーに失敗しました。", "Failed to copy the image."),
                        tr!("エラー", "Error"),
                    );
                }
            }
            CaptureAction::Clipboard => {
                if platform::clipboard_set_image(&rgb) {
                    let msg = tr!(
                        "グラフ画像をクリップボードにコピーしました",
                        "Graph image copied to the clipboard"
                    )
                    .to_string();
                    match req.target {
                        CaptureTarget::Sub(k) => self.subs.set_status(k, msg),
                        CaptureTarget::Main | CaptureTarget::Stats => self.status = msg,
                    }
                } else {
                    platform::warn(platform::clipboard_failed());
                }
            }
        }
    }

    // ------------------------------------------------------------
    // 毎フレームの処理
    // ------------------------------------------------------------

    /// スレッドからの知らせを処理する
    fn poll_events(&mut self, main: Option<windows_sys::Win32::Foundation::HWND>) {
        while let Ok(ev) = self.import.rx.try_recv() {
            match ev {
                ImportEvent::Parsed(id, data, elapsed, opts) => {
                    self.handle_parsed(id, data, elapsed, opts);
                }
                ImportEvent::ZipExpanded(files) => {
                    self.import.zip_finished();
                    if !files.is_empty() {
                        self.reset_view();
                        self.load_file_groups(files);
                    }
                }
            }
        }
        if let Some(job) = &self.export
            && let Ok(res) = job.rx.try_recv()
        {
            self.export = None;
            match res {
                Ok(path) => {
                    self.status = tr!("CSV/TSV出力完了", "CSV/TSV export finished").to_string();
                    platform::info(&platform::saved_message(&path));
                }
                Err(e) => {
                    self.status = tr!("CSV/TSV出力失敗", "CSV/TSV export failed").to_string();
                    platform::error(&e);
                }
            }
        }
        while let Ok((req, img)) = self.capture_rx.try_recv() {
            self.finish_capture(req, &img);
        }
        if let Some(req) = self.capture_pending
            && let Some(title) = req.target.window_title()
        {
            match main.and_then(|m| super::win32::capture_window(m, title)) {
                Some(img) => self.finish_capture(req, &img),
                None => {
                    self.capture_pending = None;
                    platform::warn(tr!(
                        "画像の取り込みに失敗しました。",
                        "Failed to capture the image."
                    ));
                }
            }
        }
        // 取り込みの返事が来ないまま（窓を隠した等）だと、次の保存を受け付けなくなる
        if self
            .capture_pending
            .is_some_and(|c| c.at.elapsed() >= CAPTURE_TIMEOUT)
        {
            self.capture_pending = None;
        }
    }

    /// ステータスバーの文言（読込中・ZIP 展開中・出力中は経過・進捗を出す）
    fn status_text(&self) -> String {
        if let Some((n, start)) = self.import.active_info() {
            return tr!(
                format!(
                    "読み込み中... ({n}件) 経過 {}",
                    format_elapsed(start.elapsed().as_secs_f64())
                ),
                format!(
                    "Loading... ({n} files) {} elapsed",
                    format_elapsed(start.elapsed().as_secs_f64())
                )
            );
        }
        if let Some((n, start)) = self.import.zip_info() {
            return tr!(
                format!(
                    "ZIP展開中... ({n}件) 経過 {}",
                    format_elapsed(start.elapsed().as_secs_f64())
                ),
                format!(
                    "Extracting ZIP... ({n} files) {} elapsed",
                    format_elapsed(start.elapsed().as_secs_f64())
                )
            );
        }
        if let Some(job) = &self.export {
            return tr!(
                format!("CSV/TSV出力中... {}%", job.progress.percent()),
                format!("Exporting CSV/TSV... {}%", job.progress.percent())
            );
        }
        self.status.clone()
    }

    /// 表示設定の明暗（ライト・ダーク・Windows に合わせる）を egui と描画側へ反映する
    fn apply_theme(&mut self, ctx: &egui::Context) {
        use super::theme::ThemeMode;
        if self.applied_theme != Some(self.settings.theme) {
            self.applied_theme = Some(self.settings.theme);
            ctx.set_theme(match self.settings.theme {
                ThemeMode::Light => egui::ThemePreference::Light,
                ThemeMode::Dark => egui::ThemePreference::Dark,
                ThemeMode::System => egui::ThemePreference::System,
            });
            self.theme_settle = 3;
        }
        let dark = ctx.theme() == egui::Theme::Dark;
        if dark != super::theme::is_dark() {
            self.theme_settle = 3;
        }
        super::theme::set_dark(dark);
        // 切替で egui が文字の画像を作り直すため、前のフレームの文字を含む保存分は使えない
        if self.theme_settle > 0 {
            self.theme_settle -= 1;
            self.shape_cache = None;
            ctx.request_repaint();
        }
    }

    /// 終了時に設定ファイルへ保存する内容
    fn config(&self) -> Config {
        Config {
            settings: self.settings.clone(),
            language: self.language,
            panel_open: self.panel_open,
            list_open: self.list_open,
            // 目盛りはグラフごと。次の起動の既定には先頭のグラフの値を使う
            grid_x: self.graphs[0].grid_x,
            grid_y: self.graphs[0].grid_y,
            window: self.window,
            recent: self.recent.clone(),
        }
    }

    /// 表示言語を切り替える（窓の題名と、下の状態欄も合わせる）
    fn set_language(&mut self, ctx: &egui::Context, mode: LanguageMode) {
        self.language = mode;
        set_english(mode.is_english());
        ctx.send_viewport_cmd(egui::ViewportCommand::Title(platform::window_title()));
        self.status = tr!("準備完了", "Ready").to_string();
    }

    fn menu_bar(&mut self, ui: &mut egui::Ui) {
        egui::MenuBar::new().ui(ui, |ui| {
            ui.menu_button(tr!("ファイル(F)", "File (F)"), |ui| {
                if ui
                    .button(tr!("ファイルを開く(O)", "Open file (O)"))
                    .clicked()
                {
                    ui.close();
                    self.open_requested = true;
                }
                self.recent_menu(ui);
                if ui
                    .button(tr!(
                        "クリップボードから読み込み (Ctrl+V)",
                        "Load from clipboard (Ctrl+V)"
                    ))
                    .clicked()
                {
                    ui.close();
                    let text = platform::clipboard_get_text().unwrap_or_default();
                    self.load_clipboard_text(&text);
                }
                if ui.button(tr!("読み込み直し (F5)", "Reload (F5)")).clicked() {
                    ui.close();
                    self.reload_all();
                }
                ui.checkbox(
                    &mut self.follow,
                    tr!("追記を自動で読み込み直す", "Follow appended data"),
                );
                ui.separator();
                for (title, is_csv) in [
                    (tr!("CSV形式で保存(C)", "Save as CSV (C)"), true),
                    (tr!("TSV形式で保存(T)", "Save as TSV (T)"), false),
                ] {
                    ui.menu_button(title, |ui| {
                        for (label, scope) in [
                            (tr!("すべて保存", "Everything"), ExportScope::All),
                            (
                                tr!(
                                    "表示中の時間軸区間ですべて",
                                    "All data in the visible time range"
                                ),
                                ExportScope::ViewRange,
                            ),
                            (
                                tr!("表示中グラフのみ", "Visible graphs only"),
                                ExportScope::VisibleGraphs,
                            ),
                        ] {
                            if ui.button(label).clicked() {
                                ui.close();
                                self.export_data(is_csv, scope);
                            }
                        }
                    });
                }
                if ui
                    .button(tr!("BMP形式で保存(B)", "Save as BMP (B)"))
                    .clicked()
                {
                    ui.close();
                    self.request_capture(CaptureTarget::Main, CaptureAction::Bmp, self.graph_area);
                }
                if ui
                    .button(tr!("PNG形式で保存(N)", "Save as PNG (N)"))
                    .clicked()
                {
                    ui.close();
                    self.request_capture(CaptureTarget::Main, CaptureAction::Png, self.graph_area);
                }
                if ui
                    .button(tr!("PDF形式で保存(P)", "Save as PDF (P)"))
                    .clicked()
                {
                    ui.close();
                    self.request_capture(CaptureTarget::Main, CaptureAction::Pdf, self.graph_area);
                }
                ui.separator();
                for (label, save) in [
                    (tr!("レイアウトを保存", "Save layout"), true),
                    (tr!("レイアウトを読み込む", "Load layout"), false),
                ] {
                    if ui.button(label).clicked() {
                        ui.close();
                        self.layout_request = Some(save);
                    }
                }
                ui.separator();
                if ui.button(tr!("終了(X)", "Exit (X)")).clicked() {
                    ui.close();
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });
            ui.menu_button(tr!("操作(O)", "Actions (O)"), |ui| {
                if ui.button(tr!("データ整理", "Data Management")).clicked() {
                    ui.close();
                    if self.check_can_manage() {
                        self.modal = Some(Modal::data_manage());
                    }
                }
                if ui.button(tr!("データクリア", "Clear Data")).clicked() {
                    ui.close();
                    self.clear_data();
                }
                if ui.button(tr!("時間ずらし", "Time Offset")).clicked() {
                    ui.close();
                    if self.check_can_manage() {
                        self.modal = Some(Modal::time_shift(&self.sources));
                    }
                }
                if ui
                    .button(tr!("演算列の追加", "Add Calculated Column"))
                    .clicked()
                {
                    ui.close();
                    if self.check_can_manage() {
                        self.modal = Some(Modal::derived_column());
                    }
                }
                if ui
                    .button(tr!("目印の一覧 (M で追加)", "Marks (M adds)"))
                    .clicked()
                {
                    ui.close();
                    self.modal = Some(Modal::marks());
                }
                if ui
                    .button(tr!("条件で探す（→目印）", "Find Events (to marks)"))
                    .clicked()
                {
                    ui.close();
                    self.open_events(None);
                }
                ui.separator();
                for (label, forward) in [
                    (tr!("前の超過区間", "Previous violation"), false),
                    (tr!("次の超過区間", "Next violation"), true),
                ] {
                    if ui.button(label).clicked() {
                        ui.close();
                        self.jump_threshold(forward);
                    }
                }
                ui.separator();
                if ui
                    .button(tr!("クリップボード転送", "Copy to Clipboard"))
                    .clicked()
                {
                    ui.close();
                    self.request_capture(
                        CaptureTarget::Main,
                        CaptureAction::Clipboard,
                        self.graph_area,
                    );
                }
            });
            ui.menu_button(tr!("表示(V)", "View (V)"), |ui| {
                ui.menu_button(tr!("テーマ", "Theme"), |ui| {
                    for (mode, text) in ThemeMode::choices() {
                        if ui.radio(self.settings.theme == mode, text).clicked() {
                            ui.close();
                            self.settings.theme = mode;
                        }
                    }
                });
                // どちらの言語の画面でも探せるよう、項目名は 2 言語で出す
                ui.menu_button(tr!("言語", "Language"), |ui| {
                    for (mode, text) in [
                        (
                            LanguageMode::System,
                            tr!("Windowsに合わせる", "Follow Windows"),
                        ),
                        (LanguageMode::Japanese, "日本語"),
                        (LanguageMode::English, "English"),
                    ] {
                        if ui.radio(self.language == mode, text).clicked() {
                            ui.close();
                            self.set_language(ui.ctx(), mode);
                        }
                    }
                });
                let label = if self.panel_open {
                    tr!("操作パネルを閉じる (Ctrl+B)", "Close side panel (Ctrl+B)")
                } else {
                    tr!("操作パネルを開く (Ctrl+B)", "Open side panel (Ctrl+B)")
                };
                if ui.button(label).clicked() {
                    ui.close();
                    self.panel_open = !self.panel_open;
                }
                let label = if self.list_open {
                    tr!("列一覧を閉じる", "Close column list")
                } else {
                    tr!("列一覧を開く", "Open column list")
                };
                if ui.button(label).clicked() {
                    ui.close();
                    self.list_open = !self.list_open;
                }
                if ui.button(tr!("表示設定", "Display Settings")).clicked() {
                    ui.close();
                    self.modal = Some(Modal::display_settings(&self.settings));
                }
                ui.separator();
                if ui
                    .button(tr!("表示範囲の指定 (Ctrl+G)", "Go to Time Range (Ctrl+G)"))
                    .clicked()
                {
                    ui.close();
                    self.open_range_dialog();
                }
                ui.menu_button(tr!("Y軸を対数にする", "Logarithmic Y axis"), |ui| {
                    for (i, g) in self.graphs.iter_mut().take(self.graph_count).enumerate() {
                        ui.checkbox(
                            &mut g.log_y,
                            tr!(format!("グラフ{}", i + 1), format!("Graph {}", i + 1)),
                        );
                    }
                });
                self.all_x_axis_menu(ui);
                if ui.button(tr!("スケールリセット", "Reset Scale")).clicked() {
                    ui.close();
                    self.reset_view();
                }
                if ui
                    .button(tr!("ビューを追加（別の並びのタブ）", "Add View (tab)"))
                    .clicked()
                {
                    ui.close();
                    self.add_view_tab();
                }
                if ui
                    .add_enabled(
                        self.tabs.list.len() > 1,
                        egui::Button::new(tr!("このビューを閉じる", "Close This View")),
                    )
                    .clicked()
                {
                    ui.close();
                    self.close_view_tab(self.tabs.current);
                }
                ui.separator();
                for (label, redo) in [
                    (tr!("元に戻す (Ctrl+Z)", "Undo (Ctrl+Z)"), false),
                    (tr!("やり直す (Ctrl+Y)", "Redo (Ctrl+Y)"), true),
                ] {
                    if ui.button(label).clicked() {
                        ui.close();
                        self.step_undo(redo);
                    }
                }
                for (label, forward) in [
                    (
                        tr!("表示範囲を戻る (Alt+←)", "Previous view (Alt+Left)"),
                        false,
                    ),
                    (tr!("表示範囲を進む (Alt+→)", "Next view (Alt+Right)"), true),
                ] {
                    if ui.button(label).clicked() {
                        ui.close();
                        self.step_view_history(forward);
                    }
                }
                if ui
                    .button(tr!("グラフ高さリセット", "Reset Heights"))
                    .clicked()
                {
                    ui.close();
                    self.reset_heights();
                }
                let many = column_count(&self.graphs, self.graph_count) > 1;
                if ui
                    .add_enabled(many, Button::new(tr!("1列に戻す", "Back to 1 column")))
                    .clicked()
                {
                    ui.close();
                    for g in &mut self.graphs {
                        g.column = 0;
                    }
                }
                ui.separator();
                for (label, kind) in [
                    (tr!("散布図", "Scatter Plot"), SubKind::Scatter),
                    (tr!("ヒストグラム", "Histogram"), SubKind::Histogram),
                    ("FFT", SubKind::Fft),
                ] {
                    if ui.button(label).clicked() {
                        ui.close();
                        self.open_sub(kind);
                    }
                }
            });
            if ui.button(tr!("ヘルプ(H)", "Help (H)")).clicked() {
                // 開いていれば前面へ出す（メイン画面を触ると裏に回り、押しても出てこなかった）
                if self.help_open.is_some() {
                    ui.ctx().send_viewport_cmd_to(
                        egui::ViewportId::from_hash_of("help"),
                        egui::ViewportCommand::Focus,
                    );
                }
                self.help_open = Some(0);
            }
        });
    }

    /// 「ファイル → 最近使ったファイル」（新しい順。名前にマウスを乗せると場所が出る）
    fn recent_menu(&mut self, ui: &mut egui::Ui) {
        let recent = self.recent.clone();
        ui.add_enabled_ui(!recent.is_empty(), |ui| {
            ui.menu_button(tr!("最近使ったファイル", "Recent files"), |ui| {
                for (i, path) in recent.iter().enumerate() {
                    let name = path.file_name().map_or_else(
                        || path.display().to_string(),
                        |n| n.to_string_lossy().into_owned(),
                    );
                    if ui
                        .button(format!("{} {name}", i + 1))
                        .on_hover_text(path.display().to_string())
                        .clicked()
                    {
                        ui.close();
                        self.open_recent(path);
                    }
                }
                ui.separator();
                if ui.button(tr!("一覧を消す", "Clear list")).clicked() {
                    ui.close();
                    self.recent.clear();
                }
            });
        });
    }

    /// 履歴から開く。もう無いものは知らせて一覧から外す
    fn open_recent(&mut self, path: &std::path::Path) {
        if !path.exists() {
            self.recent.retain(|p| p != path);
            platform::warn(&tr!(
                format!("見つかりません（一覧から外しました）。\n{}", path.display()),
                format!("Not found (removed from the list).\n{}", path.display())
            ));
            return;
        }
        self.open_paths(vec![path.to_path_buf()]);
    }

    fn status_bar(&self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label(self.status_text());
        });
        size_grip(ui);
    }
}

/// ステータスバーの無い窓に、つまみ用の細い帯を下端に足す（ボタンやスクロールバーと重ねないため）。
/// 中身の `CentralPanel` より先に呼ぶ
pub(super) fn size_grip_strip(ui: &mut egui::Ui, fill: egui::Color32) {
    egui::Panel::bottom("size_grip_strip")
        .exact_size(14.0)
        .frame(egui::Frame::NONE.fill(fill))
        .show_separator_line(false)
        .show(ui, size_grip);
}

/// ステータスバー右下のサイズ変更つまみ。
/// 点を斜めに並べて描き、ドラッグで窓の右下からのサイズ変更を始める。最大化中は出さない
pub(super) fn size_grip(ui: &mut egui::Ui) {
    if ui.input(|i| i.viewport().maximized.unwrap_or(false)) {
        return;
    }
    // 基準は窓の右下の角（ステータスバーの内側余白の内側ではない）。
    // 余白部分にも描けるよう、切り抜き範囲を窓全体に広げる
    let full = ui.ctx().content_rect();
    ui.set_clip_rect(full);
    let br = full.max;
    let rect = egui::Rect::from_min_max(br - egui::vec2(14.0, 14.0), br);
    let resp = ui
        .interact(
            rect,
            ui.make_persistent_id("size_grip"),
            egui::Sense::drag(),
        )
        .on_hover_cursor(egui::CursorIcon::ResizeNwSe);
    if resp.drag_started() {
        ui.ctx()
            .send_viewport_cmd(egui::ViewportCommand::BeginResize(
                egui::viewport::ResizeDirection::SouthEast,
            ));
    }
    // 右下の三角形に 2px の点を 6 個（Windows 標準のつまみと同じ並び）
    let dot = egui::Color32::from_gray(0x80);
    for (cx, cy) in [(0, 0), (1, 0), (2, 0), (0, 1), (1, 1), (0, 2)] {
        let p = br - egui::vec2(3.0 + 4.0 * cx as f32, 3.0 + 4.0 * cy as f32);
        ui.painter().rect_filled(
            egui::Rect::from_center_size(p, egui::vec2(2.0, 2.0)),
            0.0,
            dot,
        );
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        // 読み込みは別スレッドなので、次に読むファイルのために設定を渡しておく
        hayanami::core::time::set_day_first_by_default(self.settings.day_first);
        self.poll_events(super::win32::main_hwnd(frame));
        self.poll_confirm();
        let ctx = ui.ctx().clone();
        self.apply_theme(&ctx);
        // メッセージ表示中もメイン画面を操作できなくする（MessageBox の間と同じ）。
        // メイン画面を押したら、メッセージを前面へ戻す（MessageBox の持ち主と同じ動き）
        let msg_open = msgbox::is_open();
        if msg_open && ctx.input(|i| i.pointer.any_pressed()) {
            msgbox::refocus();
        }
        // メッセージ表示中は操作できなくするだけで、MessageBox のときと同じく見た目は薄くしない
        if msg_open {
            ui.visuals_mut().disabled_alpha = 1.0;
        }
        let modal_open = self.modal.is_some() || msg_open;

        // ドロップされたファイル（モーダル表示中は受け付けない）
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .filter(|p| !p.as_os_str().is_empty())
                .collect()
        });
        if !dropped.is_empty() && !modal_open {
            self.open_paths(dropped);
        }

        // F5：読み込み直し
        if !modal_open && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::F5)) {
            self.reload_all();
        }
        self.poll_follow(&ctx);
        // 表示範囲の履歴：Alt+← / Alt+→ とマウスの戻る・進むボタン
        if !modal_open && !ctx.text_edit_focused() {
            let (back, forward) = ctx.input_mut(|i| {
                (
                    i.consume_key(egui::Modifiers::ALT, egui::Key::ArrowLeft)
                        || i.pointer.button_pressed(egui::PointerButton::Extra1),
                    i.consume_key(egui::Modifiers::ALT, egui::Key::ArrowRight)
                        || i.pointer.button_pressed(egui::PointerButton::Extra2),
                )
            });
            if back || forward {
                self.step_view_history(forward);
            }
            // 取り消し：Ctrl+Z、やり直し：Ctrl+Y か Ctrl+Shift+Z（入力欄の中では、その欄の取り消し）
            let (undo, redo) = ctx.input_mut(|i| {
                let redo = i.consume_key(egui::Modifiers::COMMAND, egui::Key::Y)
                    || i.consume_key(
                        egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
                        egui::Key::Z,
                    );
                (i.consume_key(egui::Modifiers::COMMAND, egui::Key::Z), redo)
            });
            if undo || redo {
                self.step_undo(redo);
            }
        }
        if !modal_open && ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::G)) {
            self.open_range_dialog();
        }

        // Ctrl+V：入力欄に文字を入れているとき以外は、表として読み込む
        if !modal_open && !ctx.text_edit_focused() {
            let pasted = ctx.input(|i| {
                i.events.iter().find_map(|e| match e {
                    egui::Event::Paste(text) => Some(text.clone()),
                    _ => None,
                })
            });
            if let Some(text) = pasted {
                self.load_clipboard_text(&text);
            }
        }

        egui::Panel::top("menu").show(ui, |ui| {
            ui.add_enabled_ui(!modal_open, |ui| self.menu_bar(ui));
        });
        egui::Panel::bottom("status")
            .exact_size(22.0)
            .show(ui, |ui| self.status_bar(ui));
        self.group_overlay_numbers();
        self.refresh_thinned();
        // Esc：グラフの選択を外す（どの状態でも。並べ替え・一覧からのドラッグ中は取りやめのほうに使う）
        if !modal_open
            && self.reorder.is_none()
            && self.list_drag.is_none()
            && ctx.input(|i| i.key_pressed(egui::Key::Escape))
        {
            self.selected.clear();
        }
        // Ctrl+B：操作パネルの開閉
        if !modal_open && ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::B)) {
            self.panel_open = !self.panel_open;
        }
        // 列一覧（一番左）。畳むと [>] と縦書きの「列一覧」だけの細い帯になる
        if self.list_open {
            egui::Panel::left("column_list")
                .exact_size(super::column_list::LIST_PANEL_W)
                .resizable(false)
                .frame(egui::Frame::NONE.fill(super::theme::btnface()))
                .show(ui, |ui| {
                    ui.add_enabled_ui(!modal_open, |ui| self.column_list_panel(ui));
                });
        } else {
            egui::Panel::left("column_list_strip")
                .exact_size(super::column_list::LIST_STRIP_W)
                .resizable(false)
                .frame(egui::Frame::NONE.fill(super::theme::btnface()))
                .show(ui, |ui| {
                    ui.add_enabled_ui(!modal_open, |ui| self.column_list_strip(ui));
                });
        }
        if self.panel_open {
            egui::Panel::left("left")
                .exact_size(super::panel::LEFT_PANEL_W)
                .resizable(false)
                // 内側の余白なし：left_panel はパネル左上を原点とする座標で並べるため。
                // 既定の余白 8px があると全体が右下へずれ、右端のボタンが境界線に接していた
                .frame(egui::Frame::NONE.fill(super::theme::btnface()))
                .show(ui, |ui| {
                    ui.add_enabled_ui(!modal_open, |ui| self.left_panel(ui));
                });
        } else {
            egui::Panel::left("left_compact")
                .exact_size(super::panel::COMPACT_PANEL_W)
                .resizable(false)
                .frame(egui::Frame::NONE.fill(super::theme::btnface()))
                .show(ui, |ui| {
                    ui.add_enabled_ui(!modal_open, |ui| self.compact_panel(ui));
                });
        }
        // 操作パネルで間引きを変えた直後のフレームでも、新しい指定で描く
        // （描画の保存分は欄の値で作り直すので、古い写しで描くとそのまま残ってしまう）
        self.view_tabs_bar(ui, modal_open);
        self.refresh_thinned();
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(super::theme::btnface()))
            .show(ui, |ui| self.graph_area_ui(ui, modal_open));

        self.show_dialogs(&ctx);
        self.show_sub_windows(&ctx);

        // 表示範囲が動いて止まったら、履歴に 1 手として残す（ドラッグ中は待つ）
        let busy =
            self.drag.is_some() || self.right_drag.is_some() || ctx.input(|i| i.pointer.any_down());
        let views = self.views();
        if let Some(wait) = self
            .view_history
            .observe(&views, busy, std::time::Instant::now())
        {
            ctx.request_repaint_after(wait);
        }
        // グラフの並び・列・入力欄・目印の変化も、止まったら取り消しの 1 手として残す。
        // データを読み込んだり消したりしたら、前の手は列の番号が合わなくなるので消す
        let ids: Vec<u64> = self
            .sources
            .iter()
            .map(|s| if s.data.is_some() { s.id } else { 0 })
            .collect();
        if ids != self.undo_sources {
            self.undo.reset();
            self.undo_sources = ids;
        }
        let state = self.undo_state();
        if let Some(wait) = self.undo.observe(&state, busy, std::time::Instant::now()) {
            ctx.request_repaint_after(wait);
        }

        // 読込中・出力中はステータスの経過時間を更新し続ける
        if self.import.is_busy() || self.export.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(300));
        }

        // ファイル選択はメイン画面を持ち主にするため、frame を受け取れるここで開く
        if std::mem::take(&mut self.open_requested) {
            let files = platform::open_file_dialog(frame);
            self.open_paths(files);
        }
        if let Some(save) = self.layout_request.take() {
            if save {
                if let Some(path) = platform::save_layout_dialog(frame) {
                    self.save_layout(&path);
                }
            } else if let Some(path) = platform::open_layout_dialog(frame) {
                self.load_layout(&path);
            }
        }
        // メッセージは最後に描く（このフレームで積まれたものもすぐ出す）
        msgbox::show(&ctx);

        // 別窓をメイン画面の持ち主付きにし、モーダルの間は下の窓を無効にする
        if let Some(main) = super::win32::main_hwnd(frame) {
            let dark = super::theme::is_dark();
            if self.window_bg_dark != Some(dark) {
                self.window_bg_dark = Some(dark);
                let c = super::theme::btnface();
                super::win32::set_window_background(main, [c.r(), c.g(), c.b()]);
            }
            // 起動時は前回の位置へ。初回は画面の中央に出す（最初の 1 回だけ）
            if !self.placed {
                self.placed = true;
                match self.window {
                    Some(place) => super::win32::restore_window_place(main, place),
                    None => super::win32::center_in_work_area(main),
                }
            }
            self.window = super::win32::window_place(main);
            let msg = msgbox::current_title();
            let mut chain = self.modal.as_ref().map_or_else(Vec::new, Modal::titles);
            chain.extend(msg.as_deref());
            super::win32::sync_owned_windows(main, &chain);
        }
    }

    fn on_exit(&mut self) {
        config::save(&self.config());
        self.import.shutdown();
    }
}

/// 順番を保って重複を除く（選択の並び。数個なので線形探索でよい）
fn unique(it: impl Iterator<Item = usize>) -> Vec<usize> {
    let mut v = Vec::new();
    for x in it {
        if !v.contains(&x) {
            v.push(x);
        }
    }
    v
}
