//! モーダルダイアログ（データ整理・結合順・表示設定・統計・区間比較）とヘルプ
//!
//!
//! それぞれ別の OS ウィンドウ（egui のビューポート）として開き、モーダルの間は
//! メイン画面の操作を受け付けない。

use super::app::{App, CaptureAction, Confirm, size_grip_strip};
use super::state::{
    ColorPreset, DisplaySettings, FRAMES_CAP, LINES_CAP, MAX_SOURCES, PALETTE, XAXIS_AUTO,
    XAXIS_FORMAT_DEFAULT, source_label, xaxis_presets,
};
use super::subwin::CaptureTarget;
use super::theme::{self, ThemeMode};
use super::{msgbox, platform};
use egui::{Color32, ScrollArea, TextEdit, Ui, ViewportBuilder, ViewportId, vec2};
use hayanami::core::data::{columns_match, merge_sources};
use hayanami::core::stats::{
    RegionSnapshot, SelectionStats, build_comparison_text, build_raw_data_text,
    build_region_column_text,
};
use hayanami::core::text::{atoi, base_name, encode_cp932};
use hayanami::core::time::{Tm, days_from_civil, secs_to_tm, strftime};
use hayanami::tr;
use std::collections::BTreeSet;
use std::ops::RangeInclusive;

/// データ整理ダイアログの状態
pub struct DataManage {
    selected: BTreeSet<usize>,
    anchor: Option<usize>,
    /// 結合順の確認（開いている間は Some。中身はソース番号の並び）
    reorder: Option<(Vec<usize>, Option<usize>)>,
    /// 読み込み設定（開いている間は Some）
    read: Option<super::read_dlg::ReadDlg>,
}

/// n 個の並びで、選んだ番号を 1 つ上（または下）へ動かした並び（order[新しい位置] = 今の番号）。
/// 端にいるものは動かさず、連続して選んだものはひとかたまりで動く
fn move_order(n: usize, selected: &BTreeSet<usize>, up: bool) -> Vec<usize> {
    let mut order: Vec<usize> = (0..n).collect();
    let sel = |i: usize| selected.contains(&i);
    if up {
        for pos in 1..n {
            if sel(order[pos]) && !sel(order[pos - 1]) {
                order.swap(pos - 1, pos);
            }
        }
    } else {
        for pos in (0..n.saturating_sub(1)).rev() {
            if sel(order[pos]) && !sel(order[pos + 1]) {
                order.swap(pos, pos + 1);
            }
        }
    }
    order
}

/// 表示設定ダイアログの状態（開いた時点の設定。キャンセルで戻す）
pub struct DisplaySettingsDlg {
    initial: DisplaySettings,
    format_text: String,
    wheel_normal_text: String,
    wheel_fine_text: String,
    max_frames_text: String,
    max_lines_text: String,
}

/// 統計ダイアログの状態
pub struct StatsDlg {
    pub graph_idx: usize,
    pub column: String,
    pub text: String,
    pub stats: SelectionStats,
}

/// 区間比較ダイアログの状態
pub struct CompareDlg {
    text_a: String,
    text_b: String,
    text_cmp: String,
}

impl CompareDlg {
    /// 「統計をコピー」の本文（3 列を区切り線でつなぐ）
    fn summary(&self) -> String {
        let sep = "----------------------------------------\r\n";
        format!("{}{sep}{}{sep}{}", self.text_a, self.text_b, self.text_cmp)
    }
}

pub enum Modal {
    DataManage(DataManage),
    DisplaySettings(DisplaySettingsDlg),
    Stats(StatsDlg),
    Compare(CompareDlg),
    Shift(super::tools::ShiftDlg),
    Range(super::tools::RangeDlg),
    Derived(super::tools::DerivedDlg),
    Marks,
    Rename(super::tools::RenameDlg),
}

// 窓の題名（Win32 の持ち主・無効化の設定で、窓を題名で見分けるのにも使う）。
// モーダルを足すときは、題名をここへ定数で足し、dialog_builder と Modal::titles の両方でこの定数を使う。
// 題名を直に書いたり Modal を通さずに出したりすると、win32::sync_owned_windows が見分けられず、
// 窓はメイン画面より手前には出るが、開いている間もメイン画面を操作できてしまう
// （Modal に種類を足して titles を書き忘れた場合は、match が網羅されずビルドが止まる）
fn t_data_manage() -> &'static str {
    tr!("データ整理", "Data Management")
}
fn t_reorder() -> &'static str {
    tr!("結合順の確認", "Merge Order")
}
fn t_display() -> &'static str {
    tr!("表示設定", "Display Settings")
}
pub(super) fn t_stats() -> &'static str {
    tr!("統計情報", "Statistics")
}
fn t_compare() -> &'static str {
    tr!("区間A/B比較統計", "A/B Range Comparison")
}

impl DataManage {
    /// 選択を外す（ソースを消して番号がずれたとき）
    pub fn clear_selection(&mut self) {
        self.selected.clear();
        self.anchor = None;
    }
}

impl Modal {
    pub fn data_manage() -> Self {
        Modal::DataManage(DataManage {
            selected: BTreeSet::new(),
            anchor: None,
            reorder: None,
            read: None,
        })
    }
    pub fn display_settings(s: &DisplaySettings) -> Self {
        Modal::DisplaySettings(DisplaySettingsDlg {
            initial: s.clone(),
            format_text: s.xaxis_format.clone(),
            wheel_normal_text: s.wheel_normal.to_string(),
            wheel_fine_text: s.wheel_fine.to_string(),
            max_frames_text: s.max_frames.to_string(),
            max_lines_text: s.max_lines.to_string(),
        })
    }
    /// 開いているモーダルの題名（下から順。データ整理で結合順の確認を出していればその 2 つ）
    pub fn titles(&self) -> Vec<&'static str> {
        match self {
            Modal::DataManage(s) if s.reorder.is_some() => vec![t_data_manage(), t_reorder()],
            Modal::DataManage(s) if s.read.is_some() => {
                vec![t_data_manage(), super::read_dlg::t_read_opts()]
            }
            Modal::DataManage(_) => vec![t_data_manage()],
            Modal::DisplaySettings(_) => vec![t_display()],
            Modal::Stats(_) => vec![t_stats()],
            Modal::Compare(_) => vec![t_compare()],
            Modal::Shift(_) => vec![super::tools::t_shift()],
            Modal::Range(_) => vec![super::tools::t_range()],
            Modal::Derived(_) => vec![super::tools::t_derived()],
            Modal::Marks => vec![super::tools::t_marks()],
            Modal::Rename(s) if s.unit => vec![super::tools::t_unit()],
            Modal::Rename(_) => vec![super::tools::t_rename()],
        }
    }
    pub fn stats(graph_idx: usize, column: String, text: String, stats: SelectionStats) -> Self {
        Modal::Stats(StatsDlg {
            graph_idx,
            column,
            text,
            stats,
        })
    }
}

/// 別窓がもう作られているか。まだなら描き直しを頼む。
/// 開いた最初の 1 回は隠したまま描き、次の回で見せるため（eframe はメイン画面にだけこれをしていて、
/// 別窓は中身を描く前の白い窓が一瞬出てちらついていた）
pub(super) fn viewport_exists(ctx: &egui::Context, id: ViewportId) -> bool {
    let exists = ctx.input(|i| i.raw.viewports.contains_key(&id));
    if !exists {
        ctx.request_repaint();
    }
    exists
}

/// ダイアログ用のビューポート（画面に収まる大きさで、開くときメイン画面の中央に置く）
pub(super) fn dialog_builder(
    ctx: &egui::Context,
    id: ViewportId,
    title: &str,
    w: f32,
    h: f32,
    resizable: bool,
) -> ViewportBuilder {
    let (w, h) = clamp_to_monitor(ctx, w, h);
    centered_builder(ctx, id, title, w, h, resizable)
}

/// 開くときメイン画面の中央に置く別窓の設定（メッセージの窓と共用）
pub(super) fn centered_builder(
    ctx: &egui::Context,
    id: ViewportId,
    title: &str,
    w: f32,
    h: f32,
    resizable: bool,
) -> ViewportBuilder {
    let exists = viewport_exists(ctx, id);
    let mut b = super::icon::with_app_icon(
        ViewportBuilder::default()
            .with_title(title)
            .with_inner_size([w, h])
            .with_visible(exists)
            .with_resizable(resizable)
            .with_minimize_button(false)
            .with_maximize_button(resizable),
    );
    // 位置は作るときだけ決める。毎回渡すと egui が差分を移動命令として送り、
    // メイン画面を動かすと別窓までついてきてしまう
    if !exists && let Some(outer) = ctx.input(|i| i.viewport().outer_rect) {
        let c = outer.center();
        b = b.with_position([(c.x - w / 2.0).max(0.0), (c.y - h / 2.0).max(0.0)]);
    }
    b
}

/// 表示設定の窓の幅
const DISPLAY_W: f32 = 360.0;

/// 大きさを変えられない窓を、幅は width、高さは中身に合わせる。中身を描いたあとに呼ぶ。
/// 決め打ちの高さだと、中身が増えるとボタンがはみ出し、減ると下が空くため。
/// 幅も決めた値で送る（今の幅を送り返すと、環境によっては窓だけ横に広がり右が空くため）。
/// margin は窓の内側の余白（下にも同じだけ空ける）
pub(super) fn fit_height(ui: &Ui, width: f32, margin: f32) {
    let ctx = ui.ctx();
    let Some(inner) = ctx.input(|i| i.viewport().inner_rect) else {
        return;
    };
    // 中身の下端＝次に置く位置の上端から行の間隔を引いたところ
    // （パネルの min_rect はパネル全体に広がっているので使えない）
    let bottom = ui.cursor().top() - ui.spacing().item_spacing.y;
    let (w, h) = clamp_to_monitor(ctx, width, (bottom + margin).ceil());
    if (inner.height() - h).abs() > 1.0 || (inner.width() - w).abs() > 1.0 {
        ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(vec2(w, h)));
    }
}

/// 画面に収まる大きさにする
fn clamp_to_monitor(ctx: &egui::Context, w: f32, h: f32) -> (f32, f32) {
    match ctx.input(|i| i.viewport().monitor_size) {
        Some(m) => (w.min(m.x - 20.0), h.min(m.y - 60.0)),
        None => (w, h),
    }
}

/// 読み取り専用の複数行テキスト（選択・コピーはできる）
/// リストボックス風の一覧の並び（1 行 1 項目・行の幅いっぱいを選択範囲にする）。
/// 一覧は横並びの枠の中にあり、そのままだと項目まで横に並ぶため明示する
fn list_layout() -> egui::Layout {
    egui::Layout::top_down_justified(egui::Align::Min)
}

fn readonly_text(ui: &mut Ui, text: &str, size: egui::Vec2) {
    let mut s = text.replace("\r\n", "\n");
    ScrollArea::vertical()
        .id_salt(ui.next_auto_id())
        .max_height(size.y)
        .show(ui, |ui| {
            ui.add_sized(
                [size.x, size.y.max(10.0)],
                TextEdit::multiline(&mut s)
                    .interactive(true)
                    .frame(egui::Frame::NONE)
                    .desired_width(size.x),
            );
        });
}

impl App {
    /// モーダル・ヘルプの表示（毎フレーム）
    pub fn show_dialogs(&mut self, ctx: &egui::Context) {
        if let Some(modal) = self.modal.take() {
            let keep = match modal {
                Modal::DataManage(mut s) => self
                    .data_manage_ui(ctx, &mut s)
                    .then_some(Modal::DataManage(s)),
                Modal::DisplaySettings(mut s) => self
                    .display_settings_ui(ctx, &mut s)
                    .then_some(Modal::DisplaySettings(s)),
                Modal::Stats(s) => self.stats_ui(ctx, s),
                Modal::Compare(s) => self.compare_ui(ctx, &s).then_some(Modal::Compare(s)),
                Modal::Shift(mut s) => self.shift_ui(ctx, &mut s).then_some(Modal::Shift(s)),
                Modal::Marks => self.marks_ui(ctx).then_some(Modal::Marks),
                Modal::Rename(mut s) => self.rename_ui(ctx, &mut s).then_some(Modal::Rename(s)),
                Modal::Range(mut s) => self.range_ui(ctx, &mut s).then_some(Modal::Range(s)),
                Modal::Derived(mut s) => self.derived_ui(ctx, &mut s).then_some(Modal::Derived(s)),
            };
            // 統計・比較の後続処理で別のモーダルが設定されていれば、そちらを優先する
            if self.modal.is_none() {
                self.modal = keep;
            }
            if self.modal.is_none() {
                self.right_drag = None;
            }
        }
        // 条件で探す窓はモーダルにしない（開いたままグラフを動かして見比べられるように）
        if let Some(mut s) = self.events.take()
            && self.events_ui(ctx, &mut s)
        {
            self.events = Some(s);
        }
        // 近似線の窓もモーダルにしない（開いたまま拡大・移動すると、表示中の範囲で引き直す）
        if let Some(mut s) = self.trend.take()
            && self.trend_ui(ctx, &mut s)
        {
            self.trend = Some(s);
        }
        self.help_ui(ctx);
    }

    // ------------------------------------------------------------
    // データ整理
    // ------------------------------------------------------------

    fn data_manage_ui(&mut self, ctx: &egui::Context, s: &mut DataManage) -> bool {
        let mut open = true;
        let builder = dialog_builder(
            ctx,
            ViewportId::from_hash_of("data_manage"),
            t_data_manage(),
            480.0,
            360.0,
            false,
        );
        ctx.show_viewport_immediate(ViewportId::from_hash_of("data_manage"), builder, |ui, _| {
            if ui.input(|i| i.viewport().close_requested()) {
                open = false;
            }
            // 結合順の確認・メッセージを出している間は操作できない
            let in_reorder = s.reorder.is_some() || s.read.is_some() || msgbox::is_open();
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE.fill(theme::btnface()).inner_margin(8.0))
                .show(ui, |ui| {
                    ui.add_enabled_ui(!in_reorder, |ui| {
                        ui.label(tr!(
                            "読み込み済みデータ（複数選択可）",
                            "Loaded data (multiple selection)"
                        ));
                        let avail = ui.available_size();
                        let list_w = avail.x - 8.0 - 90.0;
                        let list_h = avail.y - 8.0 - 30.0;
                        ui.horizontal_top(|ui| {
                            egui::Frame::NONE
                                .fill(theme::plot_bg())
                                .stroke(egui::Stroke::new(1.0, Color32::GRAY))
                                .show(ui, |ui| {
                                    ui.set_min_size(vec2(list_w, list_h));
                                    ui.set_max_size(vec2(list_w, list_h));
                                    ScrollArea::vertical().show(ui, |ui| {
                                        ui.set_min_width(list_w);
                                        ui.with_layout(list_layout(), |ui| {
                                            let mods = ui.input(|i| i.modifiers);
                                            for i in 0..self.sources.len() {
                                                let sel = s.selected.contains(&i);
                                                let name = source_label(&self.sources, i);
                                                if ui.selectable_label(sel, name).clicked() {
                                                    if mods.shift {
                                                        let a = s.anchor.unwrap_or(i);
                                                        if !mods.ctrl {
                                                            s.selected.clear();
                                                        }
                                                        for k in a.min(i)..=a.max(i) {
                                                            s.selected.insert(k);
                                                        }
                                                    } else if mods.ctrl {
                                                        if !s.selected.remove(&i) {
                                                            s.selected.insert(i);
                                                        }
                                                        s.anchor = Some(i);
                                                    } else {
                                                        s.selected.clear();
                                                        s.selected.insert(i);
                                                        s.anchor = Some(i);
                                                    }
                                                }
                                            }
                                        });
                                    });
                                });
                            ui.vertical(|ui| {
                                if ui
                                    .add_sized(
                                        [90.0, 28.0],
                                        egui::Button::new(tr!("結合", "Merge")),
                                    )
                                    .clicked()
                                {
                                    self.dm_merge(s);
                                }
                                ui.add_space(8.0);
                                if ui
                                    .add_sized(
                                        [90.0, 28.0],
                                        egui::Button::new(tr!("削除", "Delete")),
                                    )
                                    .clicked()
                                {
                                    self.dm_delete(s);
                                }
                                ui.add_space(8.0);
                                let up = ui.add_sized(
                                    [90.0, 28.0],
                                    egui::Button::new(tr!("↑ 上へ", "↑ Up")),
                                );
                                if up
                                    .on_hover_text(tr!(
                                        "選択したデータを 1 つ上へ。並びはソース欄の選択肢の順になる",
                                        "Moves the selected data up by one (sets the order of the source lists)"
                                    ))
                                    .clicked()
                                {
                                    self.dm_move(s, true);
                                }
                                let down = ui.add_sized(
                                    [90.0, 28.0],
                                    egui::Button::new(tr!("↓ 下へ", "↓ Down")),
                                );
                                if down
                                    .on_hover_text(tr!(
                                        "選択したデータを 1 つ下へ",
                                        "Moves the selected data down by one"
                                    ))
                                    .clicked()
                                {
                                    self.dm_move(s, false);
                                }
                                ui.add_space(8.0);
                                let read = ui.add_sized(
                                    [90.0, 28.0],
                                    egui::Button::new(tr!("読み込み設定", "Read...")),
                                );
                                if read
                                    .on_hover_text(tr!(
                                        "見出し行・何行目まで・何列目まで読むかを決めて読み込み直す",
                                        "Choose the header row and how many rows and columns to read, then reload"
                                    ))
                                    .clicked()
                                {
                                    self.dm_read_opts(s);
                                }
                            });
                        });
                        ui.add_space(8.0);
                        if ui
                            .add_sized(
                                [ui.available_width(), 30.0],
                                egui::Button::new(tr!("閉じる", "Close")),
                            )
                            .clicked()
                        {
                            open = false;
                        }
                    });
                });
        });
        if s.reorder.is_some() && !self.reorder_ui(ctx, s) {
            s.reorder = None;
        }
        if let Some(mut d) = s.read.take()
            && self.read_opts_ui(ctx, &mut d)
        {
            s.read = Some(d);
        }
        open
    }

    /// 選んだ 1 件の読み込み設定を開く
    fn dm_read_opts(&mut self, s: &mut DataManage) {
        let one = (s.selected.len() == 1)
            .then(|| s.selected.first().and_then(|&i| self.sources.get(i)))
            .flatten();
        let Some(src) = one else {
            platform::warn(tr!(
                "読み込み設定を変えるデータを1つ選択してください。",
                "Select one data item to change its read settings."
            ));
            return;
        };
        if src.data.is_none() {
            platform::warn(tr!(
                "読込中のデータは読み込み設定を変えられません。\n読込完了後に再度お試しください。",
                "Read settings cannot be changed while the data is loading.\nTry again after loading finishes."
            ));
            return;
        }
        if src.files.is_empty() {
            platform::warn(tr!(
                "結合で作ったデータは読み込み設定を変えられません。\n元のデータで設定してから結合してください。",
                "Read settings cannot be changed for merged data.\nChange them on the original data, then merge."
            ));
            return;
        }
        s.read = Some(super::read_dlg::ReadDlg::new(src));
    }

    /// 選択したデータを 1 つ上（または下）へ動かす。連続して選んだものはひとかたまりで動く
    fn dm_move(&mut self, s: &mut DataManage, up: bool) {
        let order = move_order(self.sources.len(), &s.selected, up);
        if order.iter().enumerate().all(|(new, &old)| new == old) {
            return;
        }
        let moved: BTreeSet<usize> = order
            .iter()
            .enumerate()
            .filter(|&(_, &old)| s.selected.contains(&old))
            .map(|(new, _)| new)
            .collect();
        self.reorder_sources(&order);
        s.selected = moved;
        s.anchor = None;
    }

    fn dm_delete(&mut self, s: &mut DataManage) {
        if s.selected.is_empty() {
            platform::warn(tr!(
                "削除するデータを1つ以上選択してください。",
                "Select at least one data item to delete."
            ));
            return;
        }
        let msg = tr!(
            format!(
                "選択した{}件のデータを一覧から削除します。よろしいですか？",
                s.selected.len()
            ),
            format!(
                "Remove the {} selected item(s) from the list?",
                s.selected.len()
            )
        );
        // 答えは確認を閉じたフレームで App::poll_confirm が受け取り、「はい」なら消して選択を外す
        let idx: Vec<usize> = s.selected.iter().copied().collect();
        self.pending_confirm = Some(Confirm::Delete(idx));
        platform::confirm(&msg);
    }

    fn dm_merge(&mut self, s: &mut DataManage) {
        if s.selected.len() < 2 {
            platform::warn(tr!(
                "結合するデータを2つ以上選択してください。",
                "Select at least two data items to merge."
            ));
            return;
        }
        let idx: Vec<usize> = s.selected.iter().copied().collect();
        let datas: Vec<_> = idx
            .iter()
            .map(|&i| self.sources.get(i).and_then(|x| x.data.clone()))
            .collect();
        if datas.iter().any(Option::is_none) {
            platform::warn(tr!(
                "読込中のデータが含まれているため結合できません。\n読込完了後に再度お試しください。",
                "Cannot merge because some data is still loading.\nTry again after loading finishes."
            ));
            return;
        }
        let datas: Vec<_> = datas.into_iter().flatten().collect();
        if datas[1..].iter().any(|d| !columns_match(&datas[0], d)) {
            platform::warn(tr!(
                "選択したデータの列構成が一致しないため結合できません。\n列構成が同じデータ同士のみ結合できます。",
                "Cannot merge because the column layouts differ.\nOnly data with the same columns can be merged."
            ));
            return;
        }
        // ファイル名順に並べてから結合順の確認へ
        let mut order = idx;
        order.sort_by_cached_key(|&i| {
            self.sources[i]
                .data
                .as_ref()
                .map(|d| encode_cp932(base_name(&d.filepath)).into_owned())
                .unwrap_or_default()
        });
        s.reorder = Some((order, None));
    }

    /// 結合順の確認（データ整理の上に重ねるモーダル）。閉じたら false
    fn reorder_ui(&mut self, ctx: &egui::Context, s: &mut DataManage) -> bool {
        let Some((order, sel)) = s.reorder.as_mut() else {
            return false;
        };
        let mut open = true;
        let mut ok = false;
        let builder = dialog_builder(
            ctx,
            ViewportId::from_hash_of("reorder"),
            t_reorder(),
            380.0,
            320.0,
            false,
        );
        ctx.show_viewport_immediate(ViewportId::from_hash_of("reorder"), builder, |ui, _| {
            if ui.input(|i| i.viewport().close_requested()) {
                open = false;
            }
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE.fill(theme::btnface()).inner_margin(8.0))
                .show(ui, |ui| {
                    ui.label(tr!(
                        "この順番で結合します（並べ替え可）",
                        "Data will be merged in this order (reorderable)"
                    ));
                    let avail = ui.available_size();
                    ui.horizontal_top(|ui| {
                        let lw = avail.x - 8.0 - 70.0;
                        let lh = avail.y - 8.0 - 28.0;
                        egui::Frame::NONE
                            .fill(theme::plot_bg())
                            .stroke(egui::Stroke::new(1.0, Color32::GRAY))
                            .show(ui, |ui| {
                                ui.set_min_size(vec2(lw, lh));
                                ui.set_max_size(vec2(lw, lh));
                                ScrollArea::vertical().show(ui, |ui| {
                                    ui.set_min_width(lw);
                                    ui.with_layout(list_layout(), |ui| {
                                        for (pos, &si) in order.iter().enumerate() {
                                            let name = source_label(&self.sources, si);
                                            if ui
                                                .selectable_label(*sel == Some(pos), name)
                                                .clicked()
                                            {
                                                *sel = Some(pos);
                                            }
                                        }
                                    });
                                });
                            });
                        ui.vertical(|ui| {
                            if ui
                                .add_sized([70.0, 26.0], egui::Button::new(tr!("上へ", "Up")))
                                .clicked()
                                && let Some(p) = *sel
                                && p > 0
                            {
                                order.swap(p, p - 1);
                                *sel = Some(p - 1);
                            }
                            ui.add_space(8.0);
                            if ui
                                .add_sized([70.0, 26.0], egui::Button::new(tr!("下へ", "Down")))
                                .clicked()
                                && let Some(p) = *sel
                                && p + 1 < order.len()
                            {
                                order.swap(p, p + 1);
                                *sel = Some(p + 1);
                            }
                        });
                    });
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        let w = (ui.available_width() - 8.0) / 2.0;
                        if ui.add_sized([w, 28.0], egui::Button::new("OK")).clicked() {
                            ok = true;
                            open = false;
                        }
                        if ui
                            .add_sized([w, 28.0], egui::Button::new(tr!("キャンセル", "Cancel")))
                            .clicked()
                        {
                            open = false;
                        }
                    });
                });
        });
        if ok {
            let order = order.clone();
            self.dm_do_merge(&order, s);
        }
        open
    }

    fn dm_do_merge(&mut self, order: &[usize], s: &mut DataManage) {
        if self.sources.len() >= MAX_SOURCES {
            platform::warn(tr!(
                "ソースの最大数（32）に達しているため、結合データを追加できません。",
                "Cannot add the merged data: the maximum number of sources (32) has been reached."
            ));
            return;
        }
        let parts: Vec<_> = order
            .iter()
            .filter_map(|&i| self.sources[i].data.clone())
            .collect();
        let refs: Vec<&hayanami::core::data::LogData> = parts.iter().map(|a| a.as_ref()).collect();
        let Some(merged) = merge_sources(&refs) else {
            platform::error(tr!(
                "結合に失敗しました（メモリ不足の可能性があります）。",
                "Merge failed (possibly out of memory)."
            ));
            return;
        };
        self.add_source(merged);
        // 答えは確認を閉じたフレームで App::poll_confirm が受け取る
        self.pending_confirm = Some(Confirm::RemoveMerged(order.to_vec()));
        platform::confirm(tr!(
            "結合が完了しました。\n結合に使用した元データを一覧から削除しますか？",
            "Merge complete.\nRemove the original data used for the merge from the list?"
        ));
        s.clear_selection();
    }

    // ------------------------------------------------------------
    // 表示設定
    // ------------------------------------------------------------

    fn display_settings_ui(&mut self, ctx: &egui::Context, s: &mut DisplaySettingsDlg) -> bool {
        let mut open = true;
        let mut cancel = false;
        // 高さは開いたあと中身に合わせる（fit_height）。ここは開いた瞬間の目安
        let builder = dialog_builder(
            ctx,
            ViewportId::from_hash_of("display_settings"),
            t_display(),
            DISPLAY_W,
            520.0,
            false,
        );
        ctx.show_viewport_immediate(
            ViewportId::from_hash_of("display_settings"),
            builder,
            |ui, _| {
                if ui.input(|i| i.viewport().close_requested()) {
                    open = false;
                    cancel = true;
                }
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE.fill(theme::btnface()).inner_margin(10.0))
                    .show(ui, |ui| {
                        let w = ui.available_width();
                        ui.label(tr!("テーマ", "Theme"));
                        ui.horizontal(|ui| {
                            for (mode, text) in ThemeMode::choices() {
                                if ui.radio(self.settings.theme == mode, text).clicked() {
                                    self.settings.theme = mode;
                                }
                            }
                        });
                        ui.add_space(14.0);
                        ui.label(tr!("グラフの色", "Graph colors"));
                        let varied = self.settings.color == ColorPreset::Varied;
                        if ui
                            .radio(varied, tr!("グラフ別配色", "Color per graph"))
                            .clicked()
                        {
                            self.settings.color = ColorPreset::Varied;
                        }
                        // 色 1〜10（5 列 × 2 行）
                        let sw_gap = 3.0;
                        let sw_w = ((w - sw_gap * 4.0) / 5.0).trunc();
                        for row in 0..2 {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = sw_gap;
                                for col in 0..5 {
                                    let i = row * 5 + col;
                                    let (r, g, b) = PALETTE[i];
                                    // 端数は右端の見本で受け、下の欄と右端をそろえる
                                    let this_w = if col == 4 {
                                        w - (sw_w + sw_gap) * 4.0
                                    } else {
                                        sw_w
                                    };
                                    let (rect, resp) = ui.allocate_exact_size(
                                        vec2(this_w, 26.0),
                                        egui::Sense::click(),
                                    );
                                    let p = ui.painter();
                                    p.rect_filled(rect, 0.0, Color32::from_rgb(r, g, b));
                                    if self.settings.color == ColorPreset::Single(i) {
                                        p.rect_stroke(
                                            rect.shrink(1.0),
                                            0.0,
                                            egui::Stroke::new(2.0, Color32::BLACK),
                                            egui::StrokeKind::Inside,
                                        );
                                    }
                                    p.text(
                                        rect.center(),
                                        egui::Align2::CENTER_CENTER,
                                        format!("{:02}", i + 1),
                                        super::graph::ui_font(),
                                        Color32::WHITE,
                                    );
                                    if resp.clicked() {
                                        self.settings.color = ColorPreset::Single(i);
                                    }
                                }
                            });
                        }
                        ui.add_space(14.0);
                        ui.label(tr!("X軸の時刻表示形式", "X axis time format"));
                        let preset_idx = xaxis_presets()
                            .iter()
                            .position(|(_, f)| *f == s.format_text);
                        let mut sel = preset_idx.unwrap_or(xaxis_presets().len());
                        let before = sel;
                        egui::ComboBox::from_id_salt("xfmt_preset")
                            .width(w)
                            .selected_text(
                                xaxis_presets()
                                    .get(sel)
                                    .map_or(tr!("(カスタム)", "(custom)"), |p| p.0),
                            )
                            .show_ui(ui, |ui| {
                                for (i, (label, _)) in xaxis_presets().iter().enumerate() {
                                    ui.selectable_value(&mut sel, i, *label);
                                }
                                ui.selectable_value(
                                    &mut sel,
                                    xaxis_presets().len(),
                                    tr!("(カスタム)", "(custom)"),
                                );
                            });
                        if sel != before {
                            // 「自動」から(カスタム)へ移る時は、編集の元になる書式を入れる
                            let f = match xaxis_presets().get(sel) {
                                Some((_, f)) => Some(*f),
                                None if s.format_text == XAXIS_AUTO => Some(XAXIS_FORMAT_DEFAULT),
                                None => None,
                            };
                            if let Some(f) = f {
                                s.format_text = f.to_string();
                                self.settings.xaxis_format = s.format_text.clone();
                            }
                        }
                        // 「自動」の間は書式の欄を使わない（高さは変えない）
                        let auto = s.format_text == XAXIS_AUTO;
                        let mut auto_text = String::from(tr!("（自動）", "(auto)"));
                        let edit = if auto {
                            &mut auto_text
                        } else {
                            &mut s.format_text
                        };
                        let resp =
                            ui.add_enabled(!auto, TextEdit::singleline(edit).desired_width(w));
                        if resp.changed() && !s.format_text.is_empty() {
                            // 編集中の空欄は反映しない
                            self.settings.xaxis_format = s.format_text.clone();
                        }
                        if auto {
                            ui.label(tr!(
                                "グラフの幅と表示期間に合わせて変える",
                                "Adapts to graph width and time span"
                            ));
                        } else {
                            ui.label(tr!(
                                format!("表示例: {}", strftime(&s.format_text, &now_tm())),
                                format!("Example: {}", strftime(&s.format_text, &now_tm()))
                            ));
                        }
                        ui.add_space(14.0);
                        ui.label(tr!(
                            "マウスホイールズームの刻み幅（1回転あたり）",
                            "Mouse wheel zoom step (per notch)"
                        ));
                        ui.horizontal(|ui| {
                            ui.label(tr!("通常：", "Normal:"));
                            if ui
                                .add(
                                    TextEdit::singleline(&mut s.wheel_normal_text)
                                        .desired_width(36.0),
                                )
                                .changed()
                            {
                                apply_wheel(&s.wheel_normal_text, &mut self.settings.wheel_normal);
                            }
                            ui.label("%");
                            ui.add_space(10.0);
                            ui.label(tr!("Shift併用：", "With Shift:"));
                            if ui
                                .add(
                                    TextEdit::singleline(&mut s.wheel_fine_text)
                                        .desired_width(36.0),
                                )
                                .changed()
                            {
                                apply_wheel(&s.wheel_fine_text, &mut self.settings.wheel_fine);
                            }
                            ui.label("%");
                        });
                        ui.add_space(14.0);
                        ui.checkbox(
                            &mut self.settings.break_gaps,
                            tr!(
                                "値がない所で線を切る",
                                "Break lines where values are missing"
                            ),
                        );
                        ui.add_space(14.0);
                        ui.label(tr!(
                            format!("グラフの数の上限（1〜{FRAMES_CAP}。メモリ不足を防ぐため）"),
                            format!(
                                "Graph limits (1-{FRAMES_CAP}, to avoid running out of memory)"
                            )
                        ));
                        ui.horizontal(|ui| {
                            ui.label(tr!("グラフの枠：", "Graphs:"));
                            if ui
                                .add(
                                    TextEdit::singleline(&mut s.max_frames_text)
                                        .desired_width(36.0),
                                )
                                .changed()
                            {
                                apply_limit(
                                    &s.max_frames_text,
                                    FRAMES_CAP,
                                    &mut self.settings.max_frames,
                                );
                            }
                            ui.add_space(10.0);
                            ui.label(tr!("1 つのグラフの列：", "Columns per graph:"));
                            if ui
                                .add(
                                    TextEdit::singleline(&mut s.max_lines_text).desired_width(36.0),
                                )
                                .changed()
                            {
                                apply_limit(
                                    &s.max_lines_text,
                                    LINES_CAP,
                                    &mut self.settings.max_lines,
                                );
                            }
                        });
                        ui.add_space(14.0);
                        ui.label(tr!(
                            "年が最後の日付（04/05/2026 など）の読み方",
                            "Dates with the year last (e.g. 04/05/2026)"
                        ));
                        let order = |day_first: bool| {
                            if day_first {
                                tr!("日/月/年（4 月 5 日なら 05/04）", "Day/Month/Year")
                            } else {
                                tr!("月/日/年（4 月 5 日なら 04/05）", "Month/Day/Year")
                            }
                        };
                        egui::ComboBox::from_id_salt("date_order")
                            .width(w)
                            .selected_text(order(self.settings.day_first))
                            .show_ui(ui, |ui| {
                                for day_first in [false, true] {
                                    ui.selectable_value(
                                        &mut self.settings.day_first,
                                        day_first,
                                        order(day_first),
                                    );
                                }
                            });
                        ui.add_space(14.0);
                        ui.horizontal(|ui| {
                            let bw = (w - 8.0) / 2.0;
                            if ui.add_sized([bw, 26.0], egui::Button::new("OK")).clicked() {
                                open = false;
                            }
                            if ui
                                .add_sized(
                                    [bw, 26.0],
                                    egui::Button::new(tr!("キャンセル", "Cancel")),
                                )
                                .clicked()
                            {
                                open = false;
                                cancel = true;
                            }
                        });
                        fit_height(ui, DISPLAY_W, 10.0);
                    });
            },
        );
        if cancel {
            self.settings = s.initial.clone();
        }
        open
    }

    // ------------------------------------------------------------
    // 選択範囲の統計・区間比較
    // ------------------------------------------------------------

    fn stats_ui(&mut self, ctx: &egui::Context, s: StatsDlg) -> Option<Modal> {
        #[derive(PartialEq)]
        enum Act {
            None,
            Close,
            SetA,
            SetB,
        }
        let mut act = Act::None;
        let mut image_rect = None;
        let id = CaptureTarget::Stats.viewport_id();
        let builder = dialog_builder(ctx, id, t_stats(), 430.0, 654.0, true);
        let has_a = self.region_a.is_some();
        ctx.show_viewport_immediate(id, builder, |ui, _| {
            if ui.input(|i| i.viewport().close_requested()) {
                act = Act::Close;
            }
            size_grip_strip(ui, theme::plot_bg());
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE.fill(theme::plot_bg()).inner_margin(8.0))
                .show(ui, |ui| {
                    let avail = ui.available_size();
                    let rows = 2.0;
                    let text_h = (avail.y - 8.0 * (rows + 1.0) - 30.0 * rows).max(50.0);
                    let top = ui.cursor().min;
                    readonly_text(ui, &s.text, vec2(avail.x, text_h));
                    image_rect = Some(egui::Rect::from_min_size(top, vec2(avail.x, text_h)));
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        let bw = ((avail.x - 6.0 * 3.0) / 4.0).max(50.0);
                        ui.spacing_mut().item_spacing.x = 6.0;
                        if ui.add_sized([bw, 30.0], egui::Button::new(tr!("統計をコピー", "Copy stats"))).clicked() {
                            if platform::clipboard_set_text(&s.text) {
                                platform::info_titled(tr!("統計情報をクリップボードにコピーしました。", "Statistics copied to the clipboard."), tr!("コピー完了", "Copied"));
                            } else {
                                platform::error_titled(platform::clipboard_failed(), tr!("エラー", "Error"));
                            }
                        }
                        if ui.add_sized([bw, 30.0], egui::Button::new(tr!("生データもコピー", "Copy raw data too"))).clicked() {
                            match build_raw_data_text(&s.text, &s.column, &s.stats) {
                                None => platform::info_titled(tr!("コピーできる生データがありません。", "There is no raw data to copy."), tr!("情報", "Information")),
                                Some(raw) if platform::clipboard_set_text(&raw) => platform::info_titled(
                                    tr!("統計情報と選択範囲の生データ（時刻・値）をクリップボードにコピーしました。\nExcel等にそのまま貼り付けできます。", "Statistics and the raw data of the selection (time and values) were copied to the clipboard.\nYou can paste them directly into Excel and similar apps."),
                                    tr!("コピー完了", "Copied"),
                                ),
                                Some(_) => platform::error_titled(platform::clipboard_failed(), tr!("エラー", "Error")),
                            }
                        }
                        if ui.add_sized([bw, 30.0], egui::Button::new(tr!("画像をコピー", "Copy image"))).clicked()
                            && let Some(r) = image_rect
                        {
                            self.request_capture(CaptureTarget::Stats, CaptureAction::Clipboard, r);
                        }
                        if ui.add_sized([ui.available_width(), 30.0], egui::Button::new(tr!("閉じる", "Close"))).clicked() {
                            act = Act::Close;
                        }
                    });
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if has_a {
                            let bw = (avail.x - 6.0) / 2.0;
                            ui.spacing_mut().item_spacing.x = 6.0;
                            if ui.add_sized([bw, 30.0], egui::Button::new(tr!("区間Aとして記録", "Record as A"))).clicked() {
                                act = Act::SetA;
                            }
                            if ui.add_sized([ui.available_width(), 30.0], egui::Button::new(tr!("区間Bとして記録・比較", "Record as B & compare"))).clicked() {
                                act = Act::SetB;
                            }
                        } else if ui.add_sized([avail.x, 30.0], egui::Button::new(tr!("区間Aとして記録", "Record as A"))).clicked() {
                            act = Act::SetA;
                        }
                    });
                });
        });
        match act {
            Act::None => Some(Modal::Stats(s)),
            Act::Close => None,
            Act::SetA => {
                self.region_a = Some(RegionSnapshot::new(s.graph_idx, &s.column, &s.stats));
                self.right_drag = None;
                platform::info_titled(
                    tr!(
                        "区間Aとして記録しました。\n比較したい範囲を右クリックドラッグして選択してください。",
                        "Recorded as range A.\nRight-drag to select the range to compare."
                    ),
                    tr!("記録完了", "Recorded"),
                );
                None
            }
            Act::SetB => {
                let a = self.region_a.take()?;
                let b = RegionSnapshot::new(s.graph_idx, &s.column, &s.stats);
                let text_a = build_region_column_text(tr!("区間A", "Range A"), &a);
                let text_b = build_region_column_text(tr!("区間B", "Range B"), &b);
                let text_cmp = build_comparison_text(&a, &b);
                self.modal = Some(Modal::Compare(CompareDlg {
                    text_a,
                    text_b,
                    text_cmp,
                }));
                None
            }
        }
    }

    fn compare_ui(&mut self, ctx: &egui::Context, s: &CompareDlg) -> bool {
        let mut open = true;
        let builder = dialog_builder(
            ctx,
            ViewportId::from_hash_of("compare"),
            t_compare(),
            760.0,
            834.0,
            true,
        );
        ctx.show_viewport_immediate(ViewportId::from_hash_of("compare"), builder, |ui, _| {
            if ui.input(|i| i.viewport().close_requested()) {
                open = false;
            }
            size_grip_strip(ui, theme::plot_bg());
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE.fill(theme::plot_bg()).inner_margin(8.0))
                .show(ui, |ui| {
                    let avail = ui.available_size();
                    let text_h = (avail.y - 8.0 * 2.0 - 30.0).max(50.0);
                    // 区切り線 2 本（幅 6）と、5 個の部品の間の隙間 4 か所（6）を引いて 3 等分する
                    let col_w = ((avail.x - 6.0 * 2.0 - 6.0 * 4.0) / 3.0).max(40.0);
                    // 行の高さを本文に合わせて決める。決めないと、縦の区切り線が残りの高さを
                    // 使い切り、下のボタンが窓の外へ出る
                    let row = egui::Layout::left_to_right(egui::Align::Min);
                    ui.allocate_ui_with_layout(vec2(avail.x, text_h), row, |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        for (i, t) in [&s.text_a, &s.text_b, &s.text_cmp].into_iter().enumerate() {
                            if i > 0 {
                                ui.separator();
                            }
                            ui.vertical(|ui| readonly_text(ui, t, vec2(col_w, text_h)));
                        }
                    });
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        let bw = (avail.x - 6.0) / 2.0;
                        if ui
                            .add_sized(
                                [bw, 30.0],
                                egui::Button::new(tr!("統計をコピー", "Copy stats")),
                            )
                            .clicked()
                        {
                            if platform::clipboard_set_text(&s.summary()) {
                                platform::info_titled(
                                    tr!(
                                        "統計情報をクリップボードにコピーしました。",
                                        "Statistics copied to the clipboard."
                                    ),
                                    tr!("コピー完了", "Copied"),
                                );
                            } else {
                                platform::error_titled(
                                    platform::clipboard_failed(),
                                    tr!("エラー", "Error"),
                                );
                            }
                        }
                        if ui
                            .add_sized(
                                [ui.available_width(), 30.0],
                                egui::Button::new(tr!("閉じる", "Close")),
                            )
                            .clicked()
                        {
                            open = false;
                        }
                    });
                });
        });
        open
    }

    // ------------------------------------------------------------
    // ヘルプ（モードレス）
    // ------------------------------------------------------------

    fn help_ui(&mut self, ctx: &egui::Context) {
        let Some(mut tab) = self.help_open else {
            return;
        };
        let mut open = true;
        let id = ViewportId::from_hash_of("help");
        let builder = super::icon::with_app_icon(
            ViewportBuilder::default()
                .with_title(tr!("ヘルプ", "Help"))
                .with_inner_size([600.0, 500.0])
                .with_visible(viewport_exists(ctx, id)),
        );
        ctx.show_viewport_immediate(id, builder, |ui, _| {
            if ui.input(|i| i.viewport().close_requested()) {
                open = false;
            }
            size_grip_strip(ui, theme::btnface());
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE.fill(theme::btnface()).inner_margin(5.0))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        for (i, name) in [
                            tr!("使い方", "Usage"),
                            tr!("特徴", "Features"),
                            tr!("基本情報", "About"),
                        ]
                        .iter()
                        .enumerate()
                        {
                            ui.selectable_value(&mut tab, i, *name);
                        }
                    });
                    ui.separator();
                    let text = match tab {
                        0 => super::help_text::usage(),
                        1 => super::help_text::features(),
                        _ => super::help_text::version(),
                    };
                    ScrollArea::vertical().show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.label(text);
                    });
                });
        });
        self.help_open = open.then_some(tab);
    }
}

/// 整数の入力（range 内の値だけ反映し、それ以外の間は直前の値のまま）
fn apply_in_range<T: TryFrom<i64>>(text: &str, range: RangeInclusive<i64>, target: &mut T) {
    if text.is_empty() {
        return;
    }
    let v = atoi(text.as_bytes());
    if range.contains(&v)
        && let Ok(v) = T::try_from(v)
    {
        *target = v;
    }
}

/// ホイール刻み幅の入力
fn apply_wheel(text: &str, target: &mut i32) {
    let range =
        i64::from(super::state::WHEEL_ZOOM_STEP_MIN)..=i64::from(super::state::WHEEL_ZOOM_STEP_MAX);
    apply_in_range(text, range, target);
}

/// 上限の入力（1〜cap）
fn apply_limit(text: &str, cap: usize, target: &mut usize) {
    apply_in_range(text, 1..=cap as i64, target);
}

/// 現在の現地時刻（表示例のプレビュー用）
fn now_tm() -> Tm {
    let (y, mo, d, h, mi, s) = platform::local_time();
    let secs = days_from_civil(y, mo, d) * 86400 + h * 3600 + mi * 60 + s;
    secs_to_tm(secs).unwrap_or(Tm {
        year: y,
        mon: mo,
        mday: d,
        hour: h,
        min: mi,
        sec: s,
        wday: 0,
        yday: 0,
        msec: 0,
    })
}
#[cfg(test)]
mod tests {
    use super::*;

    fn set(v: &[usize]) -> BTreeSet<usize> {
        v.iter().copied().collect()
    }

    #[test]
    fn selected_items_move_up_and_down_by_one() {
        assert_eq!(move_order(4, &set(&[2]), true), [0, 2, 1, 3]);
        assert_eq!(move_order(4, &set(&[1]), false), [0, 2, 1, 3]);
    }

    #[test]
    fn items_at_the_end_stay_and_blocks_move_together() {
        assert_eq!(move_order(3, &set(&[0]), true), [0, 1, 2]);
        assert_eq!(move_order(3, &set(&[2]), false), [0, 1, 2]);
        assert_eq!(move_order(5, &set(&[2, 3]), true), [0, 2, 3, 1, 4]);
        // 先頭にいるものはそのままで、ほかは動く
        assert_eq!(move_order(4, &set(&[0, 2]), true), [0, 2, 1, 3]);
    }
}
