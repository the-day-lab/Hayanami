//! 追加の道具のダイアログ（時間ずらし・表示範囲の指定・演算列・目印・条件で探す）

use super::app::App;
use super::dialogs::{Modal, dialog_builder};
use super::state::{Mark, Source, add_mark, length_text, source_label};
use super::theme;
use egui::{ScrollArea, TextEdit, Ui, ViewportId};
use hayanami::core::lag::estimate_lag;
use hayanami::core::stats::{Event, find_events};
use hayanami::core::time::{format_timestamp_full_into, format_timestamp_ms, parse_input_time};
use hayanami::tr;

pub fn t_shift() -> &'static str {
    tr!("時間ずらし", "Time Offset")
}

pub fn t_range() -> &'static str {
    tr!("表示範囲の指定", "Go to Time Range")
}

pub fn t_derived() -> &'static str {
    tr!("演算列の追加", "Add Calculated Column")
}

pub fn t_marks() -> &'static str {
    tr!("目印の一覧", "Marks")
}

pub fn t_rename() -> &'static str {
    tr!("列の名前を変える", "Rename Column")
}

pub fn t_unit() -> &'static str {
    tr!("列の単位", "Column Unit")
}

pub fn t_events() -> &'static str {
    tr!("条件で探す", "Find Events")
}

/// ダイアログを 1 枚出す。閉じるボタン（×）か Esc で false。高さは中身に合わせて変わる
pub(super) fn dialog(
    ctx: &egui::Context,
    key: &str,
    title: &str,
    size: (f32, f32),
    add: impl FnOnce(&mut Ui) -> bool,
) -> bool {
    let id = ViewportId::from_hash_of(key);
    let builder = dialog_builder(ctx, id, title, size.0, size.1, false);
    let mut add = Some(add);
    let mut open = true;
    ctx.show_viewport_immediate(id, builder, |ui, _| {
        if ui.input(|i| i.viewport().close_requested() || i.key_pressed(egui::Key::Escape)) {
            open = false;
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(theme::btnface()).inner_margin(10.0))
            .show(ui, |ui| {
                // メッセージを出している間は操作できない
                ui.add_enabled_ui(!super::msgbox::is_open(), |ui| {
                    if let Some(add) = add.take()
                        && !add(ui)
                    {
                        open = false;
                    }
                });
                // 高さは中身に合わせる（size の高さは開いた瞬間の目安）
                super::dialogs::fit_height(ui, size.0, 10.0);
            });
    });
    open
}

/// 時間ずらしの入力欄（ソースごと。単位は秒、行番号のデータは行）
pub struct ShiftDlg {
    rows: Vec<(u64, String)>,
    /// 時差で入力するときの対象（None はすべて）と、データの時差・表示する時差（分）
    zone_target: Option<u64>,
    zone_from: i32,
    zone_to: i32,
    /// 波形で合わせるときの基準と合わせる側（ソースの位置, 列）、探すずれの上限（秒）、結果の文言
    lag_ref: (usize, usize),
    lag_tgt: (usize, usize),
    lag_max: String,
    lag_msg: Option<(bool, String)>,
}

/// 窓の結果の文言（成功なら ok_color、失敗ならしきい値の色）
pub(super) fn result_label(ui: &mut Ui, msg: &Option<(bool, String)>, ok_color: egui::Color32) {
    if let Some((ok, text)) = msg {
        let color = if *ok { ok_color } else { theme::threshold() };
        ui.colored_label(color, text);
    }
}

/// 時間ずらしの窓で、見出しの列の幅（どの節でも入力欄の左端をそろえる）
const SHIFT_LABEL_W: f32 = 84.0;

/// データと列を選ぶ 2 つの欄（横に並べる。残りの幅いっぱい）
fn column_picker(ui: &mut Ui, id: &str, sources: &[Source], pick: &mut (usize, usize)) {
    pick.0 = pick.0.min(sources.len().saturating_sub(1));
    let names: &[String] = sources
        .get(pick.0)
        .and_then(|s| s.data.as_ref())
        .map_or(&[], |d| &d.names);
    pick.1 = pick.1.min(names.len().saturating_sub(1));
    // 2 つの欄で残りの幅を分ける（データ 55%・列 45%）
    let gap = ui.spacing().item_spacing.x;
    let src_w = ((ui.available_width() - gap) * 0.55).floor();
    let col_w = ui.available_width() - gap - src_w;
    ui.horizontal(|ui| {
        egui::ComboBox::from_id_salt(format!("{id}_src"))
            .width(src_w)
            .truncate()
            .selected_text(source_label(sources, pick.0))
            .show_ui(ui, |ui| {
                for i in 0..sources.len() {
                    ui.selectable_value(&mut pick.0, i, source_label(sources, i));
                }
            });
        egui::ComboBox::from_id_salt(format!("{id}_col"))
            .width(col_w)
            .truncate()
            .selected_text(names.get(pick.1).map_or("", String::as_str))
            .show_ui(ui, |ui| {
                for (i, name) in names.iter().enumerate() {
                    ui.selectable_value(&mut pick.1, i, name);
                }
            });
    });
}

/// 時差の選択肢（UTC との差を分で表した値と、主な地域）
fn zones() -> [(i32, &'static str); 19] {
    [
        (-600, tr!("ハワイ", "Hawaii")),
        (-480, tr!("米国西部（標準時）", "US Pacific (standard)")),
        (-420, tr!("米国西部（夏時間）", "US Pacific (daylight)")),
        (-360, tr!("米国中部（標準時）", "US Central (standard)")),
        (-300, tr!("米国東部（標準時）", "US Eastern (standard)")),
        (-240, tr!("米国東部（夏時間）", "US Eastern (daylight)")),
        (-180, tr!("ブラジル", "Brazil")),
        (0, tr!("協定世界時・英国（標準時）", "UTC / UK (standard)")),
        (
            60,
            tr!(
                "中欧（標準時）・英国（夏時間）",
                "Central Europe / UK summer"
            ),
        ),
        (120, tr!("中欧（夏時間）", "Central Europe summer")),
        (240, tr!("ドバイ", "Dubai")),
        (330, tr!("インド", "India")),
        (420, tr!("タイ・ベトナム", "Thailand / Vietnam")),
        (
            480,
            tr!("中国・台湾・シンガポール", "China / Taiwan / Singapore"),
        ),
        (540, tr!("日本・韓国", "Japan / Korea")),
        (600, tr!("豪州東部（標準時）", "Australia East (standard)")),
        (660, tr!("豪州東部（夏時間）", "Australia East (daylight)")),
        (
            720,
            tr!("ニュージーランド（標準時）", "New Zealand (standard)"),
        ),
        (
            780,
            tr!("ニュージーランド（夏時間）", "New Zealand (daylight)"),
        ),
    ]
}

/// 「UTC+09:00」の形
fn utc_text(minutes: i32) -> String {
    let sign = if minutes < 0 { '-' } else { '+' };
    let m = minutes.abs();
    format!("UTC{sign}{:02}:{:02}", m / 60, m % 60)
}

fn zone_label(minutes: i32) -> String {
    match zones().iter().find(|z| z.0 == minutes) {
        Some((_, name)) => format!("{} {name}", utc_text(minutes)),
        None => utc_text(minutes),
    }
}

fn zone_combo(ui: &mut Ui, id: &str, value: &mut i32) {
    egui::ComboBox::from_id_salt(id)
        .width(ui.available_width())
        .height(280.0)
        .selected_text(zone_label(*value))
        .show_ui(ui, |ui| {
            for (minutes, _) in zones() {
                ui.selectable_value(value, minutes, zone_label(minutes));
            }
        });
}

/// 秒（行）の欄の表示
fn offset_text(ms: f64) -> String {
    let s = format!("{:.3}", ms / 1000.0);
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

impl Modal {
    pub fn time_shift(sources: &[Source]) -> Self {
        Modal::Shift(ShiftDlg {
            zone_target: None,
            zone_from: 0,
            zone_to: 540,
            lag_ref: (0, 0),
            lag_tgt: (1.min(sources.len().saturating_sub(1)), 0),
            lag_max: String::new(),
            lag_msg: None,
            rows: sources
                .iter()
                .map(|s| (s.id, offset_text(s.offset_ms)))
                .collect(),
        })
    }
}

impl App {
    pub(super) fn shift_ui(&mut self, ctx: &egui::Context, s: &mut ShiftDlg) -> bool {
        dialog(ctx, "time_shift", t_shift(), (520.0, 480.0), |ui| {
            ui.label(tr!(
                "ずらす量（秒。＋で後ろへ。行番号のデータは行数）",
                "Offset (seconds, + moves later; rows for row-number data)"
            ));
            ScrollArea::vertical().max_height(150.0).show(ui, |ui| {
                ui.vertical(|ui| {
                    for (id, text) in &mut s.rows {
                        let Some(i) = self.sources.iter().position(|x| x.id == *id) else {
                            continue;
                        };
                        // ファイル名は左寄せで欄の手前まで、欄は右端にそろえる
                        let edit_w = 90.0;
                        let name_w = ui.available_width() - edit_w - ui.spacing().item_spacing.x;
                        ui.horizontal(|ui| {
                            ui.allocate_ui_with_layout(
                                egui::vec2(name_w, 20.0),
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    ui.set_width(name_w);
                                    ui.add(
                                        egui::Label::new(source_label(&self.sources, i)).truncate(),
                                    );
                                },
                            );
                            ui.add(TextEdit::singleline(text).desired_width(edit_w));
                        });
                    }
                });
            });
            ui.add_space(8.0);
            let mut apply = false;
            ui.horizontal(|ui| {
                if ui
                    .button(tr!("先頭をそろえる", "Align starts"))
                    .on_hover_text(tr!(
                        "全部の先頭の時刻を、一覧のいちばん上のデータの先頭にそろえる",
                        "Moves every data set so that it starts when the first one in the list starts"
                    ))
                    .clicked()
                {
                    self.align_offsets(s);
                    apply = true;
                }
                if ui.button(tr!("0 に戻す", "Reset to 0")).clicked() {
                    for (_, text) in &mut s.rows {
                        *text = "0".into();
                    }
                    apply = true;
                }
            });
            ui.separator();
            apply |= self.zone_ui(ui, s);
            ui.separator();
            self.lag_ui(ui, s);
            ui.separator();
            let was_sync = self.sync_time;
            ui.checkbox(
                &mut self.sync_time,
                tr!(
                    "日時同期（全グラフを同じ時間軸で表示）",
                    "Sync date/time (show all graphs on one time axis)"
                ),
            );
            if self.sync_time && !was_sync {
                self.sync_all_to_top();
            }
            ui.add_space(8.0);
            let mut keep = true;
            ui.horizontal(|ui| {
                apply |= ui.button(tr!("適用", "Apply")).clicked();
                keep = !ui.button(tr!("閉じる", "Close")).clicked();
            });
            if apply {
                self.apply_offsets(s);
            }
            keep
        })
    }

    /// 時差を選んで、ずらす量の欄へ入れる。入れたら true
    fn zone_ui(&self, ui: &mut Ui, s: &mut ShiftDlg) -> bool {
        ui.label(tr!(
            "時差で入力（行番号のデータは対象外）",
            "Set from time zones (row-number data is skipped)"
        ));
        let target_name = |id: u64| {
            let i = self.sources.iter().position(|x| x.id == id);
            i.map(|i| source_label(&self.sources, i))
        };
        let mut pressed = false;
        egui::Grid::new("zone_rows")
            .num_columns(2)
            .min_col_width(SHIFT_LABEL_W)
            .show(ui, |ui| {
                ui.label(tr!("対象", "Data"));
                egui::ComboBox::from_id_salt("zone_target")
                    .width(ui.available_width())
                    .truncate()
                    .selected_text(
                        s.zone_target
                            .and_then(target_name)
                            .unwrap_or_else(|| tr!("すべてのデータ", "All data").to_string()),
                    )
                    .show_ui(ui, |ui| {
                        let all = tr!("すべてのデータ", "All data");
                        ui.selectable_value(&mut s.zone_target, None, all);
                        for (id, _) in &s.rows {
                            if let Some(name) = target_name(*id) {
                                ui.selectable_value(&mut s.zone_target, Some(*id), name);
                            }
                        }
                    });
                ui.end_row();
                ui.label(tr!("データの時差", "Data is in"));
                zone_combo(ui, "zone_from", &mut s.zone_from);
                ui.end_row();
                ui.label(tr!("表示する時差", "Show in"));
                zone_combo(ui, "zone_to", &mut s.zone_to);
                ui.end_row();
            });
        if ui.button(tr!("時差を反映", "Apply time zones")).clicked() {
            let ms = f64::from(s.zone_to - s.zone_from) * 60_000.0;
            for (id, text) in &mut s.rows {
                let row_data = self
                    .sources
                    .iter()
                    .find(|x| x.id == *id)
                    .and_then(|x| x.data.as_ref())
                    .is_none_or(|d| d.is_row_axis());
                if !row_data && s.zone_target.is_none_or(|t| t == *id) {
                    *text = offset_text(ms);
                    pressed = true;
                }
            }
        }
        pressed
    }

    /// 波形の形から時間のずれを求めて、合わせる側の欄へ入れる
    fn lag_ui(&self, ui: &mut Ui, s: &mut ShiftDlg) {
        ui.label(tr!(
            "波形の形で合わせる（相互相関でずれを求める）",
            "Line up by waveform (cross-correlation)"
        ));
        egui::Grid::new("lag_rows")
            .num_columns(2)
            .min_col_width(SHIFT_LABEL_W)
            .show(ui, |ui| {
                ui.label(tr!("基準", "Reference"));
                column_picker(ui, "lag_ref", &self.sources, &mut s.lag_ref);
                ui.end_row();
                ui.label(tr!("合わせる側", "Move"));
                column_picker(ui, "lag_tgt", &self.sources, &mut s.lag_tgt);
                ui.end_row();
                ui.label(tr!("探す範囲", "Search"));
                ui.horizontal(|ui| {
                    ui.label("±");
                    ui.add(
                        TextEdit::singleline(&mut s.lag_max)
                            .hint_text(tr!("自動", "auto"))
                            .desired_width(70.0),
                    );
                    ui.label(tr!(
                        "秒（空欄なら短い方のデータの長さの半分）",
                        "s (empty: half the shorter data)"
                    ));
                });
                ui.end_row();
            });
        if ui
            .button(tr!("ずれを求めて欄へ入れる", "Find the offset"))
            .clicked()
        {
            s.lag_msg = Some(self.find_lag(s));
        }
        result_label(ui, &s.lag_msg, theme::text());
    }

    /// 相互相関でずれを求め、合わせる側の欄を書き換える。結果の文言を返す（成功なら真）
    fn find_lag(&self, s: &mut ShiftDlg) -> (bool, String) {
        let get = |(i, c): (usize, usize)| {
            let src = self.sources.get(i)?;
            let d = src.data.as_ref()?;
            d.cols.get(c)?;
            Some((src, d, c))
        };
        let (Some((_, rd, rc)), Some((tsrc, td, tc))) = (get(s.lag_ref), get(s.lag_tgt)) else {
            return (
                false,
                tr!("データか列がありません。", "No data or column.").into(),
            );
        };
        if s.lag_ref.0 == s.lag_tgt.0 {
            return (
                false,
                tr!(
                    "基準と合わせる側には別のデータを選んでください。",
                    "Pick different data for the two."
                )
                .into(),
            );
        }
        if rd.is_row_axis() != td.is_row_axis() {
            return (
                false,
                tr!(
                    "日時のデータと行番号のデータは合わせられません。",
                    "Dated and row-number data cannot be lined up."
                )
                .into(),
            );
        }
        let span = |d: &hayanami::core::data::LogData| d.time_span().map_or(0.0, |(a, b)| b - a);
        let max = match s.lag_max.trim() {
            "" => span(rd).min(span(td)) / 2.0,
            t => match t.parse::<f64>() {
                Ok(v) if v > 0.0 => v * 1000.0,
                _ => {
                    return (
                        false,
                        tr!(
                            "探す範囲は 0 より大きい数値で入れてください。",
                            "Enter a number above 0 for the search range."
                        )
                        .into(),
                    );
                }
            },
        };
        let Some(lag) = estimate_lag(&rd.ts, &rd.cols[rc], &td.ts, &td.cols[tc], max) else {
            return (
                false,
                tr!(
                    "ずれを求められませんでした（重なる所が少ないか、値が一定です）。",
                    "Could not find an offset (too little overlap, or flat values)."
                )
                .into(),
            );
        };
        let total = tsrc.offset_ms + lag.shift;
        if let Some((_, text)) = s.rows.iter_mut().find(|(id, _)| *id == tsrc.id) {
            *text = offset_text(total);
        }
        let unit = if td.is_row_axis() {
            tr!("行", " rows")
        } else {
            tr!("秒", " s")
        };
        let shift = offset_text(lag.shift);
        let weak = lag.corr < 0.5;
        (
            !weak,
            if weak {
                tr!(
                    format!(
                        "ずれ {shift}{unit}（相関 {:.2}。形があまり似ていないので確かめてください）。「適用」で反映します。",
                        lag.corr
                    ),
                    format!(
                        "Offset {shift}{unit} (correlation {:.2}, weak: please check). Press Apply.",
                        lag.corr
                    )
                )
            } else {
                tr!(
                    format!(
                        "ずれ {shift}{unit}（相関 {:.2}）。「適用」で反映します。",
                        lag.corr
                    ),
                    format!(
                        "Offset {shift}{unit} (correlation {:.2}). Press Apply.",
                        lag.corr
                    )
                )
            },
        )
    }

    /// 先頭の時刻を、一覧のいちばん上のソースにそろえる量を欄へ入れる（横軸の種類が違うものは変えない）
    fn align_offsets(&self, s: &mut ShiftDlg) {
        let mut base: Option<(f64, bool)> = None;
        for (id, text) in &mut s.rows {
            let Some(src) = self.sources.iter().find(|x| x.id == *id) else {
                continue;
            };
            let Some(d) = &src.data else { continue };
            let Some(first) = d.first_ts() else { continue };
            match base {
                None => base = Some((first, d.is_row_axis())),
                Some((t, rows)) if rows == d.is_row_axis() => {
                    *text = offset_text(src.offset_ms + t - first);
                }
                Some(_) => {}
            }
        }
    }

    fn apply_offsets(&mut self, s: &mut ShiftDlg) {
        let mut failed = false;
        for (id, text) in &s.rows {
            let Some(i) = self.sources.iter().position(|x| x.id == *id) else {
                continue;
            };
            // 欄の表示が今の値と同じなら変えない（表示の丸めで動かさない）
            if *text == offset_text(self.sources[i].offset_ms) {
                continue;
            }
            match text.trim().parse::<f64>() {
                Ok(v) if self.set_offset(i, (v * 1000.0 * 1000.0).round() / 1000.0) => {}
                _ => failed = true,
            }
        }
        for (id, text) in &mut s.rows {
            if let Some(src) = self.sources.iter().find(|x| x.id == *id) {
                *text = offset_text(src.offset_ms);
            }
        }
        // 表示範囲は、ずらした後の先頭グラフの全体に合わせ直す
        self.reset_view();
        if self.sync_time {
            self.sync_all_to_top();
        }
        if failed {
            super::platform::warn(tr!(
                "数値でない欄、または日時が扱える範囲を超える欄は変えませんでした。",
                "Fields that are not numbers, or would move the data out of range, were not changed."
            ));
        }
    }
}

/// 表示範囲の指定の入力欄
pub struct RangeDlg {
    start: String,
    end: String,
    /// None は全部のグラフ
    target: Option<usize>,
    error: bool,
}

/// 入力欄に入れる日時の文字
fn time_text(ts: f64) -> String {
    let mut out = Vec::new();
    format_timestamp_full_into(&mut out, ts);
    String::from_utf8_lossy(&out).into_owned()
}

impl App {
    /// 表示範囲の指定を開く（欄には、データがある最初のグラフの今の範囲を入れる）
    pub fn open_range_dialog(&mut self) {
        let st = self.draw_state();
        let Some((a, b)) = (0..self.graph_count).find_map(|gi| st.axis_range(gi)) else {
            super::platform::info(tr!(
                "グラフに表示しているデータがありません。",
                "No data is shown in the graphs."
            ));
            return;
        };
        self.modal = Some(Modal::Range(RangeDlg {
            start: time_text(a),
            end: time_text(b),
            target: None,
            error: false,
        }));
    }

    pub(super) fn range_ui(&mut self, ctx: &egui::Context, s: &mut RangeDlg) -> bool {
        dialog(ctx, "time_range", t_range(), (350.0, 250.0), |ui| {
            egui::Grid::new("range_rows").num_columns(2).show(ui, |ui| {
                ui.label(tr!("開始", "Start"));
                ui.add(TextEdit::singleline(&mut s.start).desired_width(ui.available_width()));
                ui.end_row();
                ui.label(tr!("終了", "End"));
                ui.add(TextEdit::singleline(&mut s.end).desired_width(ui.available_width()));
                ui.end_row();
                ui.label(tr!("対象", "Apply to"));
                let name = |t: Option<usize>| match t {
                    None => tr!("すべてのグラフ", "All graphs").to_string(),
                    Some(i) => tr!(format!("グラフ{}", i + 1), format!("Graph {}", i + 1)),
                };
                egui::ComboBox::from_id_salt("range_target")
                    .selected_text(name(s.target))
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut s.target, None, name(None));
                        for i in 0..self.graph_count {
                            ui.selectable_value(&mut s.target, Some(i), name(Some(i)));
                        }
                    });
                ui.end_row();
            });
            // 窓の幅で折り返す（折り返さないと右端で切れる）
            ui.add(
                egui::Label::new(tr!(
                    "例: 2026/1/2 13:05:00 ／ 13:05（日付は今のまま）\n行番号のデータは行の数字",
                    "e.g. 2026/1/2 13:05:00, or 13:05 (same date)\nRow-number data: a row number"
                ))
                .wrap(),
            );
            if s.error {
                ui.colored_label(
                    theme::threshold(),
                    tr!("日時を読み取れません。", "Could not read the date/time."),
                );
            }
            ui.add_space(8.0);
            let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
            let mut keep = true;
            ui.horizontal(|ui| {
                if ui.button(tr!("この範囲を表示", "Show range")).clicked() || enter {
                    s.error = !self.apply_range(s, false);
                }
                if ui
                    .button(tr!("開始へ移動（幅はそのまま）", "Center on start"))
                    .on_hover_text(tr!(
                        "今の表示幅のまま、開始の欄の日時が中央に来るように移動する",
                        "Keeps the current width and centers the start date/time"
                    ))
                    .clicked()
                {
                    s.error = !self.apply_range(s, true);
                }
                keep = !ui.button(tr!("閉じる", "Close")).clicked();
            });
            keep
        })
    }

    /// 欄の日時で表示範囲を変える。center なら開始の日時を中央にして幅は保つ。読めなければ偽
    fn apply_range(&mut self, s: &RangeDlg, center: bool) -> bool {
        let targets: Vec<usize> = match s.target {
            Some(i) if i < self.graph_count => vec![i],
            _ => (0..self.graph_count).collect(),
        };
        let mut done = Vec::new();
        for gi in targets {
            let st = self.draw_state();
            let Some((a, b)) = st.axis_range(gi) else {
                continue;
            };
            // 日時と行番号は別々に解釈する。種類が合わないグラフは変えない
            let Some(start) = parse_input_time(&s.start, a) else {
                continue;
            };
            let range = if center {
                Some((start - (b - a) / 2.0, start + (b - a) / 2.0))
            } else {
                parse_input_time(&s.end, a)
                    .filter(|&end| end > start)
                    .map(|end| (start, end))
            };
            let Some(range) = range else { continue };
            done.push((gi, range));
        }
        for &(gi, (a, b)) in &done {
            if self.sync_time {
                self.set_view_same_axis(gi, a, b);
                break;
            }
            self.graphs[gi].set_view(a, b);
        }
        !done.is_empty()
    }
}

/// 演算列の入力欄
#[derive(Default)]
pub struct DerivedDlg {
    source: usize,
    formula: String,
    name: String,
    /// 直前の追加の結果（成功なら真）
    message: Option<(bool, String)>,
}

impl Modal {
    pub fn derived_column() -> Self {
        Modal::Derived(DerivedDlg::default())
    }
}

impl App {
    pub(super) fn derived_ui(&mut self, ctx: &egui::Context, s: &mut DerivedDlg) -> bool {
        dialog(ctx, "derived_column", t_derived(), (640.0, 500.0), |ui| {
            s.source = s.source.min(self.sources.len().saturating_sub(1));
            let data = self.sources.get(s.source).and_then(|x| x.data.clone());
            egui::Grid::new("derived_rows")
                .num_columns(2)
                .show(ui, |ui| {
                    ui.label(tr!("データ", "Data"));
                    egui::ComboBox::from_id_salt("derived_source")
                        .width(ui.available_width())
                        .truncate()
                        .selected_text(source_label(&self.sources, s.source))
                        .show_ui(ui, |ui| {
                            for i in 0..self.sources.len() {
                                let name = source_label(&self.sources, i);
                                ui.selectable_value(&mut s.source, i, name);
                            }
                        });
                    ui.end_row();
                    ui.label(tr!("列を式へ", "Insert column"));
                    egui::ComboBox::from_id_salt("derived_insert")
                        .width(ui.available_width())
                        .selected_text(tr!("（選ぶと式の末尾に入る）", "(appends to the formula)"))
                        .show_ui(ui, |ui| {
                            for name in data.iter().flat_map(|d| &d.names) {
                                if ui.selectable_label(false, name).clicked() {
                                    s.formula.push_str(&format!("[{name}]"));
                                }
                            }
                        });
                    ui.end_row();
                    ui.label(tr!("式", "Formula"));
                    ui.add(
                        TextEdit::singleline(&mut s.formula).desired_width(ui.available_width()),
                    );
                    ui.end_row();
                    ui.label(tr!("列の名前", "Column name"));
                    ui.add(
                        TextEdit::singleline(&mut s.name)
                            .hint_text(tr!("空欄なら式がそのまま名前", "empty: use the formula"))
                            .desired_width(ui.available_width()),
                    );
                    ui.end_row();
                });
            ui.add_space(6.0);
            formula_guide(ui);
            result_label(ui, &s.message, theme::text());
            ui.add_space(8.0);
            let mut keep = true;
            ui.horizontal(|ui| {
                if ui.button(tr!("追加", "Add")).clicked() {
                    let formula = s.formula.trim();
                    let name = match s.name.trim() {
                        "" => formula,
                        name => name,
                    };
                    s.message = Some(match self.add_derived(s.source, name, formula) {
                        Ok(added) => (
                            true,
                            tr!(
                                format!(
                                    "列 {added} を追加しました。左の列一覧からグラフに置けます。"
                                ),
                                format!(
                                    "Added column {added}. Place it from the column list on the left."
                                )
                            ),
                        ),
                        Err(e) => (false, e),
                    });
                }
                keep = !ui.button(tr!("閉じる", "Close")).clicked();
            });
            keep
        })
    }
}

/// 演算列の式で使えるものの早見表（左に演算子、右に関数を並べる）
fn formula_guide(ui: &mut Ui) {
    let ops: [(&str, &str); 8] = [
        (tr!("[列名]", "[name]"), tr!("列の値", "column values")),
        ("+ - * /", tr!("四則（* / が先）", "arithmetic (* / first)")),
        ("a^b", tr!("べき乗（いちばん先）", "power (before all)")),
        ("( )", tr!("中を先に計算", "evaluate first")),
        ("-x", tr!("符号を反転", "negate")),
        ("1.5  1e-3", tr!("数値（指数も可）", "numbers")),
        (
            "> < >= <= == !=",
            tr!(
                "比較（成り立てば 1、違えば 0）",
                "compare (1 if true, else 0)"
            ),
        ),
        ("and  or  not(x)", tr!("かつ・または・否定", "and, or, not")),
    ];
    let funcs: [(&str, &str); 13] = [
        ("abs  sqrt", tr!("絶対値・平方根", "absolute, square root")),
        ("log10  ln  exp", tr!("対数・e の x 乗", "logs, e to the x")),
        ("diff(x)", tr!("1 秒あたりの変化量", "change per second")),
        (
            "integ(x)",
            tr!("時間で積分（秒）", "integral over time (s)"),
        ),
        ("cumsum(x)", tr!("上の行からの合計", "running sum")),
        (
            "lpf/hpf(x, Hz)",
            tr!(
                "ローパス・ハイパス（遮断周波数）",
                "low-pass, high-pass (cutoff)"
            ),
        ),
        (
            "bpf(x, lo, hi)",
            tr!("バンドパス（lo〜hi Hz を通す）", "band-pass (lo-hi Hz)"),
        ),
        (
            "movrms(x, s)",
            tr!("直前 s 秒の実効値", "RMS of the last s seconds"),
        ),
        (
            "min/max(a, b)",
            tr!("小さい方・大きい方", "smaller, larger"),
        ),
        ("clamp(x, lo, hi)", tr!("範囲に収める", "limit to a range")),
        (
            "if(c, a, b)",
            tr!("c が成り立てば a、違えば b", "a if c is true, else b"),
        ),
        (
            "fit(x, n[, s, e])",
            tr!(
                "n 次の近似（s〜e 秒だけも可）",
                "degree-n fit (optionally s-e s)"
            ),
        ),
        (
            "fitexp/log/pow(x)",
            tr!("指数・対数・累乗の近似", "exp / log / power fit"),
        ),
    ];
    egui::Frame::NONE
        .stroke(egui::Stroke::new(1.0, theme::separator()))
        .inner_margin(egui::Margin::symmetric(8, 6))
        .show(ui, |ui| {
            // 枠を窓の中身の幅にそろえる（上の入力欄と右端を合わせ、余白へはみ出さない）
            ui.set_min_width(ui.available_width());
            egui::Grid::new("derived_guide")
                .num_columns(4)
                .spacing([10.0, 2.0])
                .show(ui, |ui| {
                    for i in 0..ops.len().max(funcs.len()) {
                        for (sym, text) in [ops.get(i).copied(), funcs.get(i).copied()]
                            .into_iter()
                            .map(|x| x.unwrap_or(("", "")))
                        {
                            ui.label(egui::RichText::new(sym).strong());
                            ui.label(text);
                        }
                        ui.end_row();
                    }
                });
        });
    ui.label(tr!(
        "例: [V]*0.001+5 ／ lpf([V], 10) ／ if([温度] > 80, 1, 0)\n0 で割るなど計算できない行は値なし",
        "e.g. [V]*0.001+5, lpf([V], 10), if([temp] > 80, 1, 0)\nRows that cannot be computed have no value"
    ));
}

impl Modal {
    pub fn marks() -> Self {
        Modal::Marks
    }
}

impl App {
    pub(super) fn marks_ui(&mut self, ctx: &egui::Context) -> bool {
        dialog(ctx, "marks", t_marks(), (520.0, 320.0), |ui| {
            if self.marks.is_empty() {
                ui.label(tr!(
                    "目印はありません。グラフを指して M キーを押すと追加できます。",
                    "No marks. Point at a graph and press M to add one."
                ));
            }
            let mut jump = None;
            let mut delete = None;
            ScrollArea::vertical().max_height(240.0).show(ui, |ui| {
                egui::Grid::new("mark_rows").num_columns(5).show(ui, |ui| {
                    for (i, m) in self.marks.iter_mut().enumerate() {
                        ui.label(format!("{}", i + 1));
                        ui.label(format_timestamp_ms(m.ts));
                        // Grid の中では desired_width が効かないので、大きさを指定する
                        ui.add_sized(
                            [220.0, 20.0],
                            TextEdit::singleline(&mut m.memo).hint_text(tr!("メモ", "Note")),
                        );
                        if ui.button(tr!("移動", "Go")).clicked() {
                            jump = Some(m.ts);
                        }
                        if ui.button(tr!("削除", "Delete")).clicked() {
                            delete = Some(i);
                        }
                        ui.end_row();
                    }
                });
            });
            if let Some(ts) = jump {
                self.show_time(ts);
            }
            if let Some(i) = delete {
                self.marks.remove(i);
            }
            ui.add_space(8.0);
            let mut keep = true;
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(
                        !self.marks.is_empty(),
                        egui::Button::new(tr!("すべて削除", "Delete all")),
                    )
                    .on_hover_text(tr!(
                        "閉じてから Ctrl+Z で戻せます",
                        "Ctrl+Z after closing brings them back"
                    ))
                    .clicked()
                {
                    self.marks.clear();
                }
                keep = !ui.button(tr!("閉じる", "Close")).clicked();
            });
            keep
        })
    }

    /// ts が表示範囲の外にあるグラフは、幅を保って ts を中央にする
    fn show_time(&mut self, ts: f64) {
        for gi in 0..self.graph_count {
            let st = self.draw_state();
            let Some((a, b)) = st.axis_range(gi) else {
                continue;
            };
            let rows = st.axis_data(gi).is_some_and(|d| d.is_row_axis());
            if rows != (ts < 0.0) || (a..=b).contains(&ts) {
                continue;
            }
            let half = (b - a) / 2.0;
            self.graphs[gi].set_view(ts - half, ts + half);
        }
    }
}

/// 演算列の名前を変える窓の入力
pub struct RenameDlg {
    src: usize,
    col: usize,
    /// 真なら単位を付ける窓、偽なら名前を変える窓
    pub unit: bool,
    /// 入力（新しい名前か単位）
    name: String,
    /// 単位の窓に並べる候補（押すと入力欄に入る）
    choices: Vec<String>,
    /// 開いた最初の 1 回だけ入力欄に文字カーソルを置く
    focused: bool,
    message: Option<String>,
}

impl App {
    /// 列の名前を変える窓（unit なら単位を付ける窓）を開く
    pub(super) fn open_rename(&mut self, src: usize, col: usize, unit: bool) {
        let Some(s) = self.sources.get(src) else {
            return;
        };
        let Some(name) = s.data.as_ref().and_then(|d| d.names.get(col).cloned()) else {
            return;
        };
        let (text, choices) = if unit {
            let used = self
                .sources
                .iter()
                .flat_map(|x| x.units.iter().map(|(_, u)| u.as_str()));
            let text = s.unit(&name).unwrap_or_default().to_string();
            (text, super::state::unit_choices(&name, used))
        } else {
            (name, Vec::new())
        };
        self.modal = Some(Modal::Rename(RenameDlg {
            src,
            col,
            unit,
            name: text,
            choices,
            focused: false,
            message: None,
        }));
    }

    pub(super) fn rename_ui(&mut self, ctx: &egui::Context, s: &mut RenameDlg) -> bool {
        let title = if s.unit { t_unit() } else { t_rename() };
        let size = if s.unit {
            (300.0, 220.0)
        } else {
            (460.0, 115.0)
        };
        dialog(ctx, "rename", title, size, |ui| {
            let old = self
                .sources
                .get(s.src)
                .and_then(|x| x.data.as_ref())
                .and_then(|d| d.names.get(s.col).cloned())
                .unwrap_or_default();
            if s.unit {
                // 窓が細いので、列名と説明を分けて折り返す
                ui.add(
                    egui::Label::new(tr!(format!("{old} の単位"), format!("Unit of {old}"))).wrap(),
                );
                ui.label(tr!(
                    "（例：V、℃、m/s。空にすると外す）",
                    "(e.g. V, °C, m/s; empty to remove)"
                ));
            } else {
                ui.label(tr!(format!("今の名前：{old}"), format!("Current: {old}")));
            }
            // 単位は短いので欄も短く、名前は窓の幅いっぱい
            let edit_w = if s.unit { 120.0 } else { f32::INFINITY };
            let edit = ui.add(TextEdit::singleline(&mut s.name).desired_width(edit_w));
            if !s.focused {
                edit.request_focus();
                s.focused = true;
            }
            if !s.choices.is_empty() {
                ui.add_space(4.0);
                ui.label(tr!("候補（押すと入る）", "Suggestions (click to use)"));
                ui.horizontal_wrapped(|ui| {
                    for c in &s.choices {
                        if ui.selectable_label(s.name == *c, c).clicked() {
                            s.name.clone_from(c);
                        }
                    }
                });
            }
            if let Some(m) = &s.message {
                ui.colored_label(theme::threshold(), m);
            }
            ui.add_space(6.0);
            let mut keep = true;
            ui.horizontal(|ui| {
                let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if ui.button(tr!("変える", "Apply")).clicked() || enter {
                    let done = if s.unit {
                        self.set_unit(s.src, s.col, &s.name)
                    } else {
                        self.rename_derived(s.src, s.col, &s.name)
                    };
                    match done {
                        Ok(()) => keep = false,
                        Err(e) => s.message = Some(e),
                    }
                }
                if ui.button(tr!("やめる", "Cancel")).clicked() {
                    keep = false;
                }
            });
            keep
        })
    }
}

/// 条件で探すときに一覧へ出す件数の上限
const EVENTS_MAX: usize = 1000;

/// 条件で探す画面の入力と結果
pub struct EventsDlg {
    source: usize,
    column: usize,
    /// 真なら「より大きい」、偽なら「より小さい」
    above: bool,
    level: String,
    /// 最短の長さ（秒。行番号のデータは行）
    min_len: String,
    /// 見つけた区間と、探したときの条件の文言（目印のメモに使う）
    found: Vec<Event>,
    /// 見つけたときのソースの id とデータの版（消えた・時間ずらしや読み込み直しで変わったら一覧を空にする）
    found_key: (u64, u64),
    condition: String,
    row_axis: bool,
    message: Option<(bool, String)>,
    /// 見つけた区間をグラフに仮の帯で出す
    preview: bool,
}

impl EventsDlg {
    /// グラフに出す仮の帯（始まり, 終わり）。出さないときは None
    pub fn preview_spans(&self) -> Option<Vec<(f64, f64)>> {
        (self.preview && !self.found.is_empty())
            .then(|| self.found.iter().map(|e| (e.start, e.end)).collect())
    }
}

/// 区間 e の始まりにある目印の位置
fn mark_at(marks: &[Mark], e: &Event) -> Option<usize> {
    marks.iter().position(|m| (m.ts - e.start).abs() < 0.5)
}

impl App {
    /// 条件で探す窓を開く（メイン画面を操作したまま使える）。
    /// グラフ gi（None なら選んでいるグラフ）の列としきい値を、初めから入れておく
    pub(super) fn open_events(&mut self, gi: Option<usize>) {
        if !self.check_can_manage() {
            return;
        }
        let gi = gi
            .filter(|&g| g < self.graph_count)
            .or_else(|| self.selected_graphs().first().copied());
        let g = gi.map(|g| &self.graphs[g]);
        let mut s = EventsDlg {
            source: g.and_then(|g| g.src).unwrap_or(0),
            column: g.and_then(|g| g.col).unwrap_or(0),
            above: true,
            level: String::new(),
            min_len: "0".into(),
            found: Vec::new(),
            found_key: (0, 0),
            condition: String::new(),
            row_axis: false,
            message: None,
            preview: true,
        };
        if let Some(g) = g {
            let (up, lo) = (g.th_upper_text.trim(), g.th_lower_text.trim());
            if up.parse::<f64>().is_ok() {
                s.level = up.into();
            } else if lo.parse::<f64>().is_ok() {
                s.above = false;
                s.level = lo.into();
            }
        }
        self.events = Some(s);
    }

    pub(super) fn events_ui(&mut self, ctx: &egui::Context, s: &mut EventsDlg) -> bool {
        // 探した元のデータが無くなった・変わった（データクリア・時間ずらし・読み込み直し）ら、一覧と帯を消す
        if !s.found.is_empty() && !self.sources.iter().any(|x| (x.id, x.rev) == s.found_key) {
            s.found.clear();
            s.message = None;
        }
        dialog(ctx, "events", t_events(), (450.0, 430.0), |ui| {
            s.source = s.source.min(self.sources.len().saturating_sub(1));
            let data = self.sources.get(s.source).and_then(|x| x.data.clone());
            let names: &[String] = data.as_ref().map_or(&[], |d| &d.names);
            s.column = s.column.min(names.len().saturating_sub(1));
            let unit = if data.as_ref().is_some_and(|d| d.is_row_axis()) {
                tr!("行", "rows")
            } else {
                tr!("秒", "s")
            };
            egui::Grid::new("event_inputs")
                .num_columns(2)
                .show(ui, |ui| {
                    ui.label(tr!("データ", "Data"));
                    egui::ComboBox::from_id_salt("event_source")
                        .width(ui.available_width())
                        .truncate()
                        .selected_text(source_label(&self.sources, s.source))
                        .show_ui(ui, |ui| {
                            for i in 0..self.sources.len() {
                                let name = source_label(&self.sources, i);
                                ui.selectable_value(&mut s.source, i, name);
                            }
                        });
                    ui.end_row();
                    ui.label(tr!("列", "Column"));
                    egui::ComboBox::from_id_salt("event_column")
                        .width(ui.available_width())
                        .truncate()
                        .selected_text(names.get(s.column).map_or("", String::as_str))
                        .show_ui(ui, |ui| {
                            for (i, name) in names.iter().enumerate() {
                                ui.selectable_value(&mut s.column, i, name);
                            }
                        });
                    ui.end_row();
                    ui.label(tr!("条件", "Condition"));
                    ui.horizontal(|ui| {
                        ui.add(
                            TextEdit::singleline(&mut s.level)
                                .hint_text(tr!("値", "value"))
                                .desired_width(100.0),
                        );
                        ui.radio_value(&mut s.above, true, tr!("より大きい", "or above (>)"));
                        ui.radio_value(&mut s.above, false, tr!("より小さい", "or below (<)"));
                    });
                    ui.end_row();
                    ui.label(tr!("最短の長さ", "Shortest"));
                    ui.horizontal(|ui| {
                        ui.add(TextEdit::singleline(&mut s.min_len).desired_width(100.0));
                        ui.label(tr!(
                            format!("{unit}（これより短い区間は除く）"),
                            format!("{unit} (shorter ones are left out)")
                        ));
                    });
                    ui.end_row();
                });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if ui.button(tr!("探す", "Find")).clicked() {
                    self.find_events(s, data.as_deref());
                    if let Some(x) = self.sources.get(s.source) {
                        s.found_key = (x.id, x.rev);
                    }
                }
                ui.checkbox(
                    &mut s.preview,
                    tr!(
                        "見つけた区間をグラフに帯で出す",
                        "Show found ranges on graphs"
                    ),
                );
            });
            result_label(ui, &s.message, theme::text());
            let mut jump = None;
            let mut toggle = None;
            let peak_label = if s.above {
                tr!("最大値", "Max")
            } else {
                tr!("最小値", "Min")
            };
            egui::Frame::NONE
                .stroke(egui::Stroke::new(1.0, theme::separator()))
                .inner_margin(egui::Margin::symmetric(6, 4))
                .show(ui, |ui| {
                    // 長い区間や桁の多い値で行が窓より広くなっても、右端のボタンへ届くよう横にも動かせる
                    ScrollArea::both()
                        .max_height(220.0)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            egui::Grid::new("event_rows")
                                .num_columns(6)
                                .striped(true)
                                .show(ui, |ui| {
                                    ui.strong("#");
                                    ui.strong(tr!("始まり", "Start"));
                                    ui.strong(tr!("長さ", "Length"));
                                    ui.strong(peak_label);
                                    ui.label("");
                                    ui.label("");
                                    ui.end_row();
                                    for (i, e) in s.found.iter().enumerate() {
                                        ui.label(format!("{}", i + 1));
                                        ui.label(format_timestamp_ms(e.start));
                                        ui.label(length_text(e.end - e.start, s.row_axis));
                                        ui.label(format!("{:.6}", e.peak));
                                        if ui.button(tr!("移動", "Go")).clicked() {
                                            jump = Some(e.start);
                                        }
                                        let label = if mark_at(&self.marks, e).is_some() {
                                            tr!("目印を外す", "Unmark")
                                        } else {
                                            tr!("目印にする", "Mark")
                                        };
                                        if ui.button(label).clicked() {
                                            toggle = Some(i);
                                        }
                                        ui.end_row();
                                    }
                                });
                        });
                });
            if let Some(ts) = jump {
                self.show_time(ts);
            }
            if let Some(e) = toggle.and_then(|i| s.found.get(i)) {
                match mark_at(&self.marks, e) {
                    Some(m) => {
                        self.marks.remove(m);
                    }
                    None => {
                        add_mark(&mut self.marks, e.start, s.condition.clone());
                    }
                }
            }
            ui.add_space(8.0);
            let mut keep = true;
            ui.horizontal(|ui| {
                let any = !s.found.is_empty();
                if ui
                    .add_enabled(any, egui::Button::new(tr!("すべて目印にする", "Mark all")))
                    .clicked()
                {
                    let mut n = 0;
                    for e in &s.found {
                        if mark_at(&self.marks, e).is_none() {
                            add_mark(&mut self.marks, e.start, s.condition.clone());
                            n += 1;
                        }
                    }
                    s.message = Some((
                        true,
                        tr!(
                            format!("{n} 件を目印にしました（Ctrl+Z で戻せます）。"),
                            format!("Marked {n} event(s) (Ctrl+Z undoes)."),
                        ),
                    ));
                }
                if ui
                    .add_enabled(any, egui::Button::new(tr!("すべて外す", "Unmark all")))
                    .clicked()
                {
                    let before = self.marks.len();
                    for e in &s.found {
                        if let Some(m) = mark_at(&self.marks, e) {
                            self.marks.remove(m);
                        }
                    }
                    let n = before - self.marks.len();
                    s.message = Some((
                        true,
                        tr!(
                            format!("{n} 件の目印を外しました。"),
                            format!("Removed {n} mark(s).")
                        ),
                    ));
                }
                keep = !ui.button(tr!("閉じる", "Close")).clicked();
            });
            keep
        })
    }

    /// 入力どおりに探し、結果を s へ入れる
    fn find_events(&self, s: &mut EventsDlg, data: Option<&hayanami::core::data::LogData>) {
        s.found.clear();
        let Some(d) = data else {
            s.message = Some((false, tr!("データがありません。", "No data.").into()));
            return;
        };
        let Some(vals) = d.cols.get(s.column) else {
            return;
        };
        let Ok(level) = s.level.trim().parse::<f64>() else {
            s.message = Some((
                false,
                tr!(
                    "値を数値で入れてください。",
                    "Enter a number for the value."
                )
                .into(),
            ));
            return;
        };
        let min_len = match s.min_len.trim() {
            "" => 0.0,
            t => match t.parse::<f64>() {
                Ok(v) if v >= 0.0 => v * 1000.0,
                _ => {
                    s.message = Some((
                        false,
                        tr!(
                            "最短の長さは 0 以上の数値で入れてください。",
                            "Enter 0 or more for the shortest length."
                        )
                        .into(),
                    ));
                    return;
                }
            },
        };
        s.row_axis = d.is_row_axis();
        s.found = find_events(&d.ts, vals, s.above, level, min_len, EVENTS_MAX);
        let op = if s.above { ">" } else { "<" };
        s.condition = format!("{} {op} {}", d.names[s.column], s.level.trim());
        let n = s.found.len();
        s.message = Some((
            true,
            if n >= EVENTS_MAX {
                tr!(
                    format!("{n} 件見つかりました（多いので先頭の {EVENTS_MAX} 件まで）。"),
                    format!("Found {n} events (only the first {EVENTS_MAX})."),
                )
            } else {
                tr!(
                    format!("{n} 件見つかりました。"),
                    format!("Found {n} event(s).")
                )
            },
        ));
    }
}
