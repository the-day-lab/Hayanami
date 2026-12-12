//! 左パネル

use super::app::{App, CaptureAction};
use super::dialogs::Modal;
use super::state::{GRID_LINES_MAX, GRID_LINES_MIN, MAX_GRAPHS, OverlayMode};
use super::subwin::{CaptureTarget, SubKind};
use super::theme;
use super::widgets::{column_combo, source_combo};
use egui::{Align2, Button, Checkbox, ComboBox, Rect, TextEdit, Ui, UiBuilder, pos2, vec2};
use hayanami::core::export::ExportScope;
use hayanami::core::text::strtod_prefix;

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

/// 見出しラベル
fn label(ui: &mut Ui, r: Rect, text: &str, align: Align2) {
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

fn button(ui: &mut Ui, r: Rect, text: &str) -> bool {
    ui.put(r, Button::new(text).min_size(r.size())).clicked()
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
        if button(ui, at(bx + combo_w + 4.0, y, toggle_w, BTN_H), "◀") {
            self.panel_open = false;
        }
        place(ui, at(bx, y, combo_w, BTN_H), |ui| {
            ComboBox::from_id_salt("graph_count")
                .width(combo_w)
                .selected_text(format!("グラフ数: {count}"))
                .show_ui(ui, |ui| {
                    for n in 1..=MAX_GRAPHS {
                        ui.selectable_value(&mut count, n, format!("グラフ数: {n}"));
                    }
                });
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

        label(ui, at(vis_x, y, vis_w, LBL_H), "表", Align2::LEFT_CENTER);
        label(ui, at(chk_x, y, chk_w, LBL_H), "重", Align2::LEFT_CENTER);
        label(ui, at(out_x, y, out_w, LBL_H), "外", Align2::LEFT_CENTER);
        label(
            ui,
            at(src_x, y, row_hw, LBL_H),
            "ソース",
            Align2::CENTER_CENTER,
        );
        label(
            ui,
            at(row_dx, y, row_hw, LBL_H),
            "データ",
            Align2::CENTER_CENTER,
        );
        label(
            ui,
            at(th_x, y, th_w * 2.0 + th_gap, LBL_H),
            "しきい値(上下)",
            Align2::CENTER_CENTER,
        );
        label(
            ui,
            at(ma_x, y, ma_w, LBL_H),
            "移動平均",
            Align2::CENTER_CENTER,
        );
        label(
            ui,
            at(ymax_x, y, ym_w * 2.0 + ygap, LBL_H),
            "Y範囲(上下)",
            Align2::CENTER_CENTER,
        );
        y += LBL_H + 2.0;

        for gi in 0..self.graph_count {
            let sources = &self.sources;
            let g = &mut self.graphs[gi];
            if gi > 0 {
                ui.put(
                    at(vis_x, y, vis_w, BTN_H),
                    Checkbox::without_text(&mut g.visible),
                );
                let was_overlay = g.overlay;
                ui.put(
                    at(chk_x, y, chk_w, BTN_H),
                    Checkbox::without_text(&mut g.overlay),
                );
                if g.overlay && !was_overlay {
                    // 「重」を入れたときの重ね先はグラフ 1
                    g.overlay_to = 0;
                } else if !g.overlay && was_overlay && !g.visible {
                    // 合体したグラフの「重」を外すと、元の行が戻る
                    g.visible = true;
                }
            }
            ui.put(
                at(out_x, y, out_w, BTN_H),
                Checkbox::without_text(&mut g.outlier),
            );
            let mut src = g.src;
            let src_changed = place(ui, at(src_x, y, row_hw, BTN_H), |ui| {
                source_combo(ui, ("src", gi), row_hw - 8.0, sources, &mut src)
            });
            if src_changed {
                g.src = src;
                g.col = None;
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
                column_combo(ui, ("col", gi), row_hw - 8.0, names, &mut g.col)
            });
            let enabled = !g.outlier;
            for (x, w, text, hint, en) in [
                (th_x, th_w, &mut g.th_upper_text, "上限", enabled),
                (th_lo_x, th_w, &mut g.th_lower_text, "下限", enabled),
                (ma_x, ma_w, &mut g.movavg_text, "", true),
                (ymax_x, ym_w, &mut g.ymax_text, "最大", true),
                (ymin_x, ym_w, &mut g.ymin_text, "最小", true),
            ] {
                let r = at(x, y, w, BTN_H);
                place(ui, r, |ui| {
                    ui.add_enabled(
                        en,
                        TextEdit::singleline(text)
                            .hint_text(hint)
                            .margin(egui::Margin::symmetric(2, 2))
                            .desired_width(w - 4.0),
                    )
                });
            }
            y += BTN_H + 4.0;
        }
        y += 8.0;

        // 同期のチェック（日時同期中は他を、時間スケール同期中は横軸ズーム同期を使えなくする）
        {
            let sync_gap = 4.0;
            let area = bw - sync_gap * 3.0;
            let w1 = (area * 7.0 / 22.0).trunc();
            let w2 = w1;
            let w3 = (area * 4.0 / 22.0).trunc();
            let w4 = area - w1 - w2 - w3;
            let x1 = bx;
            let x2 = x1 + w1 + sync_gap;
            let x3 = x2 + w2 + sync_gap;
            let x4 = x3 + w3 + sync_gap;
            let (t, ts) = (self.sync_time, self.sync_timescale);
            place(ui, at(x1, y, w1, BTN_H), |ui| {
                ui.add_enabled(
                    !t && !ts,
                    Checkbox::new(&mut self.sync_scale, "横軸ズーム同期"),
                )
            });
            let ts_resp = place(ui, at(x2, y, w2, BTN_H), |ui| {
                ui.add_enabled(
                    !t,
                    Checkbox::new(&mut self.sync_timescale, "時間スケール同期"),
                )
            });
            place(ui, at(x3, y, w3, BTN_H), |ui| {
                ui.add_enabled(!t, Checkbox::new(&mut self.sync_pan, "パン同期"))
            });
            let t_resp = place(ui, at(x4, y, w4, BTN_H), |ui| {
                ui.add(Checkbox::new(&mut self.sync_time, "日時同期"))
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
            let ov_x = bx;
            let gx_x = ov_x + ov_w + ov_gap;
            let gy_x = gx_x + gx_w + ov_gap;
            label(
                ui,
                at(ov_x, y, ov_w, LBL_H),
                "重ね表示スケール",
                Align2::LEFT_CENTER,
            );
            label(
                ui,
                at(gx_x, y, gx_w, LBL_H),
                "X軸目盛",
                Align2::CENTER_CENTER,
            );
            label(
                ui,
                at(gy_x, y, gy_w, LBL_H),
                "Y軸目盛",
                Align2::CENTER_CENTER,
            );
            y += LBL_H + 2.0;
            let mut mode = self.overlay_mode;
            place(ui, at(ov_x, y, ov_w, BTN_H), |ui| {
                ComboBox::from_id_salt("overlay_mode")
                    .width(ov_w - 8.0)
                    .selected_text(mode.label())
                    .truncate()
                    .show_ui(ui, |ui| {
                        for m in OverlayMode::ALL {
                            ui.selectable_value(&mut mode, m, m.label());
                        }
                    });
            });
            self.overlay_mode = mode;
            for (x, w, val, id) in [
                (gx_x, gx_w, &mut self.grid_x, "grid_x"),
                (gy_x, gy_w + 2.0, &mut self.grid_y, "grid_y"),
            ] {
                place(ui, at(x, y, w, BTN_H), |ui| {
                    ComboBox::from_id_salt(id)
                        .width(w - 8.0)
                        .selected_text(val.to_string())
                        .show_ui(ui, |ui| {
                            for n in GRID_LINES_MIN..=GRID_LINES_MAX {
                                ui.selectable_value(val, n, n.to_string());
                            }
                        });
                });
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
        if button(ui, at(bx, y, half_w, BTN_H), "データ整理") && self.check_can_manage() {
            self.modal = Some(Modal::data_manage());
        }
        let clear_x = bx + half_w + col3_gap;
        if button(
            ui,
            at(clear_x, y, bw - half_w - col3_gap, BTN_H),
            "データクリア",
        ) {
            self.clear_data();
        }
        y += BTN_H + 4.0;
        if button(ui, at(c1, y, col3_w, BTN_H), "表示設定") {
            self.modal = Some(Modal::display_settings(&self.settings));
        }
        if button(ui, at(c2, y, col3_w, BTN_H), "スケールリセット") {
            self.reset_view();
        }
        if button(ui, at(c3, y, col3_w3, BTN_H), "グラフ高さリセット") {
            self.reset_heights();
        }
        y += BTN_H + 10.0;

        // 外れ値の倍率・超過区間ジャンプ
        {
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
                "外れ値検知の倍率(σ)",
                Align2::LEFT_CENTER,
            );
            let resp = place(ui, at(edit_x, y, edit_w, BTN_H), |ui| {
                ui.add(TextEdit::singleline(&mut self.sigma_text).desired_width(edit_w - 8.0))
            });
            if resp.changed() {
                // 0 以上の数値だけ反映し、それ以外の間は直前の値のまま
                if let Some((v, _)) = strtod_prefix(self.sigma_text.as_bytes())
                    && v >= 0.0
                {
                    self.outlier_sigma = v;
                }
            }
            if button(ui, at(prev_x, y, jump_w, BTN_H), "＜前の超過区間") {
                self.jump_threshold(false);
            }
            if button(ui, at(next_x, y, jump_w, BTN_H), "次の超過区間＞") {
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
            place(ui, at(bx, y, chk_w, BTN_H), |ui| {
                ui.add(Checkbox::new(
                    &mut self.diff_enabled,
                    "差分表示(A-B)をグラフ1に重ねる",
                ))
            });
            for (x, w, val, prefix, id) in [
                (ax, cmb_w, &mut self.diff_a, "A", "diff_a"),
                (bxx, cmb_w + 2.0, &mut self.diff_b, "B", "diff_b"),
            ] {
                place(ui, at(x, y, w, BTN_H), |ui| {
                    ComboBox::from_id_salt(id)
                        .width(w - 8.0)
                        .selected_text(format!("{prefix}:グラフ{}", *val + 1))
                        .show_ui(ui, |ui| {
                            for n in 0..MAX_GRAPHS {
                                ui.selectable_value(val, n, format!("{prefix}:グラフ{}", n + 1));
                            }
                        });
                });
            }
        }
        y += BTN_H + 12.0;

        // 別窓ツール
        if button(ui, at(c1, y, col3_w, BTN_H), "散布図") {
            self.open_sub(SubKind::Scatter);
        }
        if button(ui, at(c2, y, col3_w, BTN_H), "ヒストグラム") {
            self.open_sub(SubKind::Histogram);
        }
        if button(ui, at(c3, y, col3_w3, BTN_H), "FFT") {
            self.open_sub(SubKind::Fft);
        }
        y += BTN_H + 12.0;

        // 出力ボタン
        {
            let eg = 4.0;
            let (csv_w, tsv_w, bmp_w) = (120.0, 120.0, 80.0);
            let clip_w = bw - csv_w - tsv_w - bmp_w - eg * 3.0;
            let csv_x = bx;
            let tsv_x = csv_x + csv_w + eg;
            let bmp_x = tsv_x + tsv_w + eg;
            let clip_x = bmp_x + bmp_w + eg;
            if button(ui, at(csv_x, y, csv_w, BTN_H), "CSV(表示グラフ)") {
                self.export_data(true, ExportScope::VisibleGraphs);
            }
            if button(ui, at(tsv_x, y, tsv_w, BTN_H), "TSV(表示グラフ)") {
                self.export_data(false, ExportScope::VisibleGraphs);
            }
            if button(ui, at(bmp_x, y, bmp_w, BTN_H), "BMP保存") {
                self.request_capture(CaptureTarget::Main, CaptureAction::Bmp, self.graph_area);
            }
            if button(ui, at(clip_x, y, clip_w, BTN_H), "クリップボード転送") {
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
        if button(ui, at(y), "▶") {
            self.panel_open = true;
        }
        y += BTN_H + 12.0;
        if button(ui, at(y), "縮尺") {
            self.reset_view();
        }
        y += BTN_H + 4.0;
        if button(ui, at(y), "高さ") {
            self.reset_heights();
        }
        y += BTN_H + 12.0;
        for (text, kind) in [
            ("散布", SubKind::Scatter),
            ("ヒスト", SubKind::Histogram),
            ("FFT", SubKind::Fft),
        ] {
            if button(ui, at(y), text) {
                self.open_sub(kind);
            }
            y += BTN_H + 4.0;
        }
        y += 8.0;
        if button(ui, at(y), "BMP") {
            self.request_capture(CaptureTarget::Main, CaptureAction::Bmp, self.graph_area);
        }
        y += BTN_H + 4.0;
        if button(ui, at(y), "コピー") {
            self.request_capture(
                CaptureTarget::Main,
                CaptureAction::Clipboard,
                self.graph_area,
            );
        }
    }
}
