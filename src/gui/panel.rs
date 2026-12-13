//! 左パネル

use super::app::{App, CaptureAction};
use super::dialogs::Modal;
use super::state::{
    GRID_AUTO, GRID_AUTO_LABEL, GRID_LINES_MAX, GRID_LINES_MIN, MAX_GRAPHS, OverlayMode,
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
            "操作パネルを閉じてグラフを広く表示（Ctrl+B）",
        ) {
            self.panel_open = false;
        }
        place(ui, at(bx, y, combo_w, BTN_H), |ui| {
            let resp = ComboBox::from_id_salt("graph_count")
                .width(combo_w)
                .selected_text(format!("グラフ数: {count}"))
                .show_ui(ui, |ui| {
                    for n in 1..=MAX_GRAPHS {
                        ui.selectable_value(&mut count, n, format!("グラフ数: {n}"));
                    }
                });
            hint(resp.response, "縦に並べて表示するグラフの数（1〜10）");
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

        const VIS: &str = "表示：チェックを外すと、そのグラフを隠す";
        const OVERLAY: &str = "重ねる：このグラフの線をグラフ1の中に重ねて表示する";
        const BASE_VIS: &str = "グラフ1は土台（重ね先と差分を描く場所）なので常に表示。\n\
                                隠すときは、グラフ左上のつまみで下へ移す";
        const BASE_OVERLAY: &str = "グラフ1は重ね先の土台なので、ほかへは重ねられない。\n\
                                    重ねるときは、グラフ左上のつまみで下へ移す";
        const OUTLIER: &str = "外れ値検知：平均から「倍率 × 標準偏差」より離れた区間を赤くする。\n\
                               チェック中は、しきい値の入力は使わない";
        const SOURCE: &str = "このグラフに表示する、読み込んだファイル";
        const COLUMN: &str = "このグラフに表示する列（開くと名前で絞り込める）";
        const TH_UPPER: &str = "しきい値の上限：これを超えた区間を赤くする（空欄で解除）";
        const TH_LOWER: &str = "しきい値の下限：これを下回った区間を赤くする（空欄で解除）";
        const MOVAVG: &str = "移動平均の区間数（2以上の整数）。平均の線を重ねて描く（空欄で解除）";
        const Y_MAX: &str = "Y軸の上端の値（空欄は自動）";
        const Y_MIN: &str = "Y軸の下端の値（空欄は自動）";
        label(
            ui,
            at(vis_x, y, vis_w, LBL_H),
            "表",
            Align2::LEFT_CENTER,
            VIS,
        );
        label(
            ui,
            at(chk_x, y, chk_w, LBL_H),
            "重",
            Align2::LEFT_CENTER,
            OVERLAY,
        );
        label(
            ui,
            at(out_x, y, out_w, LBL_H),
            "外",
            Align2::LEFT_CENTER,
            OUTLIER,
        );
        label(
            ui,
            at(src_x, y, row_hw, LBL_H),
            "ソース",
            Align2::CENTER_CENTER,
            SOURCE,
        );
        label(
            ui,
            at(row_dx, y, row_hw, LBL_H),
            "データ",
            Align2::CENTER_CENTER,
            COLUMN,
        );
        label(
            ui,
            at(th_x, y, th_w * 2.0 + th_gap, LBL_H),
            "しきい値(上下)",
            Align2::CENTER_CENTER,
            "しきい値（左が上限、右が下限）：超えた区間を赤くする",
        );
        label(
            ui,
            at(ma_x, y, ma_w, LBL_H),
            "移動平均",
            Align2::CENTER_CENTER,
            MOVAVG,
        );
        label(
            ui,
            at(ymax_x, y, ym_w * 2.0 + ygap, LBL_H),
            "Y範囲(上下)",
            Align2::CENTER_CENTER,
            "Y軸の範囲（左が最大値、右が最小値）。空欄の側は自動",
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
                hint(resp, VIS);
                let was_overlay = g.overlay;
                let resp = ui.put(
                    at(chk_x, y, chk_w, BTN_H),
                    Checkbox::without_text(&mut g.overlay),
                );
                hint(resp, OVERLAY);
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
                    (vis_x, vis_w, true, BASE_VIS),
                    (chk_x, chk_w, false, BASE_OVERLAY),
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
            hint(resp, OUTLIER);
            let mut src = g.src;
            // 欄が狭く名前が切れるので、説明には選んでいる名前の全体も出す
            let src_changed = place(ui, at(src_x, y, row_hw, BTN_H), |ui| {
                let resp = source_combo(ui, ("src", gi), row_hw - 8.0, sources, &mut src);
                let changed = resp.changed();
                match src.filter(|&i| i < sources.len()) {
                    Some(i) => {
                        hint_with(resp, || format!("{SOURCE}\n{}", source_label(sources, i)))
                    }
                    None => hint(resp, SOURCE),
                };
                changed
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
                let resp = column_combo(ui, ("col", gi), row_hw - 8.0, names, &mut g.col);
                match g.col.and_then(|c| names?.get(c)) {
                    Some(name) => hint_with(resp, || format!("{COLUMN}\n{name}")),
                    None => hint(resp, COLUMN),
                };
            });
            let enabled = !g.outlier;
            for (x, w, text, placeholder, en, tip) in [
                (th_x, th_w, &mut g.th_upper_text, "上限", enabled, TH_UPPER),
                (
                    th_lo_x,
                    th_w,
                    &mut g.th_lower_text,
                    "下限",
                    enabled,
                    TH_LOWER,
                ),
                (ma_x, ma_w, &mut g.movavg_text, "", true, MOVAVG),
                (ymax_x, ym_w, &mut g.ymax_text, "最大", true, Y_MAX),
                (ymin_x, ym_w, &mut g.ymin_text, "最小", true, Y_MIN),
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
                let resp = ui.add_enabled(
                    !t && !ts,
                    Checkbox::new(&mut self.sync_scale, "横軸ズーム同期"),
                );
                hint(
                    resp,
                    "1つのグラフを拡大・縮小すると、全グラフが同じ倍率で連動する\n\
                     （時間スケール同期・日時同期の間は使えない）",
                )
            });
            let ts_resp = place(ui, at(x2, y, w2, BTN_H), |ui| {
                let resp = ui.add_enabled(
                    !t,
                    Checkbox::new(&mut self.sync_timescale, "時間スケール同期"),
                );
                hint(
                    resp,
                    "全グラフの表示幅（1目盛りの時間）をそろえる。中心の時刻はそのまま\n\
                     （日時同期の間は使えない）",
                )
            });
            place(ui, at(x3, y, w3, BTN_H), |ui| {
                let resp = ui.add_enabled(!t, Checkbox::new(&mut self.sync_pan, "パン同期"));
                hint(
                    resp,
                    "1つのグラフを左右に動かすと、全グラフが同じ量だけ動く\n\
                     （日時同期の間は使えない）",
                )
            });
            let t_resp = place(ui, at(x4, y, w4, BTN_H), |ui| {
                let resp = ui.add(Checkbox::new(&mut self.sync_time, "日時同期"));
                hint(resp, "全グラフを同じ日時の範囲にそろえて表示する")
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
            const OVERLAY_SCALE: &str = "「重」で重ねた線の縦軸の決め方\n\
                絶対値統一：グラフ1と同じ目盛り\n\
                実数値共有：重ねた線の目盛りを右側に表示\n\
                正規化：各線を0〜100%にして形を比べる";
            const GRID_X: &str = "縦の点線の本数。「自動」はグラフの幅に合わせ、きりのいい時刻に引く\n（X軸の表示形式が自動のときは、数字を選ぶと上限になる）";
            const GRID_Y: &str =
                "横の点線の本数。「自動」はグラフの高さに合わせ、きりのいい値に引く";
            let ov_x = bx;
            let gx_x = ov_x + ov_w + ov_gap;
            let gy_x = gx_x + gx_w + ov_gap;
            label(
                ui,
                at(ov_x, y, ov_w, LBL_H),
                "重ね表示スケール",
                Align2::LEFT_CENTER,
                OVERLAY_SCALE,
            );
            label(
                ui,
                at(gx_x, y, gx_w, LBL_H),
                "X軸目盛",
                Align2::CENTER_CENTER,
                GRID_X,
            );
            label(
                ui,
                at(gy_x, y, gy_w, LBL_H),
                "Y軸目盛",
                Align2::CENTER_CENTER,
                GRID_Y,
            );
            y += LBL_H + 2.0;
            let mut mode = self.overlay_mode;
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
                hint(resp.response, OVERLAY_SCALE);
            });
            self.overlay_mode = mode;
            for (x, w, val, id, tip) in [
                (gx_x, gx_w, &mut self.grid_x, "grid_x", GRID_X),
                (gy_x, gy_w + 2.0, &mut self.grid_y, "grid_y", GRID_Y),
            ] {
                place(ui, at(x, y, w, BTN_H), |ui| {
                    let resp = ComboBox::from_id_salt(id)
                        .width(w - 8.0)
                        .selected_text(if *val == GRID_AUTO {
                            GRID_AUTO_LABEL.to_string()
                        } else {
                            val.to_string()
                        })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(val, GRID_AUTO, GRID_AUTO_LABEL);
                            for n in GRID_LINES_MIN..=GRID_LINES_MAX {
                                ui.selectable_value(val, n, n.to_string());
                            }
                        });
                    hint(resp.response, tip);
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
        if button(
            ui,
            at(bx, y, half_w, BTN_H),
            "データ整理",
            "読み込んだデータの一覧から、結合や削除をする",
        ) && self.check_can_manage()
        {
            self.modal = Some(Modal::data_manage());
        }
        let clear_x = bx + half_w + col3_gap;
        if button(
            ui,
            at(clear_x, y, bw - half_w - col3_gap, BTN_H),
            "データクリア",
            "読み込んだデータをすべて消して、最初の状態に戻す",
        ) {
            self.clear_data();
        }
        y += BTN_H + 4.0;
        if button(
            ui,
            at(c1, y, col3_w, BTN_H),
            "表示設定",
            "グラフの色、時刻の書式、画面の明るさなどを変える",
        ) {
            self.modal = Some(Modal::display_settings(&self.settings));
        }
        if button(
            ui,
            at(c2, y, col3_w, BTN_H),
            "スケールリセット",
            "拡大や移動を戻して、データ全体を表示する",
        ) {
            self.reset_view();
        }
        if button(
            ui,
            at(c3, y, col3_w3, BTN_H),
            "グラフ高さリセット",
            "境目のドラッグで変えた高さを、均等に戻す",
        ) {
            self.reset_heights();
        }
        y += BTN_H + 10.0;

        // 外れ値の倍率・超過区間ジャンプ
        {
            const SIGMA: &str = "「外」の判定の幅。平均から「この値 × 標準偏差」より離れると外れ値";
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
                SIGMA,
            );
            let resp = place(ui, at(edit_x, y, edit_w, BTN_H), |ui| {
                let resp =
                    ui.add(TextEdit::singleline(&mut self.sigma_text).desired_width(edit_w - 8.0));
                hint(resp, SIGMA)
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
                "＜前の超過区間",
                "しきい値を超えた区間を、今の表示より前へ探して移動（Ctrl+←）",
            ) {
                self.jump_threshold(false);
            }
            if button(
                ui,
                at(next_x, y, jump_w, BTN_H),
                "次の超過区間＞",
                "しきい値を超えた区間を、今の表示より後へ探して移動（Ctrl+→）",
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
            const DIFF: &str = "2つのグラフの値の差（A − B）を、紫の線でグラフ1に描く";
            place(ui, at(bx, y, chk_w, BTN_H), |ui| {
                let resp = ui.add(Checkbox::new(
                    &mut self.diff_enabled,
                    "差分表示(A-B)をグラフ1に重ねる",
                ));
                hint(resp, DIFF)
            });
            for (x, w, val, prefix, id, tip) in [
                (
                    ax,
                    cmb_w,
                    &mut self.diff_a,
                    "A",
                    "diff_a",
                    "差分の引かれる側（A）のグラフ",
                ),
                (
                    bxx,
                    cmb_w + 2.0,
                    &mut self.diff_b,
                    "B",
                    "diff_b",
                    "差分の引く側（B）のグラフ",
                ),
            ] {
                place(ui, at(x, y, w, BTN_H), |ui| {
                    let resp = ComboBox::from_id_salt(id)
                        .width(w - 8.0)
                        .selected_text(format!("{prefix}:グラフ{}", *val + 1))
                        .show_ui(ui, |ui| {
                            for n in 0..MAX_GRAPHS {
                                ui.selectable_value(val, n, format!("{prefix}:グラフ{}", n + 1));
                            }
                        });
                    hint(resp.response, tip);
                });
            }
        }
        y += BTN_H + 12.0;

        // 別窓ツール
        const SCATTER: &str = "2つの列の関係を点で表示する別の窓を開く";
        const HISTOGRAM: &str = "値のばらつきを棒グラフで表示する別の窓を開く";
        const FFT: &str = "周波数の成分を表示する別の窓を開く";
        if button(ui, at(c1, y, col3_w, BTN_H), "散布図", SCATTER) {
            self.open_sub(SubKind::Scatter);
        }
        if button(ui, at(c2, y, col3_w, BTN_H), "ヒストグラム", HISTOGRAM) {
            self.open_sub(SubKind::Histogram);
        }
        if button(ui, at(c3, y, col3_w3, BTN_H), "FFT", FFT) {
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
            if button(
                ui,
                at(csv_x, y, csv_w, BTN_H),
                "CSV(表示グラフ)",
                "表示中のグラフの、今見えている範囲をCSVでデスクトップに保存",
            ) {
                self.export_data(true, ExportScope::VisibleGraphs);
            }
            if button(
                ui,
                at(tsv_x, y, tsv_w, BTN_H),
                "TSV(表示グラフ)",
                "表示中のグラフの、今見えている範囲をTSVでデスクトップに保存",
            ) {
                self.export_data(false, ExportScope::VisibleGraphs);
            }
            if button(
                ui,
                at(bmp_x, y, bmp_w, BTN_H),
                "BMP保存",
                "グラフの画像をデスクトップに保存",
            ) {
                self.request_capture(CaptureTarget::Main, CaptureAction::Bmp, self.graph_area);
            }
            if button(
                ui,
                at(clip_x, y, clip_w, BTN_H),
                "クリップボード転送",
                "グラフの画像をコピー（他のアプリに貼り付けられる）",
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
        if button(ui, at(y), "▶", "操作パネルを開く（Ctrl+B）") {
            self.panel_open = true;
        }
        y += BTN_H + 12.0;
        if button(ui, at(y), "縮尺", "スケールリセット：データ全体を表示する")
        {
            self.reset_view();
        }
        y += BTN_H + 4.0;
        if button(ui, at(y), "高さ", "グラフ高さリセット：高さを均等に戻す") {
            self.reset_heights();
        }
        y += BTN_H + 12.0;
        for (text, kind, tip) in [
            ("散布", SubKind::Scatter, "散布図の窓を開く"),
            ("ヒスト", SubKind::Histogram, "ヒストグラムの窓を開く"),
            ("FFT", SubKind::Fft, "FFTの窓を開く"),
        ] {
            if button(ui, at(y), text, tip) {
                self.open_sub(kind);
            }
            y += BTN_H + 4.0;
        }
        y += 8.0;
        if button(ui, at(y), "BMP", "グラフの画像をデスクトップに保存") {
            self.request_capture(CaptureTarget::Main, CaptureAction::Bmp, self.graph_area);
        }
        y += BTN_H + 4.0;
        if button(ui, at(y), "コピー", "グラフの画像をコピー") {
            self.request_capture(
                CaptureTarget::Main,
                CaptureAction::Clipboard,
                self.graph_area,
            );
        }
    }
}
