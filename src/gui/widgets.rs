//! 共通の部品（ソースコンボ・絞り込み付き列コンボ）

use super::state::{Source, source_label};
use egui::{ComboBox, PopupCloseBehavior, Response, ScrollArea, TextEdit, Ui};
use hayanami::tr;

/// ソースの選択コンボ（先頭は「(未選択)」）。選択が変わったら戻り値の changed() が true
pub fn source_combo(
    ui: &mut Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    width: f32,
    sources: &[Source],
    sel: &mut Option<usize>,
) -> Response {
    let text = match sel.filter(|&i| i < sources.len()) {
        Some(i) => source_label(sources, i),
        None => tr!("(未選択)", "(none)").to_string(),
    };
    let before = *sel;
    let mut resp = ComboBox::from_id_salt(id)
        .width(width)
        .selected_text(text)
        .truncate()
        .show_ui(ui, |ui| {
            ui.set_min_width(width.max(200.0));
            ui.selectable_value(sel, None, tr!("(未選択)", "(none)"));
            for i in 0..sources.len() {
                ui.selectable_value(sel, Some(i), source_label(sources, i));
            }
        })
        .response;
    if *sel != before {
        resp.mark_changed();
    }
    resp
}

/// 列の選択コンボ。開いたときに先頭の入力欄で列名を絞り込める。
/// 選択が変わったら戻り値の changed() が true
pub fn column_combo(
    ui: &mut Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    width: f32,
    names: Option<&[String]>,
    sel: &mut Option<usize>,
) -> Response {
    let id = ui.make_persistent_id(id);
    let text = match (names, *sel) {
        (Some(n), Some(c)) if c < n.len() => n[c].clone(),
        _ => tr!("(未選択)", "(none)").to_string(),
    };
    let before = *sel;
    let filter_id = id.with("filter");
    let opened_id = id.with("opened");
    let resp = ComboBox::from_id_salt(id)
        .width(width)
        .selected_text(text)
        .truncate()
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .show_ui(ui, |ui| {
            ui.set_min_width(width.max(220.0));
            let mut filter: String = ui.data_mut(|d| d.get_temp(filter_id).unwrap_or_default());
            let edit = ui.add(
                TextEdit::singleline(&mut filter)
                    .hint_text(tr!("入力で絞り込み", "Type to filter"))
                    .desired_width(f32::INFINITY),
            );
            // 開いた直後は入力欄にフォーカスを移す
            let first = !ui.data(|d| d.get_temp::<bool>(opened_id).unwrap_or(false));
            if first {
                edit.request_focus();
                ui.data_mut(|d| d.insert_temp(opened_id, true));
            }
            ui.data_mut(|d| d.insert_temp(filter_id, filter.clone()));
            let lower = filter.to_ascii_lowercase();
            ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                if lower.is_empty()
                    && ui
                        .selectable_label(sel.is_none(), tr!("(未選択)", "(none)"))
                        .clicked()
                {
                    *sel = None;
                    ui.close();
                }
                if let Some(names) = names {
                    for (i, n) in names.iter().enumerate() {
                        if !lower.is_empty() && !n.to_ascii_lowercase().contains(&lower) {
                            continue;
                        }
                        if ui.selectable_label(*sel == Some(i), n).clicked() {
                            *sel = Some(i);
                            ui.close();
                        }
                    }
                }
            });
        });
    if resp.inner.is_none() {
        // 閉じている間は絞り込みを解除
        ui.data_mut(|d| {
            d.remove::<String>(filter_id);
            d.remove::<bool>(opened_id);
        });
    }
    let mut resp = resp.response;
    if *sel != before {
        resp.mark_changed();
    }
    resp
}
