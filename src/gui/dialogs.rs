//! モーダルダイアログ（データ整理・結合順・表示設定・統計・区間比較）とヘルプ
//!
//!
//! それぞれ別の OS ウィンドウ（egui のビューポート）として開き、モーダルの間は
//! メイン画面の操作を受け付けない。

use super::app::{App, CaptureAction, Confirm};
use super::state::{
    ColorPreset, DisplaySettings, MAX_SOURCES, PALETTE, XAXIS_AUTO, XAXIS_FORMAT_DEFAULT,
    XAXIS_PRESETS,
};
use super::subwin::SubKind;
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
use std::collections::BTreeSet;

/// データ整理ダイアログの状態
pub struct DataManage {
    selected: BTreeSet<usize>,
    anchor: Option<usize>,
    /// 結合順の確認（開いている間は Some。中身はソース番号の並び）
    reorder: Option<(Vec<usize>, Option<usize>)>,
}

/// 表示設定ダイアログの状態（開いた時点の設定。キャンセルで戻す）
pub struct DisplaySettingsDlg {
    initial: DisplaySettings,
    format_text: String,
    wheel_normal_text: String,
    wheel_fine_text: String,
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
    summary: String,
}

pub enum Modal {
    DataManage(DataManage),
    DisplaySettings(DisplaySettingsDlg),
    Stats(StatsDlg),
    Compare(CompareDlg),
}

// 窓の題名（Win32 の持ち主・無効化の設定で、窓を題名で見分けるのにも使う）。
// モーダルを足すときは、題名をここへ定数で足し、dialog_builder と Modal::titles の両方でこの定数を使う。
// 題名を直に書いたり Modal を通さずに出したりすると、win32::sync_owned_windows が見分けられず、
// 窓はメイン画面より手前には出るが、開いている間もメイン画面を操作できてしまう
// （Modal に種類を足して titles を書き忘れた場合は、match が網羅されずビルドが止まる）
const T_DATA_MANAGE: &str = "データ整理";
const T_REORDER: &str = "結合順の確認";
const T_DISPLAY: &str = "表示設定";
const T_STATS: &str = "統計情報";
const T_COMPARE: &str = "区間A/B比較統計";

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
        })
    }
    pub fn display_settings(s: &DisplaySettings) -> Self {
        Modal::DisplaySettings(DisplaySettingsDlg {
            initial: s.clone(),
            format_text: s.xaxis_format.clone(),
            wheel_normal_text: s.wheel_normal.to_string(),
            wheel_fine_text: s.wheel_fine.to_string(),
        })
    }
    /// 開いているモーダルの題名（下から順。データ整理で結合順の確認を出していればその 2 つ）
    pub fn titles(&self) -> Vec<&'static str> {
        match self {
            Modal::DataManage(s) if s.reorder.is_some() => vec![T_DATA_MANAGE, T_REORDER],
            Modal::DataManage(_) => vec![T_DATA_MANAGE],
            Modal::DisplaySettings(_) => vec![T_DISPLAY],
            Modal::Stats(_) => vec![T_STATS],
            Modal::Compare(_) => vec![T_COMPARE],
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

/// ダイアログ用のビューポート（開くときメイン画面の中央に置く）
fn dialog_builder(
    ctx: &egui::Context,
    id: ViewportId,
    title: &str,
    w: f32,
    h: f32,
    resizable: bool,
) -> ViewportBuilder {
    let (w, h) = clamp_to_monitor(ctx, w, h);
    let exists = viewport_exists(ctx, id);
    let mut b = ViewportBuilder::default()
        .with_title(title)
        .with_inner_size([w, h])
        .with_visible(exists)
        .with_resizable(resizable)
        .with_minimize_button(false)
        .with_maximize_button(resizable);
    if let Some(icon) = super::icon::app_icon() {
        b = b.with_icon(icon);
    }
    // 位置は作るときだけ決める。毎回渡すと egui が差分を移動命令として送り、
    // メイン画面を動かすと別窓までついてきてしまう
    if !exists && let Some(outer) = ctx.input(|i| i.viewport().outer_rect) {
        let c = outer.center();
        b = b.with_position([(c.x - w / 2.0).max(0.0), (c.y - h / 2.0).max(0.0)]);
    }
    b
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
            };
            // 統計・比較の後続処理で別のモーダルが設定されていれば、そちらを優先する
            if self.modal.is_none() {
                self.modal = keep;
            }
            if self.modal.is_none() {
                self.right_drag = None;
            }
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
            T_DATA_MANAGE,
            480.0,
            360.0,
            false,
        );
        ctx.show_viewport_immediate(ViewportId::from_hash_of("data_manage"), builder, |ui, _| {
            if ui.input(|i| i.viewport().close_requested()) {
                open = false;
            }
            // 結合順の確認・メッセージを出している間は操作できない
            let in_reorder = s.reorder.is_some() || msgbox::is_open();
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE.fill(theme::btnface()).inner_margin(8.0))
                .show(ui, |ui| {
                    ui.add_enabled_ui(!in_reorder, |ui| {
                        ui.label("読み込み済みデータ（複数選択可）");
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
                                            for (i, src) in self.sources.iter().enumerate() {
                                                let sel = s.selected.contains(&i);
                                                if ui.selectable_label(sel, src.label()).clicked() {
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
                                    .add_sized([90.0, 28.0], egui::Button::new("結合"))
                                    .clicked()
                                {
                                    self.dm_merge(s);
                                }
                                ui.add_space(8.0);
                                if ui
                                    .add_sized([90.0, 28.0], egui::Button::new("削除"))
                                    .clicked()
                                {
                                    self.dm_delete(s);
                                }
                            });
                        });
                        ui.add_space(8.0);
                        if ui
                            .add_sized([ui.available_width(), 30.0], egui::Button::new("閉じる"))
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
        open
    }

    fn dm_delete(&mut self, s: &mut DataManage) {
        if s.selected.is_empty() {
            platform::warn("削除するデータを1つ以上選択してください。");
            return;
        }
        let msg = format!(
            "選択した{}件のデータを一覧から削除します。よろしいですか？",
            s.selected.len()
        );
        // 答えは確認を閉じたフレームで App::poll_confirm が受け取り、「はい」なら消して選択を外す
        let idx: Vec<usize> = s.selected.iter().copied().collect();
        self.pending_confirm = Some(Confirm::Delete(idx));
        platform::confirm(&msg);
    }

    fn dm_merge(&mut self, s: &mut DataManage) {
        if s.selected.len() < 2 {
            platform::warn("結合するデータを2つ以上選択してください。");
            return;
        }
        let idx: Vec<usize> = s.selected.iter().copied().collect();
        let datas: Vec<_> = idx
            .iter()
            .map(|&i| self.sources.get(i).and_then(|x| x.data.clone()))
            .collect();
        if datas.iter().any(Option::is_none) {
            platform::warn(
                "読込中のデータが含まれているため結合できません。\n読込完了後に再度お試しください。",
            );
            return;
        }
        let datas: Vec<_> = datas.into_iter().flatten().collect();
        if datas[1..].iter().any(|d| !columns_match(&datas[0], d)) {
            platform::warn(
                "選択したデータの列構成が一致しないため結合できません。\n列構成が同じデータ同士のみ結合できます。",
            );
            return;
        }
        // ファイル名順に並べてから結合順の確認へ
        let mut order = idx;
        order.sort_by_cached_key(|&i| {
            self.sources[i]
                .data
                .as_ref()
                .map(|d| encode_cp932(base_name(&d.filepath)))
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
            T_REORDER,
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
                    ui.label("この順番で結合します（並べ替え可）");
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
                                            let name = self
                                                .sources
                                                .get(si)
                                                .map(|x| x.label())
                                                .unwrap_or_default();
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
                                .add_sized([70.0, 26.0], egui::Button::new("上へ"))
                                .clicked()
                                && let Some(p) = *sel
                                && p > 0
                            {
                                order.swap(p, p - 1);
                                *sel = Some(p - 1);
                            }
                            ui.add_space(8.0);
                            if ui
                                .add_sized([70.0, 26.0], egui::Button::new("下へ"))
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
                            .add_sized([w, 28.0], egui::Button::new("キャンセル"))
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
            platform::warn("ソースの最大数（32）に達しているため、結合データを追加できません。");
            return;
        }
        let parts: Vec<_> = order
            .iter()
            .filter_map(|&i| self.sources[i].data.clone())
            .collect();
        let refs: Vec<&hayanami::core::data::LogData> = parts.iter().map(|a| a.as_ref()).collect();
        let Some(merged) = merge_sources(&refs) else {
            platform::error("結合に失敗しました（メモリ不足の可能性があります）。");
            return;
        };
        self.add_source(merged);
        // 答えは確認を閉じたフレームで App::poll_confirm が受け取る
        self.pending_confirm = Some(Confirm::RemoveMerged(order.to_vec()));
        platform::confirm("結合が完了しました。\n結合に使用した元データを一覧から削除しますか？");
        s.clear_selection();
    }

    // ------------------------------------------------------------
    // 表示設定
    // ------------------------------------------------------------

    fn display_settings_ui(&mut self, ctx: &egui::Context, s: &mut DisplaySettingsDlg) -> bool {
        let mut open = true;
        let mut cancel = false;
        // 高さ＝中身 398px（Yu Gothic UI で実測。ボタンの下端まで。明るさの選択 52px を含む）＋下の余白 10px（左右の余白と同じ）
        let builder = dialog_builder(
            ctx,
            ViewportId::from_hash_of("display_settings"),
            T_DISPLAY,
            360.0,
            408.0,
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
                        ui.label("画面の明るさ");
                        ui.horizontal(|ui| {
                            for (mode, text) in [
                                (ThemeMode::Light, "ライト"),
                                (ThemeMode::Dark, "ダーク"),
                                (ThemeMode::System, "Windowsに合わせる"),
                            ] {
                                if ui.radio(self.settings.theme == mode, text).clicked() {
                                    self.settings.theme = mode;
                                }
                            }
                        });
                        ui.add_space(14.0);
                        ui.label("グラフの色");
                        let mut varied = self.settings.color == ColorPreset::Varied;
                        if ui.radio(varied, "グラフ別配色").clicked() {
                            varied = true;
                            self.settings.color = ColorPreset::Varied;
                        }
                        let _ = varied;
                        // 色 1〜10（5 列 × 2 行）
                        let sw_gap = 3.0;
                        let sw_w = ((w - sw_gap * 4.0) / 5.0).trunc();
                        for row in 0..2 {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = sw_gap;
                                for col in 0..5 {
                                    let i = row * 5 + col;
                                    let (r, g, b) = PALETTE[i];
                                    let (rect, resp) = ui.allocate_exact_size(
                                        vec2(sw_w, 26.0),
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
                        ui.label("X軸の時刻表示形式");
                        let preset_idx =
                            XAXIS_PRESETS.iter().position(|(_, f)| *f == s.format_text);
                        let mut sel = preset_idx.unwrap_or(XAXIS_PRESETS.len());
                        let before = sel;
                        egui::ComboBox::from_id_salt("xfmt_preset")
                            .width(w - 8.0)
                            .selected_text(XAXIS_PRESETS.get(sel).map_or("(カスタム)", |p| p.0))
                            .show_ui(ui, |ui| {
                                for (i, (label, _)) in XAXIS_PRESETS.iter().enumerate() {
                                    ui.selectable_value(&mut sel, i, *label);
                                }
                                ui.selectable_value(&mut sel, XAXIS_PRESETS.len(), "(カスタム)");
                            });
                        if sel != before {
                            // 「自動」から(カスタム)へ移る時は、編集の元になる書式を入れる
                            let f = match XAXIS_PRESETS.get(sel) {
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
                        let mut auto_text = String::from("（自動）");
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
                            ui.label("グラフの幅と表示期間に合わせて変える");
                        } else {
                            ui.label(format!("表示例: {}", strftime(&s.format_text, &now_tm())));
                        }
                        ui.add_space(14.0);
                        ui.label("マウスホイールズームの刻み幅（1回転あたり）");
                        ui.horizontal(|ui| {
                            ui.label("通常：");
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
                            ui.label("Shift併用：");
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
                        ui.checkbox(&mut self.settings.break_gaps, "値がない所で線を切る");
                        ui.add_space(14.0);
                        ui.horizontal(|ui| {
                            let bw = (w - 8.0) / 2.0;
                            if ui.add_sized([bw, 26.0], egui::Button::new("OK")).clicked() {
                                open = false;
                            }
                            if ui
                                .add_sized([bw, 26.0], egui::Button::new("キャンセル"))
                                .clicked()
                            {
                                open = false;
                                cancel = true;
                            }
                        });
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
        let builder = dialog_builder(
            ctx,
            SubKind::Stats.viewport_id(),
            T_STATS,
            430.0,
            640.0,
            true,
        );
        let has_a = self.region_a.is_some();
        ctx.show_viewport_immediate(SubKind::Stats.viewport_id(), builder, |ui, _| {
            if ui.input(|i| i.viewport().close_requested()) {
                act = Act::Close;
            }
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
                        if ui.add_sized([bw, 30.0], egui::Button::new("統計をコピー")).clicked() {
                            if platform::clipboard_set_text(&s.text) {
                                platform::info_titled("統計情報をクリップボードにコピーしました。", "コピー完了");
                            } else {
                                platform::error_titled(platform::CLIPBOARD_FAILED, "エラー");
                            }
                        }
                        if ui.add_sized([bw, 30.0], egui::Button::new("生データもコピー")).clicked() {
                            match build_raw_data_text(&s.text, &s.column, &s.stats) {
                                None => platform::info_titled("コピーできる生データがありません。", "情報"),
                                Some(raw) if platform::clipboard_set_text(&raw) => platform::info_titled(
                                    "統計情報と選択範囲の生データ（時刻・値）をクリップボードにコピーしました。\nExcel等にそのまま貼り付けできます。",
                                    "コピー完了",
                                ),
                                Some(_) => platform::error_titled(platform::CLIPBOARD_FAILED, "エラー"),
                            }
                        }
                        if ui.add_sized([bw, 30.0], egui::Button::new("画像をコピー")).clicked()
                            && let Some(r) = image_rect
                        {
                            self.request_capture(Some(SubKind::Stats), CaptureAction::Clipboard, r);
                        }
                        if ui.add_sized([ui.available_width(), 30.0], egui::Button::new("閉じる")).clicked() {
                            act = Act::Close;
                        }
                    });
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if has_a {
                            let bw = (avail.x - 6.0) / 2.0;
                            ui.spacing_mut().item_spacing.x = 6.0;
                            if ui.add_sized([bw, 30.0], egui::Button::new("区間Aとして記録")).clicked() {
                                act = Act::SetA;
                            }
                            if ui.add_sized([ui.available_width(), 30.0], egui::Button::new("区間Bとして記録・比較")).clicked() {
                                act = Act::SetB;
                            }
                        } else if ui.add_sized([avail.x, 30.0], egui::Button::new("区間Aとして記録")).clicked() {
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
                    "区間Aとして記録しました。\n比較したい範囲を右クリックドラッグして選択してください。",
                    "記録完了",
                );
                None
            }
            Act::SetB => {
                let a = self.region_a.take()?;
                let b = RegionSnapshot::new(s.graph_idx, &s.column, &s.stats);
                let text_a = build_region_column_text("区間A", &a);
                let text_b = build_region_column_text("区間B", &b);
                let text_cmp = build_comparison_text(&a, &b);
                let sep = "----------------------------------------\r\n";
                let summary = format!("{text_a}{sep}{text_b}{sep}{text_cmp}");
                self.modal = Some(Modal::Compare(CompareDlg {
                    text_a,
                    text_b,
                    text_cmp,
                    summary,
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
            T_COMPARE,
            760.0,
            820.0,
            true,
        );
        ctx.show_viewport_immediate(ViewportId::from_hash_of("compare"), builder, |ui, _| {
            if ui.input(|i| i.viewport().close_requested()) {
                open = false;
            }
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE.fill(theme::plot_bg()).inner_margin(8.0))
                .show(ui, |ui| {
                    let avail = ui.available_size();
                    let text_h = (avail.y - 8.0 * 2.0 - 30.0).max(50.0);
                    let col_w = ((avail.x - 2.0 * 2.0 - 6.0 * 4.0) / 3.0).max(40.0);
                    ui.horizontal_top(|ui| {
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
                            .add_sized([bw, 30.0], egui::Button::new("統計をコピー"))
                            .clicked()
                        {
                            if platform::clipboard_set_text(&s.summary) {
                                platform::info_titled(
                                    "統計情報をクリップボードにコピーしました。",
                                    "コピー完了",
                                );
                            } else {
                                platform::error_titled(platform::CLIPBOARD_FAILED, "エラー");
                            }
                        }
                        if ui
                            .add_sized([ui.available_width(), 30.0], egui::Button::new("閉じる"))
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
        let mut builder = ViewportBuilder::default()
            .with_title("ヘルプ")
            .with_inner_size([600.0, 500.0])
            .with_visible(viewport_exists(ctx, id));
        if let Some(icon) = super::icon::app_icon() {
            builder = builder.with_icon(icon);
        }
        ctx.show_viewport_immediate(id, builder, |ui, _| {
            if ui.input(|i| i.viewport().close_requested()) {
                open = false;
            }
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE.fill(theme::btnface()).inner_margin(5.0))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        for (i, name) in ["使い方", "特徴", "基本情報"].iter().enumerate()
                        {
                            ui.selectable_value(&mut tab, i, *name);
                        }
                    });
                    ui.separator();
                    let text = match tab {
                        0 => super::help_text::USAGE,
                        1 => super::help_text::FEATURES,
                        _ => super::help_text::VERSION,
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

/// ホイール刻み幅の入力（範囲内の整数だけ反映し、それ以外の間は直前の値のまま）
fn apply_wheel(text: &str, target: &mut i32) {
    if text.is_empty() {
        return;
    }
    let v = atoi(text.as_bytes());
    if (i64::from(super::state::WHEEL_ZOOM_STEP_MIN)..=i64::from(super::state::WHEEL_ZOOM_STEP_MAX))
        .contains(&v)
    {
        *target = v as i32;
    }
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
    })
}
