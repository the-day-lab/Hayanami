//! 操作パネル（新しい画面の真ん中）と、閉じたときの細い操作列

use super::app::{App, CaptureAction};
use super::dialogs::Modal;
use super::state::{
    GRID_AUTO, GRID_LINES_MAX, GRID_LINES_MIN, GraphState, OverlayMode, grid_auto_label,
};
use super::subwin::{CaptureTarget, SubKind};
use super::theme;
use egui::{
    Align2, Button, Checkbox, ComboBox, Rect, Response, Sense, TextEdit, Ui, UiBuilder, pos2, vec2,
};
use hayanami::core::export::ExportScope;
use hayanami::core::text::strtod_prefix;
use hayanami::tr;

/// 操作パネルの幅
pub const LEFT_PANEL_W: f32 = 340.0;

/// 閉じたときの細い操作列の幅
pub const COMPACT_PANEL_W: f32 = 60.0;

const BTN_H: f32 = 24.0;

/// 指定の矩形の中に部品を置く
fn place<R>(ui: &mut Ui, r: Rect, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.scope_builder(UiBuilder::new().max_rect(r), add).inner
}

/// マウスを乗せたときの説明を付ける（使えない状態の部品にも出す）
fn hint(resp: Response, text: &str) -> Response {
    resp.on_hover_text(text).on_disabled_hover_text(text)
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

pub(super) fn button(ui: &mut Ui, r: Rect, text: &str, tip: &str) -> bool {
    hint(ui.put(r, Button::new(text).min_size(r.size())), tip).clicked()
}

/// 選んでいるグラフに効く入力欄の種類（ALL・クリアの対象）
#[derive(Clone, Copy)]
enum Field {
    Threshold,
    YRange,
    MovAvg,
    GridX,
    GridY,
    OverlayScale,
    /// 外れ値・間引き（ALL・クリアの行はない。複数選んだときに写すのに使う）
    Outlier,
    Thin,
}

impl Field {
    const ALL: [Field; 8] = [
        Field::Threshold,
        Field::YRange,
        Field::MovAvg,
        Field::GridX,
        Field::GridY,
        Field::OverlayScale,
        Field::Outlier,
        Field::Thin,
    ];

    /// a と b でこの欄の値が同じか
    fn same(self, a: &GraphState, b: &GraphState) -> bool {
        match self {
            Field::Threshold => {
                a.th_upper_text == b.th_upper_text && a.th_lower_text == b.th_lower_text
            }
            Field::YRange => a.ymax_text == b.ymax_text && a.ymin_text == b.ymin_text,
            Field::MovAvg => a.movavg_text == b.movavg_text,
            Field::GridX => a.grid_x == b.grid_x,
            Field::GridY => a.grid_y == b.grid_y,
            Field::OverlayScale => a.overlay_mode == b.overlay_mode,
            Field::Outlier => a.outlier == b.outlier,
            Field::Thin => a.thin == b.thin && a.thin_text == b.thin_text,
        }
    }

    /// from の値を to へ写す（ALL）
    fn copy(self, from: &GraphState, to: &mut GraphState) {
        match self {
            Field::Threshold => {
                to.th_upper_text.clone_from(&from.th_upper_text);
                to.th_lower_text.clone_from(&from.th_lower_text);
            }
            Field::YRange => {
                to.ymax_text.clone_from(&from.ymax_text);
                to.ymin_text.clone_from(&from.ymin_text);
            }
            Field::MovAvg => to.movavg_text.clone_from(&from.movavg_text),
            Field::GridX => to.grid_x = from.grid_x,
            Field::GridY => to.grid_y = from.grid_y,
            Field::OverlayScale => to.overlay_mode = from.overlay_mode,
            Field::Outlier => to.outlier = from.outlier,
            Field::Thin => {
                to.thin = from.thin;
                to.thin_text.clone_from(&from.thin_text);
            }
        }
    }

    /// 解除する（空欄・自動・絶対値統一）
    fn clear(self, g: &mut GraphState) {
        self.copy(&GraphState::default(), g);
    }
}

/// ALL・クリアの操作
enum FieldAction {
    All(Field),
    Clear(Field),
}

/// 目盛りの本数の選択欄
fn grid_combo(ui: &mut Ui, id: &str, w: f32, val: &mut usize, tip: &str) {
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
}

impl App {
    /// 操作パネル（新しい画面の真ん中）。入力欄は選んでいるグラフにだけ効く。
    /// 複数選んでいるときは、最後に選んだグラフの欄を出し、変えた欄をほかの選んだグラフへ写す
    pub fn left_panel(&mut self, ui: &mut Ui) {
        let sel = self.selected_graphs();
        let before = sel.last().map(|&s| self.graphs[s].clone());
        self.left_panel_body(ui);
        let (Some(before), Some(&s)) = (before, sel.last()) else {
            return;
        };
        if s >= self.graph_count {
            return;
        }
        let now = self.graphs[s].clone();
        for f in Field::ALL.into_iter().filter(|f| !f.same(&before, &now)) {
            for &o in sel.iter().filter(|&&o| o != s && o < self.graph_count) {
                f.copy(&now, &mut self.graphs[o]);
            }
        }
    }

    fn left_panel_body(&mut self, ui: &mut Ui) {
        let o = ui.max_rect().min;
        ui.painter()
            .rect_filled(ui.max_rect(), 0.0, theme::btnface());
        let at = |x: f32, y: f32, w: f32, h: f32| Rect::from_min_size(o + vec2(x, y), vec2(w, h));
        let bx = 8.0;
        let bw = LEFT_PANEL_W - 16.0;
        let gap = 4.0;
        let mut y = 8.0;

        // 見出し：どのグラフの設定か ／ パネルを閉じる
        let toggle_w = 30.0;
        if button(
            ui,
            at(bx + bw - toggle_w, y, toggle_w, BTN_H),
            "◀",
            tr!(
                "操作パネルを閉じてグラフを広く表示（Ctrl+B）",
                "Close the side panel to widen the graphs (Ctrl+B)"
            ),
        ) {
            self.panel_open = false;
        }
        let sel = self.selected_graph();
        let many = self.selected_graphs().len();
        let caption = match sel {
            Some(s) if many > 1 => tr!(
                format!("グラフ{} ほか {} 個の設定", s + 1, many - 1),
                format!("Graph {} and {} more", s + 1, many - 1)
            ),
            Some(s) => {
                let name = self.graphs[s]
                    .src
                    .zip(self.graphs[s].col)
                    .and_then(|(si, ci)| {
                        self.sources.get(si)?.data.as_ref()?.names.get(ci).cloned()
                    })
                    .unwrap_or_default();
                tr!(
                    format!("グラフ{} の設定　{name}", s + 1),
                    format!("Graph {} settings  {name}", s + 1)
                )
            }
            None => tr!(
                "グラフをクリックして選ぶと設定できる",
                "Click a graph to change its settings"
            )
            .to_string(),
        };
        let cap_r = at(bx, y, bw - toggle_w - gap, BTN_H);
        ui.painter().with_clip_rect(cap_r).text(
            pos2(cap_r.left(), cap_r.center().y),
            Align2::LEFT_CENTER,
            &caption,
            super::graph::ui_font(),
            theme::text(),
        );
        hint(
            ui.interact(cap_r, ui.scope_id().with("caption"), Sense::hover()),
            tr!(
                "下の欄は、選んでいるグラフ（橙の枠）にだけ効く。Ctrl+クリックで複数選べる。\nALL は全グラフに同じ値を入れ、クリアは解除する。\nEsc で選択を外す",
                "The fields below apply only to the selected graphs (orange frame). Ctrl+click selects several.\nALL copies the value to every graph; Clear resets it.\nEsc deselects"
            ),
        );
        y += BTN_H + 6.0;

        // 選んでいるグラフの欄（ALL・クリア付き）
        let lbl_w = 68.0;
        let all_w = 40.0;
        let clr_w = 52.0;
        let field_x = bx + lbl_w;
        let field_w = bw - lbl_w - all_w - clr_w - gap * 3.0;
        let half = ((field_w - gap) / 2.0).trunc();
        let all_x = field_x + field_w + gap;
        let clr_x = all_x + all_w + gap;
        let mut action = None;
        let mut dummy = GraphState::default();
        let enabled = sel.is_some();
        {
            let g = match sel {
                Some(s) => &mut self.graphs[s],
                None => &mut dummy,
            };
            let outlier = g.outlier;
            let rows: [(&str, &str, Field); 6] = [
                (
                    tr!("しきい値", "Limit"),
                    tr!(
                        "しきい値（左が上限、右が下限）：超えた区間を赤くする。空欄で解除\n（外れ値の検知中は使わない）",
                        "Thresholds (upper on the left, lower on the right): exceeding ranges turn red. Empty to disable\n(ignored while outlier detection is on)"
                    ),
                    Field::Threshold,
                ),
                (
                    tr!("Y軸範囲", "Y range"),
                    tr!(
                        "Y軸の範囲（左が最大値、右が最小値）。空欄の側は自動",
                        "Y axis range (max on the left, min on the right). Empty side is automatic"
                    ),
                    Field::YRange,
                ),
                (
                    tr!("移動平均", "Mov.avg"),
                    tr!(
                        "移動平均の区間数（2以上の整数）。平均の線を重ねて描く（空欄で解除）",
                        "Moving average window (integer, 2 or more). Draws the average line (empty to disable)"
                    ),
                    Field::MovAvg,
                ),
                (
                    tr!("X軸目盛", "X grid"),
                    tr!(
                        "縦の点線の本数。「自動」はグラフの幅に合わせ、きりのいい時刻に引く\n（X軸の表示形式が自動のときは、数字を選ぶと上限になる）",
                        "Number of vertical grid lines. Auto fits the graph width and uses round times\n(with the automatic X axis format, a number becomes the upper limit)"
                    ),
                    Field::GridX,
                ),
                (
                    tr!("Y軸目盛", "Y grid"),
                    tr!(
                        "横の点線の本数。「自動」はグラフの高さに合わせ、きりのいい値に引く",
                        "Number of horizontal grid lines. Auto fits the graph height and uses round values"
                    ),
                    Field::GridY,
                ),
                (
                    tr!("重複スケール", "Ov. scale"),
                    tr!(
                        "重ねた線の縦軸の決め方（このグラフに重ねた線に効く）\n絶対値統一：元の線と同じ目盛り\n実数値共有：重ねた線の目盛りを右側に表示\n正規化：各線を0〜100%にして形を比べる\nALL は重ねているグループすべてに同じ値を入れる",
                        "Y axis used by lines overlaid on this graph\nSingle axis: same scale as the base line\nRight axis: shows the overlaid lines' scale on the right\nNormalized: scales each line to 0-100% to compare shapes\nALL applies it to every overlay group"
                    ),
                    Field::OverlayScale,
                ),
            ];
            for (name, tip, field) in rows {
                label(ui, at(bx, y, lbl_w, BTN_H), name, Align2::LEFT_CENTER, tip);
                ui.add_enabled_ui(enabled, |ui| {
                    let edit = |ui: &mut Ui,
                                x: f32,
                                w: f32,
                                text: &mut String,
                                hint_text: &str,
                                en: bool| {
                        place(ui, at(x, y, w, BTN_H), |ui| {
                            let resp = ui.add_enabled(
                                en,
                                TextEdit::singleline(text)
                                    .hint_text(hint_text)
                                    .margin(egui::Margin::symmetric(2, 2))
                                    .desired_width(w - 4.0),
                            );
                            hint(resp, tip);
                        });
                    };
                    match field {
                        Field::Threshold => {
                            edit(
                                ui,
                                field_x,
                                half,
                                &mut g.th_upper_text,
                                tr!("上限", "Upper"),
                                !outlier,
                            );
                            edit(
                                ui,
                                field_x + half + gap,
                                half,
                                &mut g.th_lower_text,
                                tr!("下限", "Lower"),
                                !outlier,
                            );
                        }
                        Field::YRange => {
                            edit(
                                ui,
                                field_x,
                                half,
                                &mut g.ymax_text,
                                tr!("最大", "Max"),
                                true,
                            );
                            edit(
                                ui,
                                field_x + half + gap,
                                half,
                                &mut g.ymin_text,
                                tr!("最小", "Min"),
                                true,
                            );
                        }
                        Field::MovAvg => {
                            edit(
                                ui,
                                field_x,
                                field_w,
                                &mut g.movavg_text,
                                tr!("区間数", "Points"),
                                true,
                            );
                        }
                        Field::GridX => place(ui, at(field_x, y, field_w, BTN_H), |ui| {
                            grid_combo(ui, "grid_x", field_w, &mut g.grid_x, tip);
                        }),
                        Field::GridY => place(ui, at(field_x, y, field_w, BTN_H), |ui| {
                            grid_combo(ui, "grid_y", field_w, &mut g.grid_y, tip);
                        }),
                        Field::OverlayScale => place(ui, at(field_x, y, field_w, BTN_H), |ui| {
                            let mode = &mut g.overlay_mode;
                            let resp = ComboBox::from_id_salt("overlay_mode")
                                .width(field_w - 8.0)
                                .selected_text(mode.label())
                                .truncate()
                                .show_ui(ui, |ui| {
                                    for m in OverlayMode::ALL {
                                        ui.selectable_value(mode, m, m.label());
                                    }
                                });
                            hint(resp.response, tip);
                        }),
                        // 行のない欄（外れ値・間引きは別の行に置く）
                        Field::Outlier | Field::Thin => {}
                    }
                    if button(
                        ui,
                        at(all_x, y, all_w, BTN_H),
                        "ALL",
                        tr!(
                            "全グラフに同じ値を入れる",
                            "Apply the same value to all graphs"
                        ),
                    ) {
                        action = Some(FieldAction::All(field));
                    }
                    if button(
                        ui,
                        at(clr_x, y, clr_w, BTN_H),
                        tr!("クリア", "Clear"),
                        tr!(
                            "このグラフの値を解除する（空欄・自動・絶対値統一）",
                            "Resets this graph's value (empty, Auto or Single axis)"
                        ),
                    ) {
                        action = Some(FieldAction::Clear(field));
                    }
                });
                y += BTN_H + 4.0;
            }
        }
        if let Some(s) = sel {
            match action {
                Some(FieldAction::All(f)) => {
                    let from = self.graphs[s].clone();
                    for g in &mut self.graphs[..self.graph_count] {
                        f.copy(&from, g);
                    }
                }
                Some(FieldAction::Clear(f)) => f.clear(&mut self.graphs[s]),
                None => {}
            }
        }
        y += 6.0;

        // 同期（2 段）。日時同期中は他を、時間スケール同期中は横軸ズーム同期を使えなくする
        {
            let w2 = ((bw - gap) / 2.0).trunc();
            let x2 = bx + w2 + gap;
            let (t, ts) = (self.sync_time, self.sync_timescale);
            place(ui, at(bx, y, w2, BTN_H), |ui| {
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
            y += BTN_H;
            place(ui, at(bx, y, w2, BTN_H), |ui| {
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
            let t_resp = place(ui, at(x2, y, w2, BTN_H), |ui| {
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
        y += BTN_H + 6.0;

        // 間引き（選んでいるグラフ）
        {
            let chk_w = 84.0;
            let edit_x = bx + chk_w + 16.0;
            let edit_w = 40.0;
            let tip = tr!(
                "間引き：入れた数の点ごとに 1 点だけ使う（2 以上。選んでいるグラフ）。\n表示・統計・CSV/TSV（表示中のグラフ）の出力が間引いた値になる",
                "Thinning: uses one point out of every N (2 or more, selected graph).\nThe display, statistics and CSV/TSV export of the shown graphs use the thinned data"
            );
            let mut dummy = GraphState::default();
            let g = match sel {
                Some(s) => &mut self.graphs[s],
                None => &mut dummy,
            };
            place(ui, at(bx, y, chk_w, BTN_H), |ui| {
                let resp =
                    ui.add_enabled(enabled, Checkbox::new(&mut g.thin, tr!("間引き", "Thin")));
                hint(resp, tip);
            });
            place(ui, at(edit_x, y, edit_w, BTN_H), |ui| {
                let resp = ui.add_enabled(
                    enabled,
                    TextEdit::singleline(&mut g.thin_text)
                        .hint_text("N")
                        .desired_width(edit_w - 8.0),
                );
                hint(resp, tip);
            });
            label(
                ui,
                at(
                    edit_x + edit_w + gap,
                    y,
                    bw - (edit_x + edit_w + gap - bx),
                    BTN_H,
                ),
                tr!("点ごとに 1 点", "points to 1"),
                Align2::LEFT_CENTER,
                tip,
            );
        }
        y += BTN_H + 4.0;

        // 外れ値検出（選んでいるグラフ）・倍率（全体共通）・超過区間へ移動
        {
            let chk_w = 84.0;
            let sig_lbl_w = 16.0;
            let edit_w = 40.0;
            let edit_x = bx + chk_w + sig_lbl_w;
            let jump_x = edit_x + edit_w + gap;
            let jump_w = ((bx + bw - jump_x - gap) / 2.0).trunc();
            let tip_outlier = tr!(
                "外れ値検知：平均から「倍率 × 標準偏差」より離れた区間を赤くする（選んでいるグラフ）。\n\
                 チェック中は、しきい値の入力は使わない",
                "Outlier detection: marks in red where values are more than (factor x standard deviation) from the mean (selected graph).\nThreshold fields are ignored while checked."
            );
            let tip_sigma = tr!(
                "外れ値の判定の幅（σ の倍率。全グラフ共通）",
                "Outlier width (factor of σ, shared by all graphs)"
            );
            let mut on = sel.is_some_and(|s| self.graphs[s].outlier);
            let resp = place(ui, at(bx, y, chk_w, BTN_H), |ui| {
                let resp =
                    ui.add_enabled(enabled, Checkbox::new(&mut on, tr!("外れ値", "Outlier")));
                hint(resp, tip_outlier)
            });
            if resp.changed()
                && let Some(s) = sel
            {
                self.graphs[s].outlier = on;
            }
            label(
                ui,
                at(bx + chk_w, y, sig_lbl_w, BTN_H),
                "σ",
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
                at(jump_x, y, jump_w, BTN_H),
                tr!("＜超過", "< Prev"),
                tr!(
                    "しきい値を超えた区間を、今の表示より前へ探して移動（Ctrl+←）",
                    "Jump to the previous threshold violation before the current view (Ctrl+Left)"
                ),
            ) {
                self.jump_threshold(false);
            }
            if button(
                ui,
                at(
                    jump_x + jump_w + gap,
                    y,
                    bx + bw - (jump_x + jump_w + gap),
                    BTN_H,
                ),
                tr!("超過＞", "Next >"),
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
            let chk_w = 100.0;
            let cmb_w = ((bw - chk_w - gap * 2.0) / 2.0).trunc();
            let ax = bx + chk_w + gap;
            let bxx = ax + cmb_w + gap;
            let tip_diff = tr!(
                "2つのグラフの値の差（A − B）を、紫の線でグラフ1に描く",
                "Draws the difference (A - B) of two graphs on Graph 1 in purple"
            );
            place(ui, at(bx, y, chk_w, BTN_H), |ui| {
                let resp = ui.add(Checkbox::new(
                    &mut self.diff_enabled,
                    tr!("差分(A-B)", "Diff (A-B)"),
                ));
                hint(resp, tip_diff)
            });
            let count = self.graph_count.max(2);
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
                    bx + bw - bxx,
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
                            format!("{prefix}: G{}", *val + 1)
                        ))
                        .show_ui(ui, |ui| {
                            for n in 0..count {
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
        y += BTN_H + 10.0;

        // ボタン
        let col3_w = ((bw - gap * 2.0) / 3.0).trunc();
        let col3_w3 = bw - gap * 2.0 - col3_w * 2.0;
        let c1 = bx;
        let c2 = c1 + col3_w + gap;
        let c3 = c2 + col3_w + gap;
        if button(
            ui,
            at(c1, y, col3_w, BTN_H),
            tr!("データ整理", "Data Mgmt"),
            tr!(
                "読み込んだデータの一覧から、結合や削除をする",
                "Merge or delete loaded data from a list"
            ),
        ) && self.check_can_manage()
        {
            self.modal = Some(Modal::data_manage());
        }
        if button(
            ui,
            at(c2, y, col3_w, BTN_H),
            tr!("データクリア", "Clear Data"),
            tr!(
                "読み込んだデータをすべて消して、最初の状態に戻す",
                "Clears all loaded data and returns to the initial state"
            ),
        ) {
            self.clear_data();
        }
        if button(
            ui,
            at(c3, y, col3_w3, BTN_H),
            tr!("表示設定", "Display"),
            tr!(
                "グラフの色、時刻の書式、テーマなどを変える",
                "Change graph colors, time format, theme and more"
            ),
        ) {
            self.modal = Some(Modal::display_settings(&self.settings));
        }
        y += BTN_H + 4.0;
        // スケール・高さのリセット（左は選んでいるグラフ、ALL は全グラフ）
        let main_w = bw - all_w - gap;
        let tip_all_scale = tr!(
            "全グラフの拡大や移動を戻す",
            "Undo zoom and pan in all graphs"
        );
        let tip_all_height = tr!("全グラフの高さを均等に戻す", "Make all graph heights equal");
        let scale = place(ui, at(bx, y, main_w, BTN_H), |ui| {
            ui.add_enabled_ui(enabled, |ui| {
                button(
                    ui,
                    at(bx, y, main_w, BTN_H),
                    tr!("スケールリセット", "Reset Scale"),
                    tr!(
                        "選んでいるグラフの拡大や移動を戻して、データ全体を表示する",
                        "Undo zoom and pan in the selected graph to show all data"
                    ),
                )
            })
            .inner
        });
        if scale {
            for s in self.selected_graphs() {
                self.graphs[s].set_view(0.0, 0.0);
            }
        }
        if button(
            ui,
            at(bx + main_w + gap, y, all_w, BTN_H),
            "ALL",
            tip_all_scale,
        ) {
            self.reset_view();
        }
        y += BTN_H + 4.0;
        let height = place(ui, at(bx, y, main_w, BTN_H), |ui| {
            ui.add_enabled_ui(enabled, |ui| {
                button(
                    ui,
                    at(bx, y, main_w, BTN_H),
                    tr!("グラフ高さリセット", "Reset Height"),
                    tr!(
                        "選んでいるグラフの高さを、ドラッグで変える前に戻す",
                        "Restores the selected graph's height after dragging the dividers"
                    ),
                )
            })
            .inner
        });
        if height {
            for s in self.selected_graphs() {
                self.graphs[s].height_ratio = 1.0;
            }
        }
        if button(
            ui,
            at(bx + main_w + gap, y, all_w, BTN_H),
            "ALL",
            tip_all_height,
        ) {
            self.reset_heights();
        }
        y += BTN_H + 10.0;

        // 別窓ツール
        if button(
            ui,
            at(c1, y, col3_w, BTN_H),
            tr!("散布図", "Scatter"),
            tr!(
                "2つの列の関係を点で表示する別の窓を開く",
                "Opens a window that plots two columns against each other"
            ),
        ) {
            self.open_sub(SubKind::Scatter);
        }
        if button(
            ui,
            at(c2, y, col3_w, BTN_H),
            tr!("ヒストグラム", "Histogram"),
            tr!(
                "値のばらつきを棒グラフで表示する別の窓を開く",
                "Opens a window that shows the value distribution as bars"
            ),
        ) {
            self.open_sub(SubKind::Histogram);
        }
        if button(
            ui,
            at(c3, y, col3_w3, BTN_H),
            "FFT",
            tr!(
                "周波数の成分を表示する別の窓を開く",
                "Opens a window that shows the frequency components"
            ),
        ) {
            self.open_sub(SubKind::Fft);
        }
        y += BTN_H + 10.0;

        // 出力（4 つ）とクリップボード転送
        let col4_w = ((bw - gap * 3.0) / 4.0).trunc();
        let x4 = |i: f32| bx + (col4_w + gap) * i;
        if button(
            ui,
            at(x4(0.0), y, col4_w, BTN_H),
            "CSV",
            tr!(
                "表示中のグラフの、今見えている範囲をCSVでデスクトップに保存",
                "Saves the visible range of the shown graphs to the Desktop as CSV"
            ),
        ) {
            self.export_data(true, ExportScope::VisibleGraphs);
        }
        if button(
            ui,
            at(x4(1.0), y, col4_w, BTN_H),
            "TSV",
            tr!(
                "表示中のグラフの、今見えている範囲をTSVでデスクトップに保存",
                "Saves the visible range of the shown graphs to the Desktop as TSV"
            ),
        ) {
            self.export_data(false, ExportScope::VisibleGraphs);
        }
        if button(
            ui,
            at(x4(2.0), y, col4_w, BTN_H),
            "BMP",
            tr!(
                "グラフの画像をデスクトップに保存",
                "Saves an image of the graphs to the Desktop"
            ),
        ) {
            self.request_capture(CaptureTarget::Main, CaptureAction::Bmp, self.graph_area);
        }
        if button(
            ui,
            at(x4(3.0), y, bx + bw - x4(3.0), BTN_H),
            "PNG",
            tr!(
                "グラフの画像をデスクトップに保存（BMPより小さい）",
                "Saves an image of the graphs to the Desktop (smaller than BMP)"
            ),
        ) {
            self.request_capture(CaptureTarget::Main, CaptureAction::Png, self.graph_area);
        }
        y += BTN_H + 4.0;
        if button(
            ui,
            at(bx, y, bw, BTN_H),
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
