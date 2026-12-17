//! 左パネル

use super::app::{App, CaptureAction};
use super::dialogs::Modal;
use super::state::{
    GRID_AUTO, GRID_LINES_MAX, GRID_LINES_MIN, MAX_GRAPHS, OverlayMode, grid_auto_label,
    source_label,
};
use super::subwin::{CaptureTarget, SubKind};
use super::theme;
use super::widgets::{column_combo, source_combo};
use egui::{
    Align2, Button, Checkbox, ComboBox, Rect, Response, Sense, TextEdit, Ui, UiBuilder, pos2, vec2,
};
use hayanami::core::export::ExportScope;
use hayanami::core::text::strtod_prefix;
use hayanami::tr;

/// 左パネルの幅
pub const LEFT_PANEL_W: f32 = 476.0;

/// 閉じたときの細い操作列の幅
pub const COMPACT_PANEL_W: f32 = 60.0;

const BTN_H: f32 = 24.0;
const LBL_H: f32 = 16.0;

/// 指定の矩形の中に部品を置く
fn place<R>(ui: &mut Ui, r: Rect, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.scope_builder(UiBuilder::new().max_rect(r), add).inner
}

/// マウスを乗せたときの説明を付ける（使えない状態の部品にも出す）
fn hint(resp: Response, text: &str) -> Response {
    resp.on_hover_text(text).on_disabled_hover_text(text)
}

/// hint と同じ。説明の文字は、出すときだけ組み立てる
fn hint_with(resp: Response, text: impl Fn() -> String) -> Response {
    let show = |ui: &mut Ui| {
        ui.set_max_width(ui.spacing().tooltip_width);
        ui.label(text());
    };
    resp.on_hover_ui(show).on_disabled_hover_ui(show)
}

/// 見出しラベル（tip はマウスを乗せたときの説明）
fn label(ui: &mut Ui, r: Rect, text: &str, align: Align2, tip: &str) {
    hint(
        ui.interact(r, ui.scope_id().with(("label", text)), Sense::hover()),
        tip,
    );
    let p = ui.painter();
    let x = match align.x() {
        egui::Align::Min => r.left(),
        egui::Align::Center => r.center().x,
        egui::Align::Max => r.right(),
    };
    p.text(
        pos2(x, r.center().y),
        Align2([align.x(), egui::Align::Center]),
        text,
        super::graph::ui_font(),
        super::theme::text(),
    );
}

fn button(ui: &mut Ui, r: Rect, text: &str, tip: &str) -> bool {
    hint(ui.put(r, Button::new(text).min_size(r.size())), tip).clicked()
}

impl App {
    pub fn left_panel(&mut self, ui: &mut Ui) {
        let o = ui.max_rect().min;
        ui.painter()
            .rect_filled(ui.max_rect(), 0.0, theme::btnface());
        let at = |x: f32, y: f32, w: f32, h: f32| Rect::from_min_size(o + vec2(x, y), vec2(w, h));
        let bx = 8.0;
        let bw = LEFT_PANEL_W - 16.0;
        let mut y = 8.0;

        // グラフ数
        let mut count = self.graph_count;
        let toggle_w = 30.0;
        let combo_w = bw + 2.0 - toggle_w - 4.0;
        if button(
            ui,
            at(bx + combo_w + 4.0, y, toggle_w, BTN_H),
            "◀",
            tr!(
                "操作パネルを閉じてグラフを広く表示（Ctrl+B）",
                "Close the side panel to widen the graphs (Ctrl+B)"
            ),
        ) {
            self.panel_open = false;
        }
        place(ui, at(bx, y, combo_w, BTN_H), |ui| {
            let resp = ComboBox::from_id_salt("graph_count")
                .width(combo_w)
                .selected_text(tr!(
                    format!("グラフ数: {count}"),
                    format!("Graphs: {count}")
                ))
                .show_ui(ui, |ui| {
                    for n in 1..=MAX_GRAPHS {
                        ui.selectable_value(
                            &mut count,
                            n,
                            tr!(format!("グラフ数: {n}"), format!("Graphs: {n}")),
                        );
                    }
                });
            hint(
                resp.response,
                tr!(
                    "縦に並べて表示するグラフの数（1〜10）",
                    "Number of graphs stacked vertically (1-10)"
                ),
            );
        });
        self.graph_count = count;
        y += BTN_H + 10.0;

        // 列の位置
        let gap = 4.0;
        let (vis_w, chk_w, out_w, cgap) = (18.0, 18.0, 18.0, 2.0);
        let vis_x = bx;
        let chk_x = vis_x + vis_w + cgap;
        let out_x = chk_x + chk_w + cgap;
        let src_x = out_x + out_w + cgap;
        let (th_w, th_gap, ma_w, ym_w, ygap) = (40.0, 3.0, 40.0, 38.0, 3.0);
        let row_hw = ((bw
            - vis_w
            - chk_w
            - out_w
            - cgap * 3.0
            - gap
            - th_gap * 3.0
            - th_w * 2.0
            - ma_w
            - ygap * 2.0
            - ym_w * 2.0)
            / 2.0)
            .trunc();
        let row_dx = src_x + row_hw + gap;
        let th_x = row_dx + row_hw + th_gap;
        let th_lo_x = th_x + th_w + th_gap;
        let ma_x = th_lo_x + th_w + th_gap;
        let ymax_x = ma_x + ma_w + ygap;
        let ymin_x = ymax_x + ym_w + ygap;

        let tip_vis = tr!(
            "表示：チェックを外すと、そのグラフを隠す",
            "Show: uncheck to hide this graph"
        );
        let tip_overlay = tr!(
            "重ねる：このグラフの線をグラフ1の中に重ねて表示する",
            "Overlay: draw this graph's line inside Graph 1"
        );
        let tip_base_vis = tr!(
            "グラフ1は土台（重ね先と差分を描く場所）なので常に表示。\n\
                                隠すときは、グラフ左上のつまみで下へ移す",
            "Graph 1 is the base (overlays and differences are drawn on it), so it is always shown.\nTo hide it, move it down with the handle at its top left."
        );
        let tip_base_overlay = tr!(
            "グラフ1は重ね先の土台なので、ほかへは重ねられない。\n\
                                    重ねるときは、グラフ左上のつまみで下へ移す",
            "Graph 1 is the overlay base, so it cannot be overlaid onto another.\nTo overlay it, move it down with the handle at its top left."
        );
        let tip_outlier = tr!(
            "外れ値検知：平均から「倍率 × 標準偏差」より離れた区間を赤くする。\n\
                               チェック中は、しきい値の入力は使わない",
            "Outlier detection: marks in red where values are more than (factor x standard deviation) from the mean.\nThreshold fields are ignored while checked."
        );
        let tip_source = tr!(
            "このグラフに表示する、読み込んだファイル",
            "Loaded file shown in this graph"
        );
        let tip_column = tr!(
            "このグラフに表示する列（開くと名前で絞り込める）",
            "Column shown in this graph (open and type to filter by name)"
        );
        let tip_th_upper = tr!(
            "しきい値の上限：これを超えた区間を赤くする（空欄で解除）",
            "Upper threshold: ranges above it turn red (empty to disable)"
        );
        let tip_th_lower = tr!(
            "しきい値の下限：これを下回った区間を赤くする（空欄で解除）",
            "Lower threshold: ranges below it turn red (empty to disable)"
        );
        let tip_movavg = tr!(
            "移動平均の区間数（2以上の整数）。平均の線を重ねて描く（空欄で解除）",
            "Moving average window (integer, 2 or more). Draws the average line (empty to disable)"
        );
        let tip_y_max = tr!(
            "Y軸の上端の値（空欄は自動）",
            "Top of the Y axis (empty = auto)"
        );
        let tip_y_min = tr!(
            "Y軸の下端の値（空欄は自動）",
            "Bottom of the Y axis (empty = auto)"
        );
        label(
            ui,
            at(vis_x, y, vis_w, LBL_H),
            tr!("表", "On"),
            Align2::LEFT_CENTER,
            tip_vis,
        );
        label(
            ui,
            at(chk_x, y, chk_w, LBL_H),
            tr!("重", "Ov"),
            Align2::LEFT_CENTER,
            tip_overlay,
        );
        label(
            ui,
            at(out_x, y, out_w, LBL_H),
            tr!("外", "Out"),
            Align2::LEFT_CENTER,
            tip_outlier,
        );
        label(
            ui,
            at(src_x, y, row_hw, LBL_H),
            tr!("ソース", "Source"),
            Align2::CENTER_CENTER,
            tip_source,
        );
        label(
            ui,
            at(row_dx, y, row_hw, LBL_H),
            tr!("データ", "Data"),
            Align2::CENTER_CENTER,
            tip_column,
        );
        label(
            ui,
            at(th_x, y, th_w * 2.0 + th_gap, LBL_H),
            tr!("しきい値(上下)", "Limit (hi/lo)"),
            Align2::CENTER_CENTER,
            tr!(
                "しきい値（左が上限、右が下限）：超えた区間を赤くする",
                "Thresholds (upper on the left, lower on the right): exceeding ranges turn red"
            ),
        );
        label(
            ui,
            at(ma_x, y, ma_w, LBL_H),
            tr!("移動平均", "Mov.avg"),
            Align2::CENTER_CENTER,
            tip_movavg,
        );
        label(
            ui,
            at(ymax_x, y, ym_w * 2.0 + ygap, LBL_H),
            tr!("Y範囲(上下)", "Y range (hi/lo)"),
            Align2::CENTER_CENTER,
            tr!(
                "Y軸の範囲（左が最大値、右が最小値）。空欄の側は自動",
                "Y axis range (max on the left, min on the right). Empty side is automatic"
            ),
        );
        y += LBL_H + 2.0;

        for gi in 0..self.graph_count {
            let sources = &self.sources;
            let g = &mut self.graphs[gi];
            if gi > 0 {
                let resp = ui.put(
                    at(vis_x, y, vis_w, BTN_H),
                    Checkbox::without_text(&mut g.visible),
                );
                hint(resp, tip_vis);
                let was_overlay = g.overlay;
                let resp = ui.put(
                    at(chk_x, y, chk_w, BTN_H),
                    Checkbox::without_text(&mut g.overlay),
                );
                hint(resp, tip_overlay);
                if g.overlay && !was_overlay {
                    // 「重」を入れたときの重ね先はグラフ 1
                    g.overlay_to = 0;
                } else if !g.overlay && was_overlay && !g.visible {
                    // 合体したグラフの「重」を外すと、元の行が戻る
                    g.visible = true;
                }
            } else {
                // グラフ 1 は固定。押せないことが分かるよう、灰色の欄と理由を出す
                for (x, w, mut on, tip) in [
                    (vis_x, vis_w, true, tip_base_vis),
                    (chk_x, chk_w, false, tip_base_overlay),
                ] {
                    let resp = ui
                        .add_enabled_ui(false, |ui| {
                            ui.put(at(x, y, w, BTN_H), Checkbox::without_text(&mut on))
                        })
                        .inner;
                    hint(resp, tip);
                }
            }
            let resp = ui.put(
                at(out_x, y, out_w, BTN_H),
                Checkbox::without_text(&mut g.outlier),
            );
            hint(resp, tip_outlier);
            let mut src = g.src;
            // 欄が狭く名前が切れるので、説明には選んでいる名前の全体も出す
            let src_changed = place(ui, at(src_x, y, row_hw, BTN_H), |ui| {
                let resp = source_combo(ui, ("src", gi), row_hw - 8.0, sources, &mut src);
                let changed = resp.changed();
                match src.filter(|&i| i < sources.len()) {
                    Some(i) => hint_with(resp, || {
                        format!("{tip_source}\n{}", source_label(sources, i))
                    }),
                    None => hint(resp, tip_source),
                };
                changed
            });
            if src_changed {
                g.src = src;
                (g.col, g.x_col) = (None, None);
                if let Some(d) = src
                    .and_then(|s| sources.get(s))
                    .and_then(|s| s.data.as_ref())
                {
                    g.drop_view_outside(d);
                }
            }
            // ソースを選び直した後の列名を出す
            let names = g
                .src
                .and_then(|s| sources.get(s))
                .and_then(|s| s.data.as_ref())
                .map(|d| d.names.as_slice());
            place(ui, at(row_dx, y, row_hw, BTN_H), |ui| {
                let resp = column_combo(ui, ("col", gi), row_hw - 8.0, names, &mut g.col);
                match g.col.and_then(|c| names?.get(c)) {
                    Some(name) => hint_with(resp, || format!("{tip_column}\n{name}")),
                    None => hint(resp, tip_column),
                };
            });
            let enabled = !g.outlier;
            for (x, w, text, placeholder, en, tip) in [
                (
                    th_x,
                    th_w,
                    &mut g.th_upper_text,
                    tr!("上限", "Upper"),
                    enabled,
                    tip_th_upper,
                ),
                (
                    th_lo_x,
                    th_w,
                    &mut g.th_lower_text,
                    tr!("下限", "Lower"),
                    enabled,
                    tip_th_lower,
                ),
                (ma_x, ma_w, &mut g.movavg_text, "", true, tip_movavg),
                (
                    ymax_x,
                    ym_w,
                    &mut g.ymax_text,
                    tr!("最大", "Max"),
                    true,
                    tip_y_max,
                ),
                (
                    ymin_x,
                    ym_w,
                    &mut g.ymin_text,
                    tr!("最小", "Min"),
                    true,
                    tip_y_min,
                ),
            ] {
                let r = at(x, y, w, BTN_H);
                place(ui, r, |ui| {
                    let resp = ui.add_enabled(
                        en,
                        TextEdit::singleline(text)
                            .hint_text(placeholder)
                            .margin(egui::Margin::symmetric(2, 2))
                            .desired_width(w - 4.0),
                    );
                    hint(resp, tip)
                });
            }
            y += BTN_H + 4.0;
        }
        y += 8.0;

        // 同期のチェック（日時同期中は他を、時間スケール同期中は横軸ズーム同期を使えなくする）
        {
            let sync_gap = 4.0;
            let area = bw - sync_gap * 3.0;
            // 4 つの幅の比は全言語共通。長いほうの英語の文字が折り返さない値にする
            let (r1, r2, r3, total) = (5.0, 6.0, 4.5, 21.5);
            let w1 = (area * r1 / total).trunc();
            let w2 = (area * r2 / total).trunc();
            let w3 = (area * r3 / total).trunc();
            let w4 = area - w1 - w2 - w3;
            let x1 = bx;
            let x2 = x1 + w1 + sync_gap;
            let x3 = x2 + w2 + sync_gap;
            let x4 = x3 + w3 + sync_gap;
            let (t, ts) = (self.sync_time, self.sync_timescale);
            place(ui, at(x1, y, w1, BTN_H), |ui| {
                let resp = ui.add_enabled(
                    !t && !ts,
                    Checkbox::new(&mut self.sync_scale, tr!("横軸ズーム同期", "Sync zoom")),
                );
                hint(
                    resp,
                    tr!(
                        "1つのグラフを拡大・縮小すると、全グラフが同じ倍率で連動する\n\
                     （時間スケール同期・日時同期の間は使えない）",
                        "Zooming one graph zooms all graphs by the same ratio\n(unavailable while time scale sync or date/time sync is on)"
                    ),
                )
            });
            let ts_resp = place(ui, at(x2, y, w2, BTN_H), |ui| {
                let resp = ui.add_enabled(
                    !t,
                    Checkbox::new(
                        &mut self.sync_timescale,
                        tr!("時間スケール同期", "Sync time scale"),
                    ),
                );
                hint(
                    resp,
                    tr!(
                        "全グラフの表示幅（1目盛りの時間）をそろえる。中心の時刻はそのまま\n\
                     （日時同期の間は使えない）",
                        "Matches the time per grid division of all graphs. Each center time is kept\n(unavailable while date/time sync is on)"
                    ),
                )
            });
            place(ui, at(x3, y, w3, BTN_H), |ui| {
                let resp = ui.add_enabled(
                    !t,
                    Checkbox::new(&mut self.sync_pan, tr!("パン同期", "Sync pan")),
                );
                hint(
                    resp,
                    tr!(
                        "1つのグラフを左右に動かすと、全グラフが同じ量だけ動く\n\
                     （日時同期の間は使えない）",
                        "Panning one graph moves all graphs by the same amount\n(unavailable while date/time sync is on)"
                    ),
                )
            });
            let t_resp = place(ui, at(x4, y, w4, BTN_H), |ui| {
                let resp = ui.add(Checkbox::new(
                    &mut self.sync_time,
                    tr!("日時同期", "Sync date/time"),
                ));
                hint(
                    resp,
                    tr!(
                        "全グラフを同じ日時の範囲にそろえて表示する",
                        "Shows the same date/time range in all graphs"
                    ),
                )
            });
            if t_resp.clicked() && self.sync_time {
                self.sync_all_to_top();
            }
            if ts_resp.clicked() && self.sync_timescale {
                self.sync_all_scale_to_top();
            }
        }
        y += BTN_H + 10.0;

        // 重ね表示スケール・X軸目盛・Y軸目盛
        {
            let ov_gap = 4.0;
            let area = bw - ov_gap * 2.0;
            let ov_w = (area * 45.0 / 100.0).trunc();
            let gx_w = (area * 275.0 / 1000.0).trunc();
            let gy_w = area - ov_w - gx_w;
            let tip_overlay_scale = tr!(
                "「重」で重ねた線の縦軸の決め方\n\
                絶対値統一：グラフ1と同じ目盛り\n\
                実数値共有：重ねた線の目盛りを右側に表示\n\
                正規化：各線を0〜100%にして形を比べる",
                "Y axis used by lines overlaid with Ov\nSingle axis: same scale as Graph 1\nRight axis: shows the overlaid line's scale on the right\nNormalized: scales each line to 0-100% to compare shapes"
            );
            let tip_grid_x = tr!(
                "縦の点線の本数。「自動」はグラフの幅に合わせ、きりのいい時刻に引く\n（X軸の表示形式が自動のときは、数字を選ぶと上限になる）",
                "Number of vertical grid lines. Auto fits the graph width and uses round times\n(with the automatic X axis format, a number becomes the upper limit)"
            );
            let tip_grid_y = tr!(
                "横の点線の本数。「自動」はグラフの高さに合わせ、きりのいい値に引く",
                "Number of horizontal grid lines. Auto fits the graph height and uses round values"
            );
            let ov_x = bx;
            let gx_x = ov_x + ov_w + ov_gap;
            let gy_x = gx_x + gx_w + ov_gap;
            label(
                ui,
                at(ov_x, y, ov_w, LBL_H),
                tr!("重ね表示スケール", "Overlay scale"),
                Align2::LEFT_CENTER,
                tip_overlay_scale,
            );
            label(
                ui,
                at(gx_x, y, gx_w, LBL_H),
                tr!("X軸目盛", "X grid"),
                Align2::CENTER_CENTER,
                tip_grid_x,
            );
            label(
                ui,
                at(gy_x, y, gy_w, LBL_H),
                tr!("Y軸目盛", "Y grid"),
                Align2::CENTER_CENTER,
                tip_grid_y,
            );
            y += LBL_H + 2.0;
            // 値はグラフごとに持つ。この欄は全グラフへ同じ値を入れる（新GUI の段階 3 で選んだグラフ用にする）
            let mut mode = self.graphs[0].overlay_mode;
            let mut grid_x = self.graphs[0].grid_x;
            let mut grid_y = self.graphs[0].grid_y;
            place(ui, at(ov_x, y, ov_w, BTN_H), |ui| {
                let resp = ComboBox::from_id_salt("overlay_mode")
                    .width(ov_w - 8.0)
                    .selected_text(mode.label())
                    .truncate()
                    .show_ui(ui, |ui| {
                        for m in OverlayMode::ALL {
                            ui.selectable_value(&mut mode, m, m.label());
                        }
                    });
                hint(resp.response, tip_overlay_scale);
            });
            for (x, w, val, id, tip) in [
                (gx_x, gx_w, &mut grid_x, "grid_x", tip_grid_x),
                (gy_x, gy_w + 2.0, &mut grid_y, "grid_y", tip_grid_y),
            ] {
                place(ui, at(x, y, w, BTN_H), |ui| {
                    let resp = ComboBox::from_id_salt(id)
                        .width(w - 8.0)
                        .selected_text(if *val == GRID_AUTO {
                            grid_auto_label().to_string()
                        } else {
                            val.to_string()
                        })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(val, GRID_AUTO, grid_auto_label());
                            for n in GRID_LINES_MIN..=GRID_LINES_MAX {
                                ui.selectable_value(val, n, n.to_string());
                            }
                        });
                    hint(resp.response, tip);
                });
            }
            let g0 = &self.graphs[0];
            if (g0.overlay_mode, g0.grid_x, g0.grid_y) != (mode, grid_x, grid_y) {
                for g in &mut self.graphs {
                    (g.overlay_mode, g.grid_x, g.grid_y) = (mode, grid_x, grid_y);
                }
            }
            y += BTN_H + 12.0;
        }

        // ボタン（3 列）
        let col3_gap = 4.0;
        let col3_w = ((bw - col3_gap * 2.0) / 3.0).trunc();
        let col3_w3 = bw - col3_gap * 2.0 - col3_w * 2.0;
        let c1 = bx;
        let c2 = c1 + col3_w + col3_gap;
        let c3 = c2 + col3_w + col3_gap;
        // 上段はデータの操作（2 列）、下段は見た目の操作（3 列）
        let half_w = ((bw - col3_gap) / 2.0).trunc();
        if button(
            ui,
            at(bx, y, half_w, BTN_H),
            tr!("データ整理", "Data Management"),
            tr!(
                "読み込んだデータの一覧から、結合や削除をする",
                "Merge or delete loaded data from a list"
            ),
        ) && self.check_can_manage()
        {
            self.modal = Some(Modal::data_manage());
        }
        let clear_x = bx + half_w + col3_gap;
        if button(
            ui,
            at(clear_x, y, bw - half_w - col3_gap, BTN_H),
            tr!("データクリア", "Clear Data"),
            tr!(
                "読み込んだデータをすべて消して、最初の状態に戻す",
                "Clears all loaded data and returns to the initial state"
            ),
        ) {
            self.clear_data();
        }
        y += BTN_H + 4.0;
        if button(
            ui,
            at(c1, y, col3_w, BTN_H),
            tr!("表示設定", "Display Settings"),
            tr!(
                "グラフの色、時刻の書式、テーマなどを変える",
                "Change graph colors, time format, theme and more"
            ),
        ) {
            self.modal = Some(Modal::display_settings(&self.settings));
        }
        if button(
            ui,
            at(c2, y, col3_w, BTN_H),
            tr!("スケールリセット", "Reset Scale"),
            tr!(
                "拡大や移動を戻して、データ全体を表示する",
                "Undo zoom and pan to show all data"
            ),
        ) {
            self.reset_view();
        }
        if button(
            ui,
            at(c3, y, col3_w3, BTN_H),
            tr!("グラフ高さリセット", "Reset Heights"),
            tr!(
                "境目のドラッグで変えた高さを、均等に戻す",
                "Restores equal heights after dragging the dividers"
            ),
        ) {
            self.reset_heights();
        }
        y += BTN_H + 10.0;

        // 外れ値の倍率・超過区間ジャンプ
        {
            let tip_sigma = tr!(
                "「外」の判定の幅。平均から「この値 × 標準偏差」より離れると外れ値",
                "Width of the Out check: values farther than (this x standard deviation) from the mean are outliers"
            );
            let lbl_w = 124.0;
            let edit_w = 50.0;
            let og = 4.0;
            let edit_x = bx + lbl_w;
            let prev_x = edit_x + edit_w + og;
            let jump_w = ((bw - lbl_w - edit_w - og * 2.0) / 2.0).trunc();
            let next_x = prev_x + jump_w + og;
            label(
                ui,
                at(bx, y, lbl_w, BTN_H),
                tr!("外れ値検知の倍率(σ)", "Outlier factor (σ)"),
                Align2::LEFT_CENTER,
                tip_sigma,
            );
            let resp = place(ui, at(edit_x, y, edit_w, BTN_H), |ui| {
                let resp =
                    ui.add(TextEdit::singleline(&mut self.sigma_text).desired_width(edit_w - 8.0));
                hint(resp, tip_sigma)
            });
            if resp.changed() {
                // 0 以上の数値だけ反映し、それ以外の間は直前の値のまま
                if let Some((v, _)) = strtod_prefix(self.sigma_text.as_bytes())
                    && v >= 0.0
                {
                    self.outlier_sigma = v;
                }
            }
            if button(
                ui,
                at(prev_x, y, jump_w, BTN_H),
                tr!("＜前の超過区間", "< Prev violation"),
                tr!(
                    "しきい値を超えた区間を、今の表示より前へ探して移動（Ctrl+←）",
                    "Jump to the previous threshold violation before the current view (Ctrl+Left)"
                ),
            ) {
                self.jump_threshold(false);
            }
            if button(
                ui,
                at(next_x, y, jump_w, BTN_H),
                tr!("次の超過区間＞", "Next violation >"),
                tr!(
                    "しきい値を超えた区間を、今の表示より後へ探して移動（Ctrl+→）",
                    "Jump to the next threshold violation after the current view (Ctrl+Right)"
                ),
            ) {
                self.jump_threshold(true);
            }
        }
        y += BTN_H + 4.0;

        // 差分(A-B)
        {
            let chk_w = 230.0;
            let dg = 4.0;
            let cmb_w = ((bw - chk_w - dg * 2.0) / 2.0).trunc();
            let ax = bx + chk_w + dg;
            let bxx = ax + cmb_w + dg;
            let tip_diff = tr!(
                "2つのグラフの値の差（A − B）を、紫の線でグラフ1に描く",
                "Draws the difference (A - B) of two graphs on Graph 1 in purple"
            );
            place(ui, at(bx, y, chk_w, BTN_H), |ui| {
                let resp = ui.add(Checkbox::new(
                    &mut self.diff_enabled,
                    tr!(
                        "差分表示(A-B)をグラフ1に重ねる",
                        "Show difference (A-B) on Graph 1"
                    ),
                ));
                hint(resp, tip_diff)
            });
            for (x, w, val, prefix, id, tip) in [
                (
                    ax,
                    cmb_w,
                    &mut self.diff_a,
                    "A",
                    "diff_a",
                    tr!(
                        "差分の引かれる側（A）のグラフ",
                        "Graph to subtract from (A)"
                    ),
                ),
                (
                    bxx,
                    cmb_w + 2.0,
                    &mut self.diff_b,
                    "B",
                    "diff_b",
                    tr!("差分の引く側（B）のグラフ", "Graph to subtract (B)"),
                ),
            ] {
                place(ui, at(x, y, w, BTN_H), |ui| {
                    let resp = ComboBox::from_id_salt(id)
                        .width(w - 8.0)
                        .selected_text(tr!(
                            format!("{prefix}:グラフ{}", *val + 1),
                            format!("{prefix}: Graph {}", *val + 1)
                        ))
                        .show_ui(ui, |ui| {
                            for n in 0..MAX_GRAPHS {
                                ui.selectable_value(
                                    val,
                                    n,
                                    tr!(
                                        format!("{prefix}:グラフ{}", n + 1),
                                        format!("{prefix}: Graph {}", n + 1)
                                    ),
                                );
                            }
                        });
                    hint(resp.response, tip);
                });
            }
        }
        y += BTN_H + 12.0;

        // 別窓ツール
        let tip_scatter = tr!(
            "2つの列の関係を点で表示する別の窓を開く",
            "Opens a window that plots two columns against each other"
        );
        let tip_histogram = tr!(
            "値のばらつきを棒グラフで表示する別の窓を開く",
            "Opens a window that shows the value distribution as bars"
        );
        let tip_fft = tr!(
            "周波数の成分を表示する別の窓を開く",
            "Opens a window that shows the frequency components"
        );
        if button(
            ui,
            at(c1, y, col3_w, BTN_H),
            tr!("散布図", "Scatter Plot"),
            tip_scatter,
        ) {
            self.open_sub(SubKind::Scatter);
        }
        if button(
            ui,
            at(c2, y, col3_w, BTN_H),
            tr!("ヒストグラム", "Histogram"),
            tip_histogram,
        ) {
            self.open_sub(SubKind::Histogram);
        }
        if button(ui, at(c3, y, col3_w3, BTN_H), "FFT", tip_fft) {
            self.open_sub(SubKind::Fft);
        }
        y += BTN_H + 12.0;

        // 出力ボタン
        {
            let eg = 4.0;
            let (csv_w, tsv_w, bmp_w, png_w) = (96.0, 96.0, 66.0, 66.0);
            let clip_w = bw - csv_w - tsv_w - bmp_w - png_w - eg * 4.0;
            let csv_x = bx;
            let tsv_x = csv_x + csv_w + eg;
            let bmp_x = tsv_x + tsv_w + eg;
            let png_x = bmp_x + bmp_w + eg;
            let clip_x = png_x + png_w + eg;
            if button(
                ui,
                at(csv_x, y, csv_w, BTN_H),
                tr!("CSV(表示グラフ)", "CSV (visible)"),
                tr!(
                    "表示中のグラフの、今見えている範囲をCSVでデスクトップに保存",
                    "Saves the visible range of the shown graphs to the Desktop as CSV"
                ),
            ) {
                self.export_data(true, ExportScope::VisibleGraphs);
            }
            if button(
                ui,
                at(tsv_x, y, tsv_w, BTN_H),
                tr!("TSV(表示グラフ)", "TSV (visible)"),
                tr!(
                    "表示中のグラフの、今見えている範囲をTSVでデスクトップに保存",
                    "Saves the visible range of the shown graphs to the Desktop as TSV"
                ),
            ) {
                self.export_data(false, ExportScope::VisibleGraphs);
            }
            if button(
                ui,
                at(bmp_x, y, bmp_w, BTN_H),
                tr!("BMP保存", "Save BMP"),
                tr!(
                    "グラフの画像をデスクトップに保存",
                    "Saves an image of the graphs to the Desktop"
                ),
            ) {
                self.request_capture(CaptureTarget::Main, CaptureAction::Bmp, self.graph_area);
            }
            if button(
                ui,
                at(png_x, y, png_w, BTN_H),
                tr!("PNG保存", "Save PNG"),
                tr!(
                    "グラフの画像をデスクトップに保存（BMPより小さい）",
                    "Saves an image of the graphs to the Desktop (smaller than BMP)"
                ),
            ) {
                self.request_capture(CaptureTarget::Main, CaptureAction::Png, self.graph_area);
            }
            if button(
                ui,
                at(clip_x, y, clip_w, BTN_H),
                tr!("クリップボード転送", "Copy to Clipboard"),
                tr!(
                    "グラフの画像をコピー（他のアプリに貼り付けられる）",
                    "Copies an image of the graphs (paste it into other apps)"
                ),
            ) {
                self.request_capture(
                    CaptureTarget::Main,
                    CaptureAction::Clipboard,
                    self.graph_area,
                );
            }
        }
    }
}

impl App {
    /// 操作パネルを閉じたときの細い操作列（開くボタンとよく使うボタンだけ）
    pub fn compact_panel(&mut self, ui: &mut Ui) {
        let o = ui.max_rect().min;
        ui.painter()
            .rect_filled(ui.max_rect(), 0.0, theme::btnface());
        let w = COMPACT_PANEL_W - 12.0;
        let at = |y: f32| Rect::from_min_size(o + vec2(6.0, y), vec2(w, BTN_H));
        let mut y = 8.0;
        if button(
            ui,
            at(y),
            "▶",
            tr!("操作パネルを開く（Ctrl+B）", "Open side panel (Ctrl+B)"),
        ) {
            self.panel_open = true;
        }
        y += BTN_H + 12.0;
        if button(
            ui,
            at(y),
            tr!("縮尺", "Scale"),
            tr!(
                "スケールリセット：データ全体を表示する",
                "Reset Scale: show all data"
            ),
        ) {
            self.reset_view();
        }
        y += BTN_H + 4.0;
        if button(
            ui,
            at(y),
            tr!("高さ", "Size"),
            tr!(
                "グラフ高さリセット：高さを均等に戻す",
                "Reset Heights: make graph heights equal"
            ),
        ) {
            self.reset_heights();
        }
        y += BTN_H + 12.0;
        for (text, kind, tip) in [
            (
                tr!("散布", "XY"),
                SubKind::Scatter,
                tr!("散布図の窓を開く", "Open the scatter plot window"),
            ),
            (
                tr!("ヒスト", "Hist"),
                SubKind::Histogram,
                tr!("ヒストグラムの窓を開く", "Open the histogram window"),
            ),
            (
                "FFT",
                SubKind::Fft,
                tr!("FFTの窓を開く", "Open the FFT window"),
            ),
        ] {
            if button(ui, at(y), text, tip) {
                self.open_sub(kind);
            }
            y += BTN_H + 4.0;
        }
        y += 8.0;
        if button(
            ui,
            at(y),
            "BMP",
            tr!(
                "グラフの画像をデスクトップに保存",
                "Saves an image of the graphs to the Desktop"
            ),
        ) {
            self.request_capture(CaptureTarget::Main, CaptureAction::Bmp, self.graph_area);
        }
        y += BTN_H + 4.0;
        if button(
            ui,
            at(y),
            "PNG",
            tr!(
                "グラフの画像をデスクトップに保存",
                "Saves an image of the graphs to the Desktop"
            ),
        ) {
            self.request_capture(CaptureTarget::Main, CaptureAction::Png, self.graph_area);
        }
        y += BTN_H + 4.0;
        if button(
            ui,
            at(y),
            tr!("コピー", "Copy"),
            tr!("グラフの画像をコピー", "Copy an image of the graphs"),
        ) {
            self.request_capture(
                CaptureTarget::Main,
                CaptureAction::Clipboard,
                self.graph_area,
            );
        }
    }
}
