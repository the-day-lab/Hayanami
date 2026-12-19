//! グラフ領域の描画とマウス・キー操作

use super::app::{App, CaptureAction, PanDrag, ResizeDrag};
use super::column_list::Place;
use super::dialogs::Modal;
use super::graph::{
    self, Canvas, GRAPH_BOUNDARY_HIT_PX, GRAPH_ROW_MIN_PX, column_at, column_count, column_of,
    column_rect, column_x_range, draw_all_graphs, graph_index_at, row_rect, row_y_range,
    visible_in_column,
};
use super::state::{
    WHEEL_ZOOM_STEP_MAX, WHEEL_ZOOM_STEP_MIN, add_mark, alone_beside, compact_columns, merge_graph,
    place_graph, place_in_new_column, split_graph, used_columns,
};
use super::subwin::CaptureTarget;
use super::subwin::SubKind;
use super::{platform, win32};
use egui::{CursorIcon, Key, PointerButton, Pos2, Rect, Sense, Ui};
use hayanami::core::stats::{RectF, build_stats_text, calculate_selection_stats};
use hayanami::tr;

/// キーボードの矢印 1 回で動かす表示幅の割合
const KEY_PAN_STEP_RATIO: f64 = 0.10;
/// 列の右端のこの割合へ落とすと、すぐ右に新しい列を作る
const NEW_COLUMN_ZONE: f32 = 0.2;

/// これより狭くは拡大しない（時刻はミリ秒の実数。狭すぎると両端が同じ値になり、全体表示に戻る）
const MIN_VIEW_SPAN_MS: f64 = 0.01;

/// 範囲 (a, b) を、左から ratio の位置を動かさずに factor 倍にする
fn zoomed((a, b): (f64, f64), ratio: f64, factor: f64) -> (f64, f64) {
    let anchor = a + ratio * (b - a);
    let span = ((b - a) * factor).max(MIN_VIEW_SPAN_MS);
    let min = anchor - ratio * span;
    (min, min + span)
}

/// つまんだグラフを落とす先の列（左から何番目か）
#[derive(Clone, Copy)]
enum DropColumn {
    /// 今ある列へ入れる
    Into(usize),
    /// この番号の新しい列を作る
    New(usize),
}

impl App {
    /// グラフ gi のプロット領域
    fn plot_area(&self, gi: usize) -> Rect {
        self.draw_state().plot_of(gi, self.row_of(gi))
    }

    /// グラフ gi のプロット領域の幅
    fn plot_width(&self, gi: usize) -> f32 {
        self.plot_area(gi).width().trunc()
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
        for i in visible_in_column(&self.graphs, self.graph_count, col) {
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
        visible_in_column(&self.graphs, self.graph_count, col)
            .find(|&i| i > from)
            .unwrap_or(from)
    }

    /// 表示中のグラフの番号
    fn visible_graphs(&self) -> Vec<usize> {
        (0..self.graph_count)
            .filter(|&i| self.graphs[i].is_frame(i))
            .collect()
    }

    /// 並べ替えのつまみが出ているグラフ（表示中のグラフが 2 つ以上のとき）
    fn handle_graphs(&self) -> Vec<usize> {
        let v = self.visible_graphs();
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

    /// p が列の左右の端なら、そこにできる新しい列（左から何番目か）と、その印の帯。
    /// 左端は「すぐ左」、右端は「すぐ右」の新しい列（つまみのドラッグと列一覧からのドラッグで共通）
    fn new_column_zone(&self, p: Pos2) -> Option<(usize, Rect)> {
        let a = self.graph_area;
        let n = column_count(&self.graphs, self.graph_count);
        let col = column_at(a, p.x, n);
        let (l, r) = column_x_range(a.width(), col, n);
        let (l, r) = (a.left() + l, a.left() + r);
        let zone = (r - l) * NEW_COLUMN_ZONE;
        let band = |x0: f32, x1: f32| Rect::from_x_y_ranges(x0..=x1, a.y_range());
        if p.x < l + zone {
            Some((col, band(l, l + zone)))
        } else if p.x >= r - zone {
            Some((col + 1, band(r - zone, r)))
        } else {
            None
        }
    }

    /// 落とした位置の列。各列の左右の端は「すぐ左・右の新しい列」
    /// （自分だけの列のすぐ隣へ動かしても変わらないので、その時は今の列のまま）
    fn drop_column(&self, from: usize, p: Pos2) -> DropColumn {
        match self.new_column_zone(p) {
            Some((at, _))
                if !self.graphs[from].is_frame(from)
                    || !alone_beside(&self.graphs[..self.graph_count], from, at) =>
            {
                DropColumn::New(at)
            }
            _ => {
                let n = column_count(&self.graphs, self.graph_count);
                DropColumn::Into(column_at(self.graph_area, p.x, n))
            }
        }
    }

    /// 列 col の y の位置へ落とすと、表示中の何番目の前に入るか。
    /// 戻り値は（番号, 挿入位置の線の y）。列が空なら末尾
    fn drop_target(&self, col: usize, y: f32) -> (usize, f32) {
        let v = self.visible_graphs();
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
        self.visible_graphs().into_iter().find(|&gi| {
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
        if !self.graphs[from].is_frame(from) {
            self.drop_split(from, p);
            return;
        }
        if self.split_drag {
            // 別の枠も出ているグラフ：元の重ね先へ戻したら何もせず、それ以外は重ねを外して動かす
            if self.merge_target(from, p) == Some(self.graphs[from].overlay_to) {
                return;
            }
            if self.merge_target(from, p).is_none() && self.frames_full() {
                return;
            }
            self.graphs[from].overlay = false;
        }
        if let Some(to) = self.merge_target(from, p) {
            if merge_graph(&mut self.graphs[..count], from, to) {
                compact_columns(&mut self.graphs[..count]);
                // 選んでいたグラフを重ねたら、重ね先を選ぶ
                self.follow_selection(|s| Some(if s == from { to } else { s }));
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
        if let Some(moved) = moved {
            self.after_move(&moved);
        }
    }

    /// 並べ替えのあとの後始末
    pub(super) fn after_move(&mut self, moved: &[usize]) {
        compact_columns(&mut self.graphs[..self.graph_count]);
        // 差分の指定と選んでいるグラフは移動先のグラフを追う
        for d in [&mut self.diff_a, &mut self.diff_b] {
            if let Some(&n) = moved.get(*d) {
                *d = n;
            }
        }
        self.follow_selection(|s| Some(moved.get(s).copied().unwrap_or(s)));
    }

    /// 見出しから持ち出した、重ねて隠れているグラフを離す。
    /// 別のグラフの中央なら重ね先を移し、それ以外は独立させてその位置に置く
    fn drop_split(&mut self, from: usize, p: Pos2) {
        let count = self.graph_count;
        if let Some(to) = self.merge_target(from, p) {
            self.graphs[from].overlay_to = to;
            return;
        }
        if self.frames_full() {
            return;
        }
        // 重ね先で見えていた範囲のまま独立させる
        let zoomed = {
            let to = &self.graphs[self.graphs[from].overlay_to];
            to.view_max > to.view_min
        };
        let range = self.draw_state().effective_range(from);
        if let Some((a, b)) = range.filter(|_| zoomed) {
            self.graphs[from].set_view(a, b);
        }
        let target_column = self.graphs[self.graphs[from].overlay_to].column;
        match self.drop_column(from, p) {
            DropColumn::Into(col) => {
                let (k, _) = self.drop_target(col, p.y);
                let column = used_columns(&self.graphs[..count])
                    .get(col)
                    .copied()
                    .unwrap_or(0);
                if let Some(moved) = split_graph(&mut self.graphs[..count], from, k, column) {
                    self.after_move(&moved);
                }
            }
            DropColumn::New(at) => {
                let g = &mut self.graphs[from];
                (g.overlay, g.column) = (false, target_column);
                if let Some(moved) = place_in_new_column(&mut self.graphs[..count], from, at) {
                    self.after_move(&moved);
                }
            }
        }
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
            // 重ねて隠れているグラフには行がないので、重ね先の大きさを使う
            let g = &self.graphs[from];
            let row = self.row_of(if g.is_frame(from) { from } else { g.overlay_to });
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
        match (st.axis_data(a), st.axis_data(b)) {
            (Some(x), Some(y)) => x.is_row_axis() == y.is_row_axis(),
            _ => true,
        }
    }

    /// 日時同期：先頭グラフの表示範囲を全グラフへ
    pub fn sync_all_to_top(&mut self) {
        let Some((a, b)) = self.draw_state().axis_range(0) else {
            return;
        };
        self.set_view_same_axis(0, a, b);
    }

    /// 基準グラフと横軸の種類が同じ全グラフの表示範囲をそろえる
    pub(super) fn set_view_same_axis(&mut self, base: usize, a: f64, b: f64) {
        for gi in 0..self.graph_count {
            if self.same_axis(base, gi) {
                self.graphs[gi].set_view(a, b);
            }
        }
    }

    /// 中心を変えずに、表示幅を span にする
    fn set_span_keep_center(&mut self, gi: usize, span: f64) {
        if let Some((a, b)) = self.draw_state().range_with_fallback(gi) {
            let c = (a + b) / 2.0;
            self.graphs[gi].set_view(c - span / 2.0, c + span / 2.0);
        }
    }

    /// 時間スケール同期：先頭グラフの表示幅を全グラフへ（各グラフの中心は維持）
    pub fn sync_all_scale_to_top(&mut self) {
        let Some((a, b)) = self.draw_state().axis_range(0) else {
            return;
        };
        let span = b - a;
        if span <= 0.0 {
            return;
        }
        for gi in 0..self.graph_count {
            self.set_span_keep_center(gi, span);
        }
    }

    /// 指定位置（グラフ幅に対する割合）を中心に factor 倍ズームする
    fn apply_zoom(&mut self, zoom_gi: usize, ratio: f64, factor: f64) {
        // XY 表示の上では、時刻の拡大・移動をしない
        if self.draw_state().xy(zoom_gi).is_some() {
            return;
        }
        let range = |s: &Self, gi: usize| s.draw_state().range_with_fallback(gi);
        if self.sync_time {
            if let Some(r) = range(self, zoom_gi) {
                let (a, b) = zoomed(r, ratio, factor);
                self.set_view_same_axis(zoom_gi, a, b);
            }
        } else if self.sync_timescale {
            if let Some(r) = range(self, zoom_gi) {
                let (a, b) = zoomed(r, ratio, factor);
                let span = b - a;
                self.graphs[zoom_gi].set_view(a, b);
                for gi in (0..self.graph_count).filter(|&gi| gi != zoom_gi) {
                    self.set_span_keep_center(gi, span);
                }
            }
        } else {
            for gi in 0..self.graph_count {
                if !self.sync_scale && gi != zoom_gi {
                    continue;
                }
                if let Some(r) = range(self, gi) {
                    let (a, b) = zoomed(r, ratio, factor);
                    self.graphs[gi].set_view(a, b);
                }
            }
        }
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

    /// グラフ gi の横位置 x が、プロット領域の左から何割の所か（領域に幅がなければ None）
    fn plot_ratio(&self, gi: usize, x: f32) -> Option<f64> {
        let plot = self.plot_area(gi);
        let pw = plot.width().trunc();
        (pw > 0.0).then(|| (f64::from(x - plot.left()) / f64::from(pw)).clamp(0.0, 1.0))
    }

    /// マウス位置から対象グラフと横位置の割合（グラフ外ならグラフ 1・中央）
    fn target_from_mouse(&self) -> (usize, f64) {
        match self.mouse {
            Some(m) => {
                let gi = self.graph_at(m);
                (gi, self.plot_ratio(gi, m.x).unwrap_or(0.5))
            }
            None => (0, 0.5),
        }
    }

    /// 画面の位置が指す時刻（グラフの枠の外は None）
    fn time_at(&self, p: Pos2) -> Option<f64> {
        let gi = self.graph_at(p);
        if self.draw_state().xy(gi).is_some() {
            return None;
        }
        let plot = self.plot_area(gi);
        let (a, b) = self.draw_state().axis_range(gi)?;
        let ratio = self.plot_ratio(gi, p.x)?;
        plot.contains(p).then_some(a + ratio * (b - a))
    }

    /// 指定した位置の時刻に目印を足す
    fn add_mark_at(&mut self, p: Option<Pos2>) {
        let Some(ts) = p.and_then(|p| self.time_at(p)) else {
            win32::beep();
            return;
        };
        let n = add_mark(&mut self.marks, ts, String::new()) + 1;
        self.status = tr!(
            format!("目印 {n} を追加しました（操作 → 目印の一覧 でメモを書けます）"),
            format!("Added mark {n} (Actions > Marks to add a note)")
        );
    }

    /// 超過区間ジャンプ
    pub fn jump_threshold(&mut self, forward: bool) {
        // キーはマウスの下のグラフ、パネルのボタンは選んでいるグラフ（どちらもなければグラフ 1）
        let gi = self
            .mouse
            .map(|m| self.graph_at(m))
            .or(self.selected_graph())
            .unwrap_or(0);
        if gi >= self.graph_count {
            win32::beep();
            return;
        }
        let Some((ts, span)) = self.draw_state().next_breach(gi, forward) else {
            win32::beep();
            return;
        };
        let (nmin, nmax) = (ts - span / 2.0, ts + span / 2.0);
        if self.sync_time {
            self.set_view_same_axis(gi, nmin, nmax);
        } else {
            self.graphs[gi].set_view(nmin, nmax);
        }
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
                    if self.draw_state().xy(tgi).is_some() {
                        continue;
                    }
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
            platform::info_titled(
                tr!(
                    "選択したグラフにはデータが表示されていません",
                    "The selected graph shows no data"
                ),
                tr!("情報", "Information"),
            );
            return;
        };
        let row = row_rect(self.graph_area, gi, &self.graphs, self.graph_count);
        let gr = st.plot_of(gi, row);
        let (t_min, t_max) = st.time_range(gi);
        let (v_min, v_max) = st.y_range(gi);
        let r = |r: Rect| RectF {
            left: f64::from(r.left()),
            top: f64::from(r.top()),
            right: f64::from(r.right()),
            bottom: f64::from(r.bottom()),
        };
        let log = self.graphs[gi].log_y;
        let scale: fn(f64) -> f64 = if log {
            |v| graph::scaled(v, true)
        } else {
            |v| v
        };
        let Some(stats) = calculate_selection_stats(
            d,
            col,
            r(gr),
            r(sel),
            t_min,
            t_max,
            scale(v_min),
            scale(v_max),
            scale,
        ) else {
            self.right_drag = None;
            platform::info_titled(
                tr!(
                    "選択範囲内にデータがありません",
                    "There is no data in the selected range"
                ),
                tr!("情報", "Information"),
            );
            return;
        };
        let column = super::state::with_unit(&d.names[col], self.draw_state().unit_of(gi));
        let text = build_stats_text(gi + 1, &column, &stats);
        // ダイアログを閉じるまで選択矩形は残す（right_drag はダイアログ側で消す）
        self.modal = Some(Modal::stats(gi, column, text, stats));
    }

    /// 列一覧からドラッグしている線を p に落としたときの置き場所と、その印
    /// （重ね・空の枠は枠を囲み、挿入は線を引く）
    fn list_drop_place(&self, p: Pos2) -> Option<(Place, Rect, Option<f32>)> {
        if !self.graph_area.contains(p) {
            return None;
        }
        let gi = self.graph_at(p);
        let row = self.row_of(gi);
        if self.empty_frame() == Some(gi) {
            return Some((Place::Fill(gi), row, None));
        }
        // 列の左右の端は、そのすぐ左・右の新しい列
        if let Some((at, band)) = self.new_column_zone(p) {
            return Some((Place::NewColumn(at), band, None));
        }
        // 上下の 4 分の 1 は間に挿入、真ん中は重ね
        let rel = (p.y - row.top()) / row.height().max(1.0);
        if (0.25..=0.75).contains(&rel) {
            return Some((Place::Overlay(gi), row, None));
        }
        let k = self.visible_graphs().iter().position(|&i| i == gi)?;
        let (to, y) = if rel < 0.25 {
            (k, row.top())
        } else {
            (k + 1, row.bottom())
        };
        let col = column_of(&self.graphs, self.graph_count, gi);
        let cr = column_rect(self.graph_area, col, &self.graphs, self.graph_count);
        let column = self.graphs[gi].column;
        Some((Place::Insert { to, column }, cr, Some(y)))
    }

    /// 列一覧からのドラッグ：落とす所の印、離したら置く、Esc で取りやめ
    fn handle_list_drop(&mut self, ui: &Ui, painter: &egui::Painter) {
        let Some((src, col)) = self.list_drag else {
            return;
        };
        let (pos, released) = ui.input(|i| (i.pointer.latest_pos(), i.pointer.primary_released()));
        if ui.input(|i| i.key_pressed(Key::Escape)) {
            self.list_drag = None;
            return;
        }
        let place = pos.and_then(|p| self.list_drop_place(p));
        if released {
            self.list_drag = None;
            if let Some((place, _, _)) = place {
                self.put_line(src, col, place);
            }
            return;
        }
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        match place {
            Some((_, r, Some(y))) => graph::draw_insert_line(painter, r, y),
            Some((_, r, None)) => graph::draw_merge_frame(painter, r),
            None => {}
        }
        // マウスに付ける列名
        if let Some(p) = pos
            && let Some(name) = self
                .sources
                .get(src)
                .and_then(|s| s.data.as_ref()?.names.get(col).cloned())
        {
            let layer = egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("list_drag"));
            let lp = ui.ctx().layer_painter(layer);
            let text = tr!(
                format!("ソース{} {name}", src + 1),
                format!("Src{} {name}", src + 1)
            );
            let galley = lp.layout_no_wrap(text, graph::ui_font(), super::theme::text());
            let r = Rect::from_min_size(
                p + egui::vec2(14.0, 10.0),
                galley.size() + egui::vec2(10.0, 6.0),
            );
            lp.rect_filled(r, 3.0, super::theme::tip_bg());
            lp.galley(r.min + egui::vec2(5.0, 3.0), galley, super::theme::text());
        }
    }

    /// グラフの右クリックメニュー（ドラッグせずに右クリックしたとき。右ドラッグは範囲の統計）
    fn graph_menu(&mut self, ui: &mut Ui) {
        let Some(p) = self.menu_pos else {
            return;
        };
        // 見出しの線の項目の上なら、その線を外せる
        if let Some(li) = self.draw_state().legend_line_at(self.graph_area, p) {
            let g = &self.graphs[li];
            let name = g
                .src
                .zip(g.col)
                .and_then(|(s, c)| {
                    let d = self.sources.get(s)?.data.as_ref()?;
                    Some(graph::line_label(li, s, d.names.get(c)?))
                })
                .unwrap_or_else(|| format!("G{}", li + 1));
            if ui
                .button(tr!(format!("{name} を外す"), format!("Remove {name}")))
                .clicked()
            {
                ui.close();
                self.remove_line(li);
                return;
            }
            ui.separator();
        }
        let gi = self.graph_at(p);
        let on_time = self.time_at(p).is_some();
        if ui
            .add_enabled(
                on_time,
                egui::Button::new(tr!("ここに目印を追加 (M)", "Add Mark Here (M)")),
            )
            .clicked()
        {
            ui.close();
            self.add_mark_at(Some(p));
        }
        if ui
            .add_enabled(
                gi < self.graph_count,
                egui::Button::new(tr!("条件で探す（→目印）", "Find Events (to marks)")),
            )
            .clicked()
        {
            ui.close();
            self.open_events(Some(gi));
        }
        if ui
            .add_enabled(
                self.can_trend(gi),
                egui::Button::new(tr!("近似線を重ねる…", "Add Trend Line...")),
            )
            .clicked()
        {
            ui.close();
            self.open_trend(gi);
        }
        if gi < self.graph_count {
            let log = &mut self.graphs[gi].log_y;
            if ui
                .checkbox(
                    log,
                    tr!(
                        format!("グラフ{} のY軸を対数にする", gi + 1),
                        format!("Logarithmic Y axis (Graph {})", gi + 1)
                    ),
                )
                .changed()
            {
                ui.close();
            }
        }
        self.x_axis_menu(ui, gi);
        self.all_x_axis_menu(ui);
        self.analysis_menu(ui, gi);
        ui.separator();
        if ui
            .button(tr!("全体を表示 (Home)", "Show All (Home)"))
            .clicked()
        {
            ui.close();
            self.reset_view();
        }
        if ui
            .button(tr!("表示範囲の指定 (Ctrl+G)", "Go to Time Range (Ctrl+G)"))
            .clicked()
        {
            ui.close();
            self.open_range_dialog();
        }
        ui.separator();
        if ui.button(tr!("PNG形式で保存", "Save as PNG")).clicked() {
            ui.close();
            self.request_capture(CaptureTarget::Main, CaptureAction::Png, self.graph_area);
        }
    }

    /// そのグラフの列を選んだ状態で、散布図・ヒストグラム・FFT の窓を開く
    fn analysis_menu(&mut self, ui: &mut Ui, gi: usize) {
        if gi >= self.graph_count {
            return;
        }
        let st = self.draw_state();
        let cols = st.drawn_columns(gi);
        let Some(&first) = cols.first() else {
            return;
        };
        // 散布図の軸は、XY 表示ならその横軸と縦軸、重ねていれば先の 2 本。
        // 1 本だけなら縦軸に入れて、横軸は窓で選ぶ
        let (x, y) = match (st.xy(gi), cols.get(1)) {
            (Some((_, xc, _)), _) => (Some((first.0, xc)), Some(first)),
            (None, Some(&second)) => (Some(first), Some(second)),
            (None, None) => (None, Some(first)),
        };
        ui.separator();
        let n = gi + 1;
        let items = [
            (
                SubKind::Histogram,
                tr!(
                    format!("グラフ{n} のヒストグラム"),
                    format!("Histogram (Graph {n})")
                ),
            ),
            (
                SubKind::Scatter,
                tr!(
                    format!("グラフ{n} の散布図"),
                    format!("Scatter Plot (Graph {n})")
                ),
            ),
            (
                SubKind::Fft,
                tr!(format!("グラフ{n} の FFT"), format!("FFT (Graph {n})")),
            ),
        ];
        for (kind, label) in items {
            if ui.button(label).clicked() {
                ui.close();
                if kind == SubKind::Scatter {
                    self.open_sub_with(kind, x, y);
                } else {
                    self.open_sub_with(kind, Some(first), None);
                }
            }
        }
    }

    /// 横軸の選択（時刻か、同じデータの列。列を選ぶと XY 表示）
    fn x_axis_menu(&mut self, ui: &mut Ui, gi: usize) {
        if gi >= self.graph_count {
            return;
        }
        let st = self.draw_state();
        let Some((data, _)) = st.data_col(gi) else {
            return;
        };
        let (data, allowed) = (data.clone(), st.xy_allowed(gi));
        let g = &mut self.graphs[gi];
        let (x_col, line) = (&mut g.x_col, &mut g.xy_line);
        let title = tr!(
            format!("グラフ{} の横軸", gi + 1),
            format!("X axis (Graph {})", gi + 1)
        );
        ui.add_enabled_ui(allowed, |ui| {
            ui.menu_button(title, |ui| {
                egui::ScrollArea::vertical()
                    .max_height(320.0)
                    .show(ui, |ui| {
                        // 列が多くてもすぐ届くよう、線の切り替えは一番上に置く
                        let mut chosen = ui.checkbox(line, t_xy_line()).changed();
                        ui.separator();
                        let time = tr!("時刻（標準）", "Time (default)");
                        chosen |= ui.radio_value(x_col, None, time).clicked();
                        for (c, name) in data.names.iter().enumerate() {
                            chosen |= ui.radio_value(x_col, Some(c), name).clicked();
                        }
                        if chosen {
                            ui.close();
                        }
                    });
            });
        })
        .response
        .on_disabled_hover_text(tr!(
            "重ね表示中のグラフは、時刻の横軸だけです",
            "Merged graphs always use the time axis"
        ));
    }

    /// 全グラフの横軸をまとめて変える。列は名前で対応づける
    pub(super) fn all_x_axis_menu(&mut self, ui: &mut Ui) {
        let st = self.draw_state();
        // 表示中のデータの列名（重複なし）と、今の横軸が全部同じならその値
        let mut names: Vec<String> = Vec::new();
        let mut current: Option<Option<Option<String>>> = None;
        for (gi, g) in self.graphs.iter().enumerate().take(self.graph_count) {
            let Some(d) = st.data_of(gi) else {
                continue;
            };
            for n in &d.names {
                if !names.contains(n) {
                    names.push(n.clone());
                }
            }
            if st.xy_allowed(gi) {
                let x = g.x_col.and_then(|c| d.names.get(c).cloned());
                current = match current {
                    None => Some(Some(x)),
                    Some(Some(first)) if first == x => Some(Some(x)),
                    _ => Some(None),
                };
            }
        }
        if names.is_empty() {
            return;
        }
        let current = current.flatten();
        let mut line = self.graphs[..self.graph_count].iter().all(|g| g.xy_line);
        ui.menu_button(
            tr!("すべてのグラフの横軸", "X axis (all graphs)"),
            |ui| {
                egui::ScrollArea::vertical()
                    .max_height(320.0)
                    .show(ui, |ui| {
                        if ui.checkbox(&mut line, t_xy_line()).changed() {
                            ui.close();
                            for g in &mut self.graphs {
                                g.xy_line = line;
                            }
                        }
                        ui.separator();
                        let time = tr!("時刻（標準）", "Time (default)");
                        if ui.radio(current == Some(None), time).clicked() {
                            ui.close();
                            self.set_all_x_axis(None);
                        }
                        for name in &names {
                            let on = current.as_ref().is_some_and(|c| c.as_ref() == Some(name));
                            if ui.radio(on, name).clicked() {
                                ui.close();
                                self.set_all_x_axis(Some(name));
                            }
                        }
                    });
            },
        );
    }

    /// 全グラフの横軸を name の列（None は時刻）にする。重ね表示中のグラフと、
    /// その列がないデータのグラフは変えない
    fn set_all_x_axis(&mut self, name: Option<&str>) {
        let mut missing = 0;
        let mut overlaid: Vec<usize> = Vec::new();
        for gi in 0..self.graph_count {
            let st = self.draw_state();
            if !st.xy_allowed(gi) {
                // 重ね表示中（重ねられた側と重ねる先の両方）。黙って飛ばすと変わらない理由が
                // 分からないので番号を知らせる。時刻へ戻すときは変える必要がないので知らせない
                if name.is_some() {
                    overlaid.push(gi + 1);
                }
                continue;
            }
            let found = st
                .data_of(gi)
                .and_then(|d| d.names.iter().position(|n| Some(n.as_str()) == name));
            if name.is_some() && found.is_none() {
                missing += usize::from(st.data_of(gi).is_some());
                continue;
            }
            self.graphs[gi].x_col = found;
        }
        let mut notes: Vec<String> = Vec::new();
        if !overlaid.is_empty() {
            let list = overlaid
                .iter()
                .map(usize::to_string)
                .collect::<Vec<_>>()
                .join(", ");
            notes.push(tr!(
                format!("グラフ {list} は重ね表示中のため変えていません"),
                format!("Graph {list}: overlaid, not changed")
            ));
        }
        if missing > 0 {
            notes.push(tr!(
                format!("{missing} 個のグラフには同じ名前の列がないため、横軸を変えていません"),
                format!("{missing} graphs have no column with that name and were not changed")
            ));
        }
        if !notes.is_empty() {
            self.status = notes.join(" / ");
        }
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
            // データがないうちはメニューを出さない
            if resp.secondary_clicked() && !self.sources.is_empty() {
                self.menu_pos = resp.interact_pointer_pos();
            }
            if !self.sources.is_empty() {
                resp.context_menu(|ui| self.graph_menu(ui));
            }
            // メニューを出している間は、ガイド線と吹き出しを出さない
            if resp.context_menu_opened() {
                self.mouse = None;
            }
            self.handle_mouse(ui, &resp, area);
            if resp.clicked() || resp.drag_started() || resp.secondary_clicked() {
                self.graph_focused = true;
            }
            // クリックしたグラフを選ぶ（操作パネルの欄がそのグラフに効く）。Ctrl を押しながらで足す・外す
            if resp.clicked()
                && let Some(p) = resp.interact_pointer_pos()
                && self.graph_count > 0
            {
                let add = ui.input(|i| i.modifiers.command);
                self.select_graph(self.graph_at(p), add);
            }
            if ui.ctx().memory(|m| m.focused().is_some()) {
                self.graph_focused = false;
            }
            if self.graph_focused {
                self.handle_keys(ui);
            }
            // M：指している時刻に目印（クリックしていなくても効く）
            if ui.ctx().memory(|m| m.focused().is_none())
                && ui.input(|i| i.modifiers.is_none() && i.key_pressed(Key::M))
            {
                self.add_mark_at(self.mouse);
            }
        }

        // 上の操作（線を外す・並べ替え・横軸の変更）で番号や列が変わっていても、今のグラフに合う間引きで描く
        self.refresh_thinned();
        // --- 本体（変化がなければキャッシュを使う） ---
        let key = format!(
            "{area:?}{ppp}{:?}{:?}{:?}{}{}{}{}{}{}{}{}{}{:?}",
            self.sources
                .iter()
                .map(|s| (s.id, s.data.is_some()))
                .collect::<Vec<_>>(),
            &self.graphs[..self.graph_count],
            self.settings,
            self.graph_count,
            self.outlier_sigma,
            self.diff_enabled,
            self.diff_a,
            self.diff_b,
            self.sync_time,
            self.sync_timescale,
            super::theme::is_dark(),
            // 案内などの文字も保存分に含まれるので、言語を切り替えたら描き直す
            hayanami::core::lang::is_english(),
            self.marks
        );
        let cached = self.shape_cache.as_ref().is_some_and(|(k, _)| *k == key);
        if !cached {
            let mut caches = std::mem::take(&mut self.draw_caches);
            let shapes = {
                let st = self.draw_state();
                let mut c = Canvas::new(&painter);
                draw_all_graphs(&mut c, area, &st, &mut caches);
                graph::draw_marks(&mut c, area, &st, &self.marks);
                c.shapes
            };
            self.draw_caches = caches;
            self.shape_cache = Some((key, shapes));
        }
        if let Some((_, shapes)) = &self.shape_cache {
            painter.extend(shapes.iter().cloned());
        }

        // --- 毎フレーム重ねる要素（画像の取り込み中は描かない） ---
        if self
            .capture_pending
            .is_some_and(|c| c.target == CaptureTarget::Main)
        {
            return;
        }
        self.draw_ghost(ui.ctx());
        // 選んでいるグラフの枠（橙。青はドラッグ先の枠と基準点に使っている）
        for s in self.selected_graphs() {
            graph::draw_selected_frame(&painter, self.row_of(s));
        }
        // 選んでいるグラフは、しきい値を超えた回数と合計時間も出す（データ全体を数えるので選んだものだけ）
        for s in self.selected_graphs() {
            let st = self.draw_state();
            if let Some((count, total)) = st.breach_summary(s) {
                let row_axis = st.data_col(s).is_some_and(|(d, _)| d.is_row_axis());
                graph::draw_breach_summary(&painter, self.row_of(s), count, total, row_axis);
            }
        }
        // 条件で探した区間の仮の帯（画像には残さない）
        if let Some(spans) = self.events.as_ref().and_then(|e| e.preview_spans()) {
            graph::draw_event_spans(&painter, area, &self.draw_state(), &spans);
        }
        if self.list_drag.is_some() {
            self.handle_list_drop(ui, &painter);
            return;
        }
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
        // 重ねているグループの札。つまみが出ない（グラフが 1 つの）ときも出す
        let groups = super::column_list::overlay_groups(&self.graphs[..self.graph_count]);
        for gi in self.visible_graphs() {
            if groups[gi] > 0 {
                graph::draw_group_tag(&painter, self.row_of(gi), groups[gi]);
            }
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
                DropColumn::New(_) => {
                    // 新しい列になる範囲（列の左端か右端）
                    if let Some((_, band)) = self.new_column_zone(m) {
                        graph::draw_merge_frame(&painter, band);
                    }
                    return;
                }
            };
            let (to, y) = self.drop_target(col, m.y);
            let v = self.visible_graphs();
            // 動かしても並びも列も変わらない位置には線を出さない（重ねから持ち出すときは常に出す）
            if self.split_drag
                || v.iter().position(|&i| i == from).is_none_or(|k| {
                    column_of(&self.graphs, self.graph_count, from) != col
                        || (to != k && to != k + 1)
                })
            {
                let cr = column_rect(area, col, &self.graphs, self.graph_count);
                graph::draw_insert_line(&painter, cr, y);
            }
            return;
        }
        if !self.sources.is_empty() {
            // 各グラフの（行, プロット領域）。縦線と基準点の線で使う
            let plots: Vec<(Rect, Rect)> = if self.mouse.is_some() || self.cursor2.is_some() {
                (0..self.graph_count)
                    .map(|gi| {
                        let row = row_rect(area, gi, &self.graphs, self.graph_count);
                        (row, st.plot_of(gi, row))
                    })
                    .collect()
            } else {
                Vec::new()
            };
            if let Some(m) = self.mouse
                && st.xy(self.graph_at(m)).is_none()
            {
                // 別の列の行には、同じ相対位置の縦線を引く
                let mrow = self.row_of(self.graph_at(m));
                for (_, &(row, plot)) in plots
                    .iter()
                    .enumerate()
                    .filter(|(gi, _)| st.xy(*gi).is_none())
                {
                    let x = row.left() + (m.x - mrow.left());
                    graph::draw_crosshair(&painter, plot, x);
                }
            }
            if let Some(c2) = self.cursor2 {
                for (gi, &(_, plot)) in plots.iter().enumerate() {
                    if let Some((a, b)) = st.axis_range(gi)
                        && st.xy(gi).is_none()
                    {
                        let pw = plot.width().trunc();
                        let cx = plot.left() + ((c2 - a) / (b - a) * f64::from(pw)).trunc() as f32;
                        graph::draw_cursor2(&painter, plot, cx);
                    }
                }
            }
            if let Some(m) = self.mouse
                // 見出しの上では省略された説明の全文だけ、それ以外では指している時刻と値
                && let Some(tip) = st
                    .legend_tip(area, m)
                    .or_else(|| graph::tooltip_text(&st, area, m, self.cursor2))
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
            && self.mouse.is_some_and(|m| {
                self.hit_handle(m).is_some() || self.draw_state().legend_hit(area, m).is_some()
            })
        {
            ui.ctx().set_cursor_icon(CursorIcon::Grab);
        }

        // 左ボタン：並べ替え、境界線ドラッグ（高さ配分）またはパン
        if resp.drag_started_by(PointerButton::Primary)
            && let Some(p) = press_origin
        {
            if let Some(gi) = self.hit_handle(p) {
                (self.reorder, self.split_drag) = (Some(gi), false);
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
            } else if let Some(oi) = self.draw_state().legend_hit(area, p) {
                // 見出しの重ねたグラフを持ち出す
                (self.reorder, self.split_drag) = (Some(oi), true);
            } else {
                let st = self.draw_state();
                let start = (0..self.graph_count)
                    .map(|gi| st.range_with_fallback(gi))
                    .collect();
                let gi = self.graph_at(p);
                if st.xy(gi).is_none() {
                    self.drag = Some(PanDrag {
                        start_x: p.x,
                        gi,
                        start,
                    });
                }
            }
        }
        if let (Some(rz), Some(p)) = (&self.resize, pointer) {
            let mut nb = p.y - area.top();
            nb = nb
                .max(rz.top + GRAPH_ROW_MIN_PX)
                .min(rz.bottom - GRAPH_ROW_MIN_PX);
            let pair = self.graphs[rz.i].height_ratio + self.graphs[rz.j].height_ratio;
            let total = rz.bottom - rz.top;
            // 2 行分の最小の高さがないときは動かさない（配分が負になる）
            if total >= GRAPH_ROW_MIN_PX * 2.0 {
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
            let from = dr.gi;
            if pw > 0.0 {
                if self.sync_time {
                    if let Some(Some((a, b))) = dr.start.get(from).copied() {
                        let dt = (b - a) * (-dx) / pw;
                        self.set_view_same_axis(from, a + dt, b + dt);
                    }
                } else {
                    for (gi, start) in dr.start.iter().enumerate() {
                        if !self.sync_pan && gi != from {
                            continue;
                        }
                        if let Some((a, b)) = *start
                            && b > a
                        {
                            let dt = (b - a) * (-dx) / pw;
                            self.graphs[gi].set_view(a + dt, b + dt);
                        }
                    }
                }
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
            let gi = self.graph_at(p);
            // 範囲の統計は時刻の横軸が前提
            if self.draw_state().xy(gi).is_none() {
                self.right_drag = Some((gi, p, p));
            }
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
                let plot = self.plot_area(gi);
                let pw = plot.width().trunc();
                // 枠の外で押しても基準点は置かない（データの範囲にない時刻になるため）
                let st = self.draw_state();
                if let Some((a, b)) = st.axis_range(gi)
                    && st.xy(gi).is_none()
                    && plot.contains(p)
                    && pw > 0.0
                {
                    let rel = (p.x - plot.left()).trunc();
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
                let Some(ratio) = self.plot_ratio(gi, m.x) else {
                    continue;
                };
                let f = self.zoom_factor(dz > 0.0, shift);
                self.apply_zoom(gi, ratio, f);
            }
        }
    }
}

fn t_xy_line() -> &'static str {
    tr!("点を線でつなぐ（XY表示）", "Connect points (XY view)")
}

#[cfg(test)]
mod tests {
    use super::zoomed;

    #[test]
    fn deep_zoom_keeps_a_range() {
        // ホイールの刻み幅（設定で変えられる）のどれでも、幅がゼロにならない
        for factor in [0.1, 0.5, 0.8, 0.95] {
            let mut r = (1_700_000_000_000.0, 1_700_003_600_000.0);
            for _ in 0..500 {
                r = zoomed(r, 0.3, factor);
                assert!(r.1 > r.0, "{factor} {r:?}");
            }
        }
    }
}
