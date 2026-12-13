//! 追加の道具のダイアログ（時間ずらし）

use super::app::App;
use super::dialogs::{Modal, dialog_builder};
use super::state::{Source, source_label};
use super::theme;
use egui::{ScrollArea, TextEdit, Ui, ViewportId};
use hayanami::tr;

pub fn t_shift() -> &'static str {
    tr!("時間ずらし", "Time Offset")
}

/// ダイアログを 1 枚出す。閉じるボタン（×）か Esc で false
fn dialog(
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
            });
    });
    open
}

/// 時間ずらしの入力欄（ソースごと。単位は秒、行番号のデータは行）
pub struct ShiftDlg {
    rows: Vec<(u64, String)>,
}

/// 秒（行）の欄の表示
fn offset_text(ms: f64) -> String {
    let s = format!("{:.3}", ms / 1000.0);
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

impl Modal {
    pub fn time_shift(sources: &[Source]) -> Self {
        Modal::Shift(ShiftDlg {
            rows: sources
                .iter()
                .map(|s| (s.id, offset_text(s.offset_ms)))
                .collect(),
        })
    }
}

impl App {
    pub(super) fn shift_ui(&mut self, ctx: &egui::Context, s: &mut ShiftDlg) -> bool {
        dialog(ctx, "time_shift", t_shift(), (460.0, 330.0), |ui| {
            ui.label(tr!(
                "ずらす量（秒。＋で後ろへ。行番号のデータは行数）",
                "Offset (seconds, + moves later; rows for row-number data)"
            ));
            ScrollArea::vertical().max_height(190.0).show(ui, |ui| {
                egui::Grid::new("shift_rows").num_columns(2).show(ui, |ui| {
                    for (id, text) in &mut s.rows {
                        let Some(i) = self.sources.iter().position(|x| x.id == *id) else {
                            continue;
                        };
                        ui.add_sized(
                            [320.0, 20.0],
                            egui::Label::new(source_label(&self.sources, i)).truncate(),
                        );
                        ui.add(TextEdit::singleline(text).desired_width(90.0));
                        ui.end_row();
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
            ui.add_space(4.0);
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
