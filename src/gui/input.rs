//! グラフ領域の描画とマウス・キー操作

use super::app::{App, PanDrag, ResizeDrag};
use super::dialogs::Modal;
use super::graph::{
    self, Canvas, GRAPH_BOUNDARY_HIT_PX, GRAPH_ROW_MIN_PX, column_count, column_of, column_rect,
    column_x_range, draw_all_graphs, graph_index_at, plot_rect, row_rect, row_y_range,
};
use super::state::{
    WHEEL_ZOOM_STEP_MAX, WHEEL_ZOOM_STEP_MIN, alone_beside, compact_columns, merge_graph,
    place_graph, place_in_new_column, used_columns,
};
use super::{platform, win32};
use egui::{CursorIcon, Key, PointerButton, Pos2, Rect, Sense, Ui};
use hayanami::core::stats::{RectF, build_stats_text, calculate_selection_stats};

/// キーボードの矢印 1 回で動かす表示幅の割合
const KEY_PAN_STEP_RATIO: f64 = 0.10;
/// 列の右端のこの割合へ落とすと、すぐ右に新しい列を作る
const NEW_COLUMN_ZONE: f32 = 0.2;

/// つまんだグラフを落とす先の列（左から何番目か）
#[derive(Clone, Copy)]
enum DropColumn {
    /// 今ある列へ入れる
    Into(usize),
    /// この番号の新しい列を作る
    New(usize),
}

impl App {
    /// グラフ gi のプロット領域の幅
    fn plot_width(&self, gi: usize) -> f32 {
        let row = self.row_of(gi);
        plot_rect(row).width().trunc()
    }

    /// 位置 p にあるグラフの番号
    fn graph_at(&self, p: Pos2) -> usize {
        graph_index_at(self.graph_area, p, &self.graphs, self.graph_count)
    }

    /// 境界線の近くなら手前側の可視グラフ番号（同じ列の中の境界だけ）
    fn hit_boundary(&self, pt: Pos2) -> Option<usize> {
        if self.graph_count < 2 || !self.graph_area.contains(pt) {
            return None;
        }
        let col = column_of(&self.graphs, self.graph_count, self.graph_at(pt));
        let gh = self.graph_area.height();
        let mut prev: Option<usize> = None;
        for i in 0..self.graph_count {
            if !self.graphs[i].is_visible(i) || column_of(&self.graphs, self.graph_count, i) != col
            {
                continue;
            }
            if let Some(p) = prev {
                let (_, bottom) = row_y_range(gh, p, &self.graphs, self.graph_count);
                let by = self.graph_area.top() + bottom;
                if pt.y >= by - GRAPH_BOUNDARY_HIT_PX && pt.y <= by + GRAPH_BOUNDARY_HIT_PX {
                    return Some(p);
                }
            }
            prev = Some(i);
        }
        None
    }

    /// 同じ列で次に表示されているグラフ
    fn next_visible(&self, from: usize) -> usize {
        let col = column_of(&self.graphs, self.graph_count, from);
        (from + 1..self.graph_count)
            .find(|&i| {
                self.graphs[i].is_visible(i) && column_of(&self.graphs, self.graph_count, i) == col
            })
            .unwrap_or(from)
    }

    /// 並べ替えのつまみが出ているグラフ（表示中のグラフが 2 つ以上のとき）
    fn handle_graphs(&self) -> Vec<usize> {
        let v: Vec<usize> = (0..self.graph_count)
            .filter(|&i| self.graphs[i].is_visible(i))
            .collect();
        if v.len() < 2 || self.sources.is_empty() {
            Vec::new()
        } else {
            v
        }
    }

    fn row_of(&self, gi: usize) -> Rect {
        row_rect(self.graph_area, gi, &self.graphs, self.graph_count)
    }

    fn hit_handle(&self, p: Pos2) -> Option<usize> {
        self.handle_graphs()
            .into_iter()
            .find(|&gi| graph::handle_rect(self.row_of(gi)).contains(p))
    }

    /// 落とした位置の列。各列の右端は「すぐ右の新しい列」
    fn drop_column(&self, from: usize, p: Pos2) -> DropColumn {
        let a = self.graph_area;
        let n = column_count(&self.graphs, self.graph_count);
        let col = (0..n)
            .find(|&c| p.x < a.left() + column_x_range(a.width(), c, n).1)
            .unwrap_or(n - 1);
        let (l, r) = column_x_range(a.width(), col, n);
        if p.x >= a.left() + r - (r - l) * NEW_COLUMN_ZONE
            && !alone_beside(&self.graphs[..self.graph_count], from, col + 1)
        {
            DropColumn::New(col + 1)
        } else {
            DropColumn::Into(col)
        }
    }

    /// 列 col の y の位置へ落とすと、表示中の何番目の前に入るか。
    /// 戻り値は（番号, 挿入位置の線の y）。列が空なら末尾
    fn drop_target(&self, col: usize, y: f32) -> (usize, f32) {
        let v = self.handle_graphs();
        let mut line = self.graph_area.top();
        let mut last_in_col: Option<usize> = None;
        for (k, &gi) in v.iter().enumerate() {
            if column_of(&self.graphs, self.graph_count, gi) != col {
                continue;
            }
            let row = self.row_of(gi);
            if y < row.center().y {
                return (k, row.top());
            }
            line = row.bottom();
            last_in_col = Some(k);
        }
        (last_in_col.map_or(v.len(), |k| k + 1), line)
    }

    /// 行の中央付近（高さの中央 50%）に落とすと合体する相手。
    /// 先頭のグラフ・自分自身・新しい列への移動は合体の対象にしない
    fn merge_target(&self, from: usize, p: Pos2) -> Option<usize> {
        if from == 0 {
            return None;
        }
        let DropColumn::Into(col) = self.drop_column(from, p) else {
            return None;
        };
        self.handle_graphs().into_iter().find(|&gi| {
            let row = self.row_of(gi);
            gi != from
                && column_of(&self.graphs, self.graph_count, gi) == col
                && (p.y - row.center().y).abs() < row.height() / 4.0
        })
    }

    /// つまみを離した位置へグラフを移動する（行の中央なら合体、右端なら右の列へ）
    fn drop_graph(&mut self, from: usize, p: Pos2) {
        if !self.graph_area.contains(p) {
            return;
        }
        let count = self.graph_count;
        if let Some(to) = self.merge_target(from, p) {
            if merge_graph(&mut self.graphs[..count], from, to) {
                compact_columns(&mut self.graphs[..count]);
                self.view_changed = true;
            }
            return;
        }
        let moved = match self.drop_column(from, p) {
            DropColumn::New(at) => place_in_new_column(&mut self.graphs[..count], from, at),
            DropColumn::Into(col) => {
                let (to, _) = self.drop_target(col, p.y);
                // 画面上の列の番号を、グラフが持つ列の値にする
                let column = used_columns(&self.graphs[..count])
                    .get(col)
                    .copied()
                    .unwrap_or(0);
                place_graph(&mut self.graphs[..count], from, to, column)
            }
        };
        let Some(moved) = moved else {
            return;
        };
        compact_columns(&mut self.graphs[..count]);
        // 差分の指定は移動先のグラフを追う
        for d in [&mut self.diff_a, &mut self.diff_b] {
            if let Some(&n) = moved.get(*d) {
                *d = n;
            }
        }
        self.view_changed = true;
    }

    /// つまんでいるグラフを、半透明の小窓にしてマウスに付ける。
    /// 図形はつまんだ時に 1 回だけ作り、以後は位置をずらして使う（大きいデータでも重くしない）
    fn draw_ghost(&mut self, ctx: &egui::Context) {
        let (Some(from), Some(m)) = (self.reorder, self.mouse) else {
            if self.reorder.is_none() {
                self.ghost = None;
            }
            return;
        };
        let painter = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Tooltip,
            egui::Id::unique("drag_ghost"),
        ));
        if self.ghost.as_ref().is_none_or(|g| g.0 != from) {
            let row = self.row_of(from);
            let size = egui::vec2(row.width().min(360.0), row.height().clamp(80.0, 220.0));
            let rect = Rect::from_min_size(Pos2::ZERO, size);
            let mut caches = std::mem::take(&mut self.draw_caches);
            let shapes = {
                let st = self.draw_state();
                let mut c = Canvas::new(&painter);
                graph::draw_graph(&mut c, rect, &st, from, &mut caches);
                graph::draw_overlay_series(&mut c, rect, &st, from);
                c.frame(rect, super::theme::graph_border());
                c.shapes
            };
            self.draw_caches = caches;
            self.ghost = Some((from, size, shapes));
        }
        let Some((_, size, shapes)) = &self.ghost else {
            return;
        };
        // つまみを持っている位置に合わせ、グラフ領域の右と下からははみ出さない
        let a = self.graph_area;
        let pos = egui::pos2(
            (m.x - 10.0).min(a.right() - size.x),
            (m.y - 14.0).min(a.bottom() - size.y),
        );
        let mut painter = painter.with_clip_rect(Rect::from_min_size(pos, *size));
        painter.set_opacity(0.65);
        painter.extend(shapes.iter().map(|shape| {
            let mut shape = shape.clone();
            shape.translate(pos.to_vec2());
            shape
        }));
    }

    /// 2 つのグラフの横軸が同じ種類（日時どうし・行番号どうし）か。データがなければ同じ扱い
    fn same_axis(&self, a: usize, b: usize) -> bool {
        let st = self.draw_state();
        match (st.data_of(a), st.data_of(b)) {
            (Some(x), Some(y)) => x.is_row_axis() == y.is_row_axis(),
            _ => true,
        }
    }

    /// 日時同期：先頭グラフの表示範囲を全グラフへ
    pub fn sync_all_to_top(&mut self) {
        let Some((a, b)) = self.draw_state().range_with_fallback(0) else {
            return;
        };
        self.set_view_same_axis(0, a, b);
    }

    /// 基準グラフと横軸の種類が同じ全グラフの表示範囲をそろえる
    fn set_view_same_axis(&mut self, base: usize, a: f64, b: f64) {
        for gi in 0..self.graph_count {
            if self.same_axis(base, gi) {
                self.graphs[gi].view_min = a;
                self.graphs[gi].view_max = b;
            }
        }
    }

    /// 時間スケール同期：先頭グラフの表示幅を全グラフへ（各グラフの中心は維持）
    pub fn sync_all_scale_to_top(&mut self) {
        let Some((a, b)) = self.draw_state().range_with_fallback(0) else {
            return;
        };
        let span = b - a;
        if span <= 0.0 {
            return;
        }
        for gi in 0..self.graph_count {
            if let Some((ga, gb)) = self.draw_state().range_with_fallback(gi) {
                let c = (ga + gb) / 2.0;
                self.graphs[gi].view_min = c - span / 2.0;
                self.graphs[gi].view_max = c + span / 2.0;
            }
        }
    }

    /// 指定位置（グラフ幅に対する割合）を中心に factor 倍ズームする
    fn apply_zoom(&mut self, zoom_gi: usize, ratio: f64, factor: f64) {
        let st_range = |s: &Self, gi: usize| s.draw_state().range_with_fallback(gi);
        if self.sync_time {
            if let Some((a, b)) = st_range(self, zoom_gi) {
                let anchor = a + ratio * (b - a);
                let span = (b - a) * factor;
                let nmin = anchor - ratio * span;
                self.set_view_same_axis(zoom_gi, nmin, nmin + span);
            }
        } else if self.sync_timescale {
            if let Some((a, b)) = st_range(self, zoom_gi) {
                let anchor = a + ratio * (b - a);
                let span = (b - a) * factor;
                self.graphs[zoom_gi].view_min = anchor - ratio * span;
                self.graphs[zoom_gi].view_max = self.graphs[zoom_gi].view_min + span;
                for gi in 0..self.graph_count {
                    if gi == zoom_gi {
                        continue;
                    }
                    if let Some((ga, gb)) = st_range(self, gi) {
                        let c = (ga + gb) / 2.0;
                        self.graphs[gi].view_min = c - span / 2.0;
                        self.graphs[gi].view_max = c + span / 2.0;
                    }
                }
            }
        } else {
            for gi in 0..self.graph_count {
                if !self.sync_scale && gi != zoom_gi {
                    continue;
                }
                if let Some((a, b)) = st_range(self, gi) {
                    let anchor = a + ratio * (b - a);
                    let span = (b - a) * factor;
                    self.graphs[gi].view_min = anchor - ratio * span;
                    self.graphs[gi].view_max = self.graphs[gi].view_min + span;
                }
            }
        }
        self.view_changed = true;
    }

    fn zoom_factor(&self, zoom_in: bool, fine: bool) -> f64 {
        let step = if fine {
            self.settings.wheel_fine
        } else {
            self.settings.wheel_normal
        }
        .clamp(WHEEL_ZOOM_STEP_MIN, WHEEL_ZOOM_STEP_MAX);
        let shrink = 1.0 - f64::from(step) / 100.0;
        if zoom_in { shrink } else { 1.0 / shrink }
    }

    /// マウス位置から対象グラフと横位置の割合（グラフ外ならグラフ 1・中央）
    fn target_from_mouse(&self) -> (usize, f64) {
        match self.mouse {
            Some(m) => {
                let gi = self.graph_at(m);
                let pw = self.plot_width(gi);
                let ratio = if pw > 0.0 {
                    (f64::from(m.x - plot_rect(self.row_of(gi)).left()) / f64::from(pw))
                        .clamp(0.0, 1.0)
                } else {
                    0.5
                };
                (gi, ratio)
            }
            None => (0, 0.5),
        }
    }

    /// 超過区間ジャンプ
    pub fn jump_threshold(&mut self, forward: bool) {
        let gi = self.mouse.map_or(0, |m| self.graph_at(m));
        if gi >= self.graph_count {
            win32::beep();
            return;
        }
        let g = &self.graphs[gi];
        if g.th_upper.is_none() && g.th_lower.is_none() {
            win32::beep();
            return;
        }
        let (upper, lower) = (g.th_upper, g.th_lower);
        let st = self.draw_state();
        let Some((d, col)) = st.data_col(gi) else {
            win32::beep();
            return;
        };
        let Some((a, b)) = st.range_with_fallback(gi) else {
            win32::beep();
            return;
        };
        let span = b - a;
        let breach = |v: f64| upper.is_some_and(|u| v > u) || lower.is_some_and(|l| v < l);
        let vals = &d.cols[col];
        let found = if forward {
            let from = d.upper_bound(b);
            (from..d.count()).find(|&i| vals[i].is_finite() && breach(vals[i]))
        } else {
            let from = d.lower_bound(a);
            (0..from)
                .rev()
                .find(|&i| vals[i].is_finite() && breach(vals[i]))
        };
        let Some(i) = found else {
            win32::beep();
            return;
        };
        let ts = d.ts[i];
        let (nmin, nmax) = (ts - span / 2.0, ts + span / 2.0);
        if self.sync_time {
            self.set_view_same_axis(gi, nmin, nmax);
        } else {
            self.graphs[gi].view_min = nmin;
            self.graphs[gi].view_max = nmax;
        }
        self.view_changed = true;
    }

    /// キー操作
    fn handle_keys(&mut self, ui: &Ui) {
        let events = ui.input(|i| i.events.clone());
        for ev in events {
            let egui::Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } = ev
            else {
                continue;
            };
            match key {
                Key::Home => self.reset_view(),
                Key::ArrowLeft | Key::ArrowRight if modifiers.ctrl => {
                    self.jump_threshold(key == Key::ArrowRight);
                }
                Key::ArrowLeft | Key::ArrowRight => {
                    // マウスの左ドラッグと同じ向き（←キー＝波形が左へ）
                    let dir = if key == Key::ArrowLeft { 1.0 } else { -1.0 };
                    let (tgi, _) = self.target_from_mouse();
                    if self.sync_time {
                        if let Some((a, b)) = self.draw_state().range_with_fallback(tgi) {
                            let dt = (b - a) * KEY_PAN_STEP_RATIO * dir;
                            self.set_view_same_axis(tgi, a + dt, b + dt);
                        }
                    } else {
                        for gi in 0..self.graph_count {
                            if !self.sync_pan && gi != tgi {
                                continue;
                            }
                            if let Some((a, b)) = self.draw_state().range_with_fallback(gi) {
                                let dt = (b - a) * KEY_PAN_STEP_RATIO * dir;
                                self.graphs[gi].view_min = a + dt;
                                self.graphs[gi].view_max = b + dt;
                            }
                        }
                    }
                    self.view_changed = true;
                }
                // '+' はテンキー・メインキー（日本語配列の「;+」を含む）とも受け付ける
                Key::Plus | Key::Equals | Key::Semicolon | Key::Minus => {
                    let zoom_in = key != Key::Minus;
                    let (tgi, ratio) = self.target_from_mouse();
                    let f = self.zoom_factor(zoom_in, modifiers.shift);
                    self.apply_zoom(tgi, ratio, f);
                }
                _ => {}
            }
        }
    }

    /// 右ドラッグの選択範囲の統計を出す
    fn show_selection_stats(&mut self, gi: usize, a: Pos2, b: Pos2) {
        let sel = Rect::from_two_pos(a, b);
        if sel.width() < 2.0 || sel.height() < 2.0 || gi >= self.graph_count {
            self.right_drag = None;
            return;
        }
        let st = self.draw_state();
        let Some((d, col)) = st.data_col(gi) else {
            self.right_drag = None;
            platform::info_titled("選択したグラフにはデータが表示されていません", "情報");
            return;
        };
        let row = row_rect(self.graph_area, gi, &self.graphs, self.graph_count);
        let gr = plot_rect(row);
        let (t_min, t_max) = st.time_range(gi);
        let (v_min, v_max) = st.y_range(gi);
        let r = |r: Rect| RectF {
            left: f64::from(r.left()),
            top: f64::from(r.top()),
            right: f64::from(r.right()),
            bottom: f64::from(r.bottom()),
        };
        let Some(stats) =
            calculate_selection_stats(d, col, r(gr), r(sel), t_min, t_max, v_min, v_max)
        else {
            self.right_drag = None;
            platform::info_titled("選択範囲内にデータがありません", "情報");
            return;
        };
        let column = d.names[col].clone();
        let text = build_stats_text(gi + 1, &column, &stats);
        // ダイアログを閉じるまで選択矩形は残す（right_drag はダイアログ側で消す）
        self.modal = Some(Modal::stats(gi, column, text, stats));
    }

    /// グラフ領域（描画と操作）
    pub fn graph_area_ui(&mut self, ui: &mut Ui, modal_open: bool) {
        let area = ui.max_rect();
        self.graph_area = area;
        let resp = ui.interact(
            area,
            ui.make_persistent_id("graph_area"),
            Sense::click_and_drag(),
        );
        let painter = ui.painter_at(area);
        let ppp = ui.ctx().pixels_per_point();

        // --- 操作（描画より先に処理し、同じフレームで反映する） ---
        let hover = ui
            .input(|i| i.pointer.hover_pos())
            .filter(|p| area.contains(*p));
        self.mouse = if modal_open { None } else { hover };
        if !modal_open {
            self.handle_mouse(ui, &resp, area);
            if resp.clicked() || resp.drag_started() || resp.secondary_clicked() {
                self.graph_focused = true;
            }
            if ui.ctx().memory(|m| m.focused().is_some()) {
                self.graph_focused = false;
            }
            if self.graph_focused {
                self.handle_keys(ui);
            }
        }

        // --- 本体（変化がなければキャッシュを使う） ---
        let key = format!(
            "{area:?}{ppp}{:?}{:?}{:?}{:?}{}{}{}{}{}{}{}{:?}{}",
            self.sources
                .iter()
                .map(|s| (s.id, s.data.is_some()))
                .collect::<Vec<_>>(),
            &self.graphs[..self.graph_count],
            self.settings,
            self.overlay_mode,
            self.graph_count,
            self.outlier_sigma,
            self.diff_enabled,
            self.diff_a,
            self.diff_b,
            self.grid_x,
            self.grid_y,
            (),
            super::theme::is_dark()
        );
        let cached = self.shape_cache.as_ref().is_some_and(|(k, _)| *k == key);
        if !cached {
            let mut caches = std::mem::take(&mut self.draw_caches);
            let shapes = {
                let st = self.draw_state();
                let mut c = Canvas::new(&painter);
                draw_all_graphs(&mut c, area, &st, &mut caches);
                c.shapes
            };
            self.draw_caches = caches;
            self.shape_cache = Some((key, shapes));
        }
        if let Some((_, shapes)) = &self.shape_cache {
            painter.extend(shapes.iter().cloned());
        }

        // --- 毎フレーム重ねる要素（画像の取り込み中は描かない） ---
        if self.capture_pending.is_some_and(|c| c.target.is_none()) {
            return;
        }
        self.draw_ghost(ui.ctx());
        let st = self.draw_state();
        // 並べ替えのつまみと挿入位置
        for gi in self.handle_graphs() {
            let row = self.row_of(gi);
            let active = self.reorder == Some(gi)
                || (self.reorder.is_none()
                    && self
                        .mouse
                        .is_some_and(|m| graph::handle_rect(row).contains(m)));
            graph::draw_handle(&painter, row, active);
        }
        if let Some(from) = self.reorder
            && let Some(m) = self.mouse
        {
            if let Some(to) = self.merge_target(from, m) {
                graph::draw_merge_frame(&painter, self.row_of(to));
                return;
            }
            let col = match self.drop_column(from, m) {
                DropColumn::Into(col) => col,
                DropColumn::New(at) => {
                    // 新しい列になる範囲（左隣の列の右端）
                    let mut band = column_rect(area, at - 1, &self.graphs, self.graph_count);
                    band.min.x = band.max.x - band.width() * NEW_COLUMN_ZONE;
                    graph::draw_merge_frame(&painter, band);
                    return;
                }
            };
            let (to, y) = self.drop_target(col, m.y);
            let v = self.handle_graphs();
            // 動かしても並びも列も変わらない位置には線を出さない
            if v.iter().position(|&i| i == from).is_some_and(|k| {
                column_of(&self.graphs, self.graph_count, from) != col || (to != k && to != k + 1)
            }) {
                let cr = column_rect(area, col, &self.graphs, self.graph_count);
                graph::draw_insert_line(&painter, cr, y);
            }
            return;
        }
        if !self.sources.is_empty() {
            if let Some(m) = self.mouse {
                // 別の列の行には、同じ相対位置の縦線を引く
                let mrow = self.row_of(self.graph_at(m));
                for gi in 0..self.graph_count {
                    let row = row_rect(area, gi, &self.graphs, self.graph_count);
                    graph::draw_crosshair(&painter, row, row.left() + (m.x - mrow.left()));
                }
            }
            if let Some(c2) = self.cursor2 {
                for gi in 0..self.graph_count {
                    if let Some((a, b)) = st.range_with_fallback(gi) {
                        let row = row_rect(area, gi, &self.graphs, self.graph_count);
                        let pw = self.plot_width(gi);
                        let cx = plot_rect(row).left()
                            + ((c2 - a) / (b - a) * f64::from(pw)).trunc() as f32;
                        graph::draw_cursor2(&painter, row, cx);
                    }
                }
            }
            if let Some(m) = self.mouse
                && let Some(tip) = graph::tooltip_text(&st, area, m, self.cursor2)
            {
                // 左パネルの上にはみ出してもよいよう、最前面の層に描く
                let layer =
                    egui::LayerId::new(egui::Order::Tooltip, ui.make_persistent_id("graph_tip"));
                let tp = ui.ctx().layer_painter(layer);
                graph::draw_tooltip(&tp, ui.ctx().content_rect(), m, &tip);
            }
        }
        if let Some((_, a, b)) = self.right_drag {
            graph::draw_selection(&painter, Rect::from_two_pos(a, b));
        }
    }

    fn handle_mouse(&mut self, ui: &Ui, resp: &egui::Response, area: Rect) {
        let (pointer, press_origin, wheel_events, shift) = ui.input(|i| {
            (
                i.pointer.interact_pos(),
                i.pointer.press_origin(),
                i.events
                    .iter()
                    .filter_map(|e| match e {
                        egui::Event::MouseWheel { delta, .. } => Some(*delta),
                        _ => None,
                    })
                    .collect::<Vec<_>>(),
                i.modifiers.shift,
            )
        });

        // カーソルの形（境界線の上なら上下の矢印）
        if self.resize.is_some()
            || (self.mouse.is_some_and(|m| self.hit_boundary(m).is_some()) && self.drag.is_none())
        {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeVertical);
        }

        // つまみの上と並べ替え中は手の形にする
        if self.reorder.is_some() {
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        } else if self.drag.is_none()
            && self.resize.is_none()
            && self.mouse.is_some_and(|m| self.hit_handle(m).is_some())
        {
            ui.ctx().set_cursor_icon(CursorIcon::Grab);
        }

        // 左ボタン：並べ替え、境界線ドラッグ（高さ配分）またはパン
        if resp.drag_started_by(PointerButton::Primary)
            && let Some(p) = press_origin
        {
            if let Some(gi) = self.hit_handle(p) {
                self.reorder = Some(gi);
            } else if let Some(i) = self.hit_boundary(p) {
                let j = self.next_visible(i);
                let gh = area.height();
                let (ta, _) = row_y_range(gh, i, &self.graphs, self.graph_count);
                let (_, bb) = row_y_range(gh, j, &self.graphs, self.graph_count);
                self.resize = Some(ResizeDrag {
                    i,
                    j,
                    top: ta,
                    bottom: bb,
                });
            } else {
                let st = self.draw_state();
                let start = (0..self.graph_count)
                    .map(|gi| st.range_with_fallback(gi))
                    .collect();
                self.drag = Some(PanDrag {
                    start_x: p.x,
                    gi: self.graph_at(p),
                    start,
                });
            }
        }
        if let (Some(rz), Some(p)) = (&self.resize, pointer) {
            let mut nb = p.y - area.top();
            nb = nb
                .max(rz.top + GRAPH_ROW_MIN_PX)
                .min(rz.bottom - GRAPH_ROW_MIN_PX);
            let pair = self.graphs[rz.i].height_ratio + self.graphs[rz.j].height_ratio;
            let total = rz.bottom - rz.top;
            if total > 0.0 {
                let frac = f64::from((nb - rz.top) / total);
                let (i, j) = (rz.i, rz.j);
                self.graphs[i].height_ratio = pair * frac;
                self.graphs[j].height_ratio = pair * (1.0 - frac);
            }
        } else if let (Some(dr), Some(p)) = (&self.drag, pointer)
            && area.contains(p)
        {
            let dx = f64::from(p.x - dr.start_x);
            let pw = f64::from(self.plot_width(dr.gi));
            if pw > 0.0 {
                let mut updates = Vec::new();
                if self.sync_time {
                    if let Some(Some((a, b))) = dr.start.get(dr.gi) {
                        let dt = (b - a) * (-dx) / pw;
                        for gi in 0..self.graph_count {
                            updates.push((gi, a + dt, b + dt));
                        }
                    }
                } else {
                    for gi in 0..self.graph_count {
                        if !self.sync_pan && gi != dr.gi {
                            continue;
                        }
                        if let Some(Some((a, b))) = dr.start.get(gi)
                            && b > a
                        {
                            let dt = (b - a) * (-dx) / pw;
                            updates.push((gi, a + dt, b + dt));
                        }
                    }
                }
                for (gi, a, b) in updates {
                    self.graphs[gi].view_min = a;
                    self.graphs[gi].view_max = b;
                }
                self.view_changed = true;
            }
        }
        // Esc で並べ替えを取りやめる
        if ui.input(|i| i.key_pressed(Key::Escape)) {
            self.reorder = None;
        }
        if ui.input(|i| i.pointer.primary_released()) {
            if let Some(from) = self.reorder.take()
                && let Some(p) = pointer
            {
                self.drop_graph(from, p);
            }
            self.drag = None;
            self.resize = None;
        }

        // 右ドラッグ：統計の範囲選択
        if resp.drag_started_by(PointerButton::Secondary)
            && let Some(p) = press_origin
        {
            self.right_drag = Some((self.graph_at(p), p, p));
        }
        if self.modal.is_none()
            && let (Some((gi, a, _)), Some(p)) = (self.right_drag, pointer)
        {
            if ui.input(|i| i.pointer.secondary_down()) {
                self.right_drag = Some((gi, a, p));
            } else {
                self.right_drag = Some((gi, a, p));
                self.show_selection_stats(gi, a, p);
            }
        }

        // 中クリック：デュアルカーソルの基準点の固定/解除
        if resp.clicked_by(PointerButton::Middle)
            && let Some(p) = pointer
        {
            if self.cursor2.is_some() {
                self.cursor2 = None;
            } else {
                let gi = self.graph_at(p);
                let pw = self.plot_width(gi);
                if let Some((a, b)) = self.draw_state().range_with_fallback(gi)
                    && pw > 0.0
                {
                    let rel = (p.x - plot_rect(self.row_of(gi)).left()).trunc();
                    self.cursor2 = Some(a + f64::from(rel) / f64::from(pw) * (b - a));
                }
            }
        }

        // ホイール：ズーム（1 回転ごとに 1 段）
        if let Some(m) = self.mouse {
            for d in wheel_events {
                let dz = if d.y != 0.0 { d.y } else { d.x };
                if dz == 0.0 {
                    continue;
                }
                let gi = self.graph_at(m);
                let pw = self.plot_width(gi);
                if pw <= 0.0 {
                    continue;
                }
                let ratio = (f64::from(m.x - plot_rect(self.row_of(gi)).left()) / f64::from(pw))
                    .clamp(0.0, 1.0);
                let f = self.zoom_factor(dz > 0.0, shift);
                self.apply_zoom(gi, ratio, f);
            }
        }
    }
}
