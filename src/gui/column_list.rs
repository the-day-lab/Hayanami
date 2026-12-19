//! 列一覧（新しい画面の左パネル）
//!
//! 読み込んだデータの列を表で並べ、ダブルクリックでグラフへ置く。
//! 表の中身は GUI と分けて組み立てる（テストできるように）

use super::app::App;
use super::graph::ui_font;
use super::state::{GraphState, Source, source_label};
use super::theme;
use egui::{Align2, ComboBox, Rect, ScrollArea, Sense, TextEdit, Ui, pos2, vec2};
use hayanami::tr;
use std::collections::HashMap;

/// 列一覧のパネルの幅
pub const LIST_PANEL_W: f32 = 260.0;
/// 列一覧を畳んだときの帯の幅
pub const LIST_STRIP_W: f32 = 30.0;
/// 畳むボタンの幅
const TOGGLE_W: f32 = 26.0;

const ROW_H: f32 = 20.0;
const PAD: f32 = 8.0;
/// 表の列の幅（重複・表示・ソース。残りが列名）
const OV_W: f32 = 40.0;
const SHOWN_W: f32 = 40.0;
const SRC_W: f32 = 58.0;

/// 表の 1 行（ソース src の列 col）
#[derive(Debug, Clone, PartialEq)]
pub struct ListRow {
    pub src: usize,
    pub col: usize,
    /// この列の線が入っている重ねのグループ番号（1 から）
    pub groups: Vec<usize>,
    /// この列を描いているグラフの番号（0 から）
    pub shown: Vec<usize>,
}

/// グラフごとの重ねのグループ番号（1 から。重ねていないグラフは 0）。
/// 重ねた線のある枠を、番号の小さい順に「重1」「重2」…とし、そこへ重ねた線にも同じ番号を付ける
pub fn overlay_groups(graphs: &[GraphState]) -> Vec<usize> {
    let n = graphs.len();
    let target = |i: usize| super::state::overlay_target(graphs, i);
    // 重ねた線のある枠に印を付けてから、番号の小さい順に振る（毎フレーム呼ぶので 1 回なめるだけ）
    let mut has = vec![false; n];
    for t in (0..n).filter_map(target) {
        has[t] = true;
    }
    let mut group = vec![0; n];
    let mut next = 0;
    for f in (0..n).filter(|&f| has[f] && graphs[f].is_frame(f)) {
        next += 1;
        group[f] = next;
    }
    for i in 0..n {
        if let Some(t) = target(i) {
            group[i] = group[t];
        }
    }
    group
}

/// 列名が絞り込みの文字に合うか（英字の大小を区別しない部分一致。列一覧と列の選択欄で共通）。
/// 毎フレーム全列に使うので、文字列を作らずに比べる
pub fn name_matches(name: &str, filter: &str) -> bool {
    let f = filter.trim().as_bytes();
    f.is_empty()
        || name
            .as_bytes()
            .windows(f.len())
            .any(|w| w.eq_ignore_ascii_case(f))
}

/// 表の行と、絞り込み（ソース・列名）で見えなくなった表示中の列の数。
/// graphs は使っているグラフ（graph_count 本）だけを渡す。source は None で全ソース
pub fn list_rows(
    sources: &[Source],
    graphs: &[GraphState],
    source: Option<usize>,
    filter: &str,
) -> (Vec<ListRow>, usize) {
    let groups = overlay_groups(graphs);
    // 列ごとに描いているグラフ（毎フレーム全列を回すので、グラフは 1 回だけなめる）
    let mut by_col: HashMap<(usize, usize), Vec<usize>> = HashMap::new();
    for (gi, g) in graphs.iter().enumerate() {
        if let (Some(s), Some(c)) = (g.src, g.col) {
            by_col.entry((s, c)).or_default().push(gi);
        }
    }
    let mut rows = Vec::new();
    let mut hidden = 0;
    for (si, s) in sources.iter().enumerate() {
        let Some(d) = s.data.as_ref() else {
            continue;
        };
        for (ci, name) in d.names.iter().enumerate() {
            let shown = by_col.remove(&(si, ci)).unwrap_or_default();
            let listed = source.is_none_or(|s| s == si) && name_matches(name, filter);
            if !listed {
                hidden += usize::from(!shown.is_empty());
                continue;
            }
            let mut g: Vec<usize> = shown
                .iter()
                .map(|&gi| groups[gi])
                .filter(|&k| k > 0)
                .collect();
            g.sort_unstable();
            g.dedup();
            rows.push(ListRow {
                src: si,
                col: ci,
                groups: g,
                shown,
            });
        }
    }
    (rows, hidden)
}

/// 番号の並び（"1,8"）。表示は 1 から
fn numbers(list: &[usize], one_based: bool) -> String {
    list.iter()
        .map(|&v| (v + usize::from(one_based)).to_string())
        .collect::<Vec<_>>()
        .join(",")
}

/// 列一覧から置く線の置き場所
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Place {
    /// 中身のない枠を使う
    Fill(usize),
    /// このグラフへ重ねる
    Overlay(usize),
    /// 表示中のグラフの to 番目の前へ、列 column に入れる
    Insert { to: usize, column: usize },
    /// 一番下に足す
    Append,
    /// 左から at 番目（0 から）の新しい列に置く
    NewColumn(usize),
}

impl App {
    /// 中身のない枠（列がなく、重ねた線もない）。起動直後と、線を全部外したあとに残る
    pub fn empty_frame(&self) -> Option<usize> {
        let count = self.graph_count;
        let g = &self.graphs[..count];
        (0..count).find(|&gi| {
            g[gi].is_frame(gi)
                && g[gi].col.is_none()
                && g[gi].waiting.is_none()
                && super::state::lines_in_frame(g, gi) == 1
        })
    }

    /// 線（ソース src の列 col）をグラフに置く（ダブルクリック）。選んでいるグラフがあればそれぞれへ重ね、
    /// なければ新しいグラフに置く
    pub fn add_line(&mut self, src: usize, col: usize) {
        let targets: Vec<usize> = self
            .selected_graphs()
            .into_iter()
            .filter(|&to| self.graphs[to].col.is_some())
            .collect();
        if targets.is_empty() {
            self.add_new_graph(src, col);
        }
        for to in targets {
            self.put_line(src, col, Place::Overlay(to));
        }
    }

    /// 新しいグラフに置く（中身のない枠があれば、そこを使う）
    pub fn add_new_graph(&mut self, src: usize, col: usize) {
        let place = match self.empty_frame() {
            Some(gi) => Place::Fill(gi),
            None => Place::Append,
        };
        self.put_line(src, col, place);
    }

    /// 上限（表示設定）を超えるなら、その知らせ
    fn over_limit(&self, place: Place) -> Option<String> {
        let g = &self.graphs[..self.graph_count];
        match place {
            Place::Fill(_) => None,
            Place::Overlay(to) => {
                let ti = if to < g.len() {
                    super::state::overlay_target(g, to).unwrap_or(to)
                } else {
                    to
                };
                let max = self.settings.max_lines;
                (ti < g.len() && super::state::lines_in_frame(g, ti) >= max).then(|| {
                    tr!(
                        format!(
                            "1 つのグラフに入れる列は {max} 本までです（表示設定で変えられます）"
                        ),
                        format!("Up to {max} columns per graph (see Display Settings)")
                    )
                })
            }
            _ => self.frames_limit(),
        }
    }

    /// 枠の数が上限（表示設定）に達していれば、その知らせ
    fn frames_limit(&self) -> Option<String> {
        let max = self.settings.max_frames;
        (super::state::frame_count(&self.graphs[..self.graph_count]) >= max).then(|| {
            tr!(
                format!("グラフは {max} 個までです（表示設定で変えられます）"),
                format!("Up to {max} graphs (see Display Settings)")
            )
        })
    }

    /// 線を place に置く
    pub fn put_line(&mut self, src: usize, col: usize, place: Place) {
        if let Some(msg) = self.over_limit(place) {
            self.status = msg;
            return;
        }
        let gi = if let Place::Fill(gi) = place {
            let g = &mut self.graphs[gi];
            (g.src, g.col, g.x_col) = (Some(src), Some(col), None);
            gi
        } else {
            let mut n = self.graph_count;
            let Some(gi) = super::state::append_graph(&mut self.graphs, &mut n, src, col) else {
                self.status = tr!(
                    "これ以上は置けません。線を外してから置いてください",
                    "No more lines can be placed. Remove a line first"
                )
                .to_string();
                return;
            };
            self.graph_count = n;
            match place {
                Place::Overlay(to) => {
                    super::state::merge_graph(&mut self.graphs[..n], gi, to);
                }
                Place::Insert { to, column } => {
                    if let Some(moved) =
                        super::state::place_graph(&mut self.graphs[..n], gi, to, column)
                    {
                        self.after_move(&moved);
                    }
                }
                Place::NewColumn(at) => {
                    if let Some(moved) =
                        super::state::place_in_new_column(&mut self.graphs[..n], gi, at)
                    {
                        self.after_move(&moved);
                    }
                }
                Place::Fill(_) | Place::Append => {}
            }
            gi
        };
        if let Some(d) = self.sources.get(src).and_then(|s| s.data.as_ref())
            && gi < self.graph_count
        {
            self.graphs[gi].drop_view_outside(d);
        }
    }

    /// データのない線（消したソースの線）を外す。グラフの数は置いた線の数なので、残すと消す手段がない。
    /// レイアウトの結び付け待ちの線は残す。全部なくなったら中身のない枠 1 つになる
    pub fn drop_lines_without_data(&mut self) {
        for gi in (0..self.graph_count).rev() {
            // 外すと後ろが詰まり、全部なくなると枠 1 つが残るので、毎回範囲を確かめる
            let gone = |g: &GraphState| g.src.is_none() && g.waiting.is_none();
            if gi < self.graph_count && gone(&self.graphs[gi]) {
                self.remove_line(gi);
            }
        }
    }

    /// 枠の数が上限に達していれば、知らせて真を返す（重ねた線を独立させる前に使う）
    pub fn frames_full(&mut self) -> bool {
        let msg = self.frames_limit();
        let full = msg.is_some();
        if let Some(msg) = msg {
            self.status = msg;
        }
        full
    }

    /// グラフ gi の線を外す。後ろのグラフは詰まり、選択・差分の指定も番号を追う。
    /// 線が 1 本もなくなったら、起動時と同じく中身のない枠を 1 つ残す
    pub fn remove_line(&mut self, gi: usize) {
        let mut n = self.graph_count;
        let Some(map) = super::state::remove_graph(&mut self.graphs, &mut n, gi) else {
            return;
        };
        let follow = |v: usize| map.get(v).copied().flatten();
        self.follow_selection(follow);
        self.diff_a = follow(self.diff_a).unwrap_or(0);
        self.diff_b = follow(self.diff_b).unwrap_or(1);
        self.reorder = None;
        self.graph_count = n.max(1);
    }
}

impl App {
    /// 列一覧のパネル
    pub fn column_list_panel(&mut self, ui: &mut Ui) {
        let full = ui.max_rect();
        ui.painter().rect_filled(full, 0.0, theme::btnface());
        // 空いた所をクリックすると、グラフの選択を外す（上に置く部品のほうが先に受け取る）
        if ui
            .interact(full, ui.scope_id().with("list_bg"), Sense::click())
            .clicked()
        {
            self.selected.clear();
        }
        let w = full.width() - PAD * 2.0;
        let x = full.left() + PAD;
        let mut y = full.top() + PAD;
        let btn_h = 24.0;
        let label_w = 52.0;

        // ソースの絞り込み。1 つならその名前、2 つ以上なら「すべて」から選べる
        let loaded: Vec<usize> = (0..self.sources.len())
            .filter(|&i| self.sources[i].data.is_some())
            .collect();
        if self.list_source.is_some_and(|s| !loaded.contains(&s)) {
            self.list_source = None;
        }
        let text_at = |ui: &mut Ui, r: Rect, s: &str| {
            ui.painter().text(
                pos2(r.left(), r.center().y),
                Align2::LEFT_CENTER,
                s,
                ui_font(),
                theme::text(),
            );
        };
        let row = |y: f32, w: f32| Rect::from_min_size(pos2(x + label_w, y), vec2(w, btn_h));
        text_at(
            ui,
            Rect::from_min_size(pos2(x, y), vec2(label_w, btn_h)),
            tr!("ソース", "Source"),
        );
        // 右上：列一覧を畳む
        if super::panel::button(
            ui,
            Rect::from_min_size(pos2(x + w - TOGGLE_W, y), vec2(TOGGLE_W, btn_h)),
            "◀",
            tr!(
                "列一覧を畳んでグラフを広く表示",
                "Fold the column list to widen the graphs"
            ),
        ) {
            self.list_open = false;
        }
        let combo_w = w - label_w - TOGGLE_W - 4.0;
        let all = tr!("すべて", "All");
        match loaded.as_slice() {
            [] => text_at(ui, row(y, combo_w), tr!("（なし）", "(none)")),
            [only] => {
                let name = source_label(&self.sources, *only);
                let r = row(y, combo_w);
                ui.painter().with_clip_rect(r).text(
                    pos2(r.left(), r.center().y),
                    Align2::LEFT_CENTER,
                    &name,
                    ui_font(),
                    theme::text(),
                );
                ui.interact(r, ui.scope_id().with("list_src_one"), Sense::hover())
                    .on_hover_text(name);
            }
            _ => {
                let mut sel = self.list_source;
                let shown = match sel {
                    Some(i) => source_label(&self.sources, i),
                    None => all.to_string(),
                };
                ui.scope_builder(egui::UiBuilder::new().max_rect(row(y, combo_w)), |ui| {
                    ComboBox::from_id_salt("list_source")
                        .width(combo_w - 8.0)
                        .selected_text(shown)
                        .truncate()
                        .show_ui(ui, |ui| {
                            ui.set_min_width(combo_w.max(200.0));
                            ui.selectable_value(&mut sel, None, all);
                            for &i in &loaded {
                                ui.selectable_value(
                                    &mut sel,
                                    Some(i),
                                    source_label(&self.sources, i),
                                );
                            }
                        })
                        .response
                        .on_hover_text(tr!(
                            "一覧に出すソース（すべて・1 つだけ）",
                            "Source listed below (all or one)"
                        ));
                });
                self.list_source = sel;
            }
        }
        y += btn_h + 4.0;

        // 列名の絞り込み
        text_at(
            ui,
            Rect::from_min_size(pos2(x, y), vec2(label_w, btn_h)),
            tr!("絞り込み", "Filter"),
        );
        ui.put(
            row(y, combo_w - 8.0),
            TextEdit::singleline(&mut self.list_filter)
                .hint_text(tr!("列名の一部", "Part of a name"))
                .desired_width(combo_w - 8.0),
        )
        .on_hover_text(tr!(
            "列名で一覧を絞り込む（英字の大小は区別しない）",
            "Filters the list by column name (case-insensitive)"
        ));
        y += btn_h + 6.0;

        // 表
        let (rows, hidden) = list_rows(
            &self.sources,
            &self.graphs[..self.graph_count],
            self.list_source,
            &self.list_filter,
        );
        let foot_h = if hidden > 0 { 20.0 } else { 0.0 };
        let table = Rect::from_min_max(pos2(x, y), pos2(x + w, full.bottom() - PAD - foot_h));
        let col_x = [
            table.left() + 4.0,
            table.left() + 4.0 + OV_W,
            table.left() + 4.0 + OV_W + SHOWN_W,
            table.left() + 4.0 + OV_W + SHOWN_W + SRC_W,
        ];
        let head = Rect::from_min_size(table.min, vec2(table.width(), ROW_H));
        let p = ui.painter();
        p.rect_filled(table, 0.0, theme::plot_bg());
        p.rect_stroke(
            table,
            0.0,
            egui::Stroke::new(1.0, theme::graph_border()),
            egui::StrokeKind::Inside,
        );
        let heads = [
            (
                tr!("重複", "Ov"),
                tr!(
                    "重ねているグループ（重1・重2…）",
                    "Overlay group (Ov1, Ov2, ...)"
                ),
            ),
            (
                tr!("表示", "G#"),
                tr!(
                    "この列を出しているグラフの番号",
                    "Graphs showing this column"
                ),
            ),
            (
                tr!("ソース", "Src"),
                tr!("列のあるソース", "Source of the column"),
            ),
            (
                tr!("列名", "Column"),
                tr!(
                    "ダブルクリックでグラフに置く",
                    "Double-click to put it on a graph"
                ),
            ),
        ];
        for (i, (text, tip)) in heads.iter().enumerate() {
            let right = col_x.get(i + 1).copied().unwrap_or(table.right());
            let r = Rect::from_x_y_ranges(col_x[i]..=right, head.y_range());
            ui.painter().text(
                pos2(r.left(), r.center().y),
                Align2::LEFT_CENTER,
                *text,
                ui_font(),
                theme::label(),
            );
            ui.interact(r, ui.scope_id().with(("list_head", i)), Sense::hover())
                .on_hover_text(*tip);
        }
        ui.painter().hline(
            table.x_range(),
            head.bottom(),
            egui::Stroke::new(1.0, theme::separator()),
        );
        let body = Rect::from_min_max(
            pos2(table.left() + 1.0, head.bottom() + 1.0),
            table.max - vec2(1.0, 1.0),
        );
        let mut add = None;
        let src_names: Vec<String> = (0..self.sources.len())
            .map(|i| source_label(&self.sources, i))
            .collect();
        let pick = self.list_pick;
        let mut new_pick = pick;
        let (mut drag, mut remove) = (None, None);
        let (mut add_new, mut select, mut rename) = (None, None, None);
        let mut set_unit = None;
        let selected = self.selected_graphs();
        // 名前を変えられるのは、足した演算列だけ（元の列は読み込み直すとファイルの名前に戻るため）
        let sources = &self.sources;
        ui.scope_builder(egui::UiBuilder::new().max_rect(body), |ui| {
            ScrollArea::vertical()
                .auto_shrink([false, false])
                .show_rows(ui, ROW_H, rows.len(), |ui, range| {
                    for r in &rows[range] {
                        let (rect, resp) = ui.allocate_exact_size(
                            vec2(body.width(), ROW_H),
                            Sense::click_and_drag(),
                        );
                        let key = (r.src, r.col);
                        if pick == Some(key) {
                            ui.painter()
                                .rect_filled(rect, 0.0, ui.visuals().selection.bg_fill);
                        } else if resp.hovered() {
                            ui.painter().rect_filled(
                                rect,
                                0.0,
                                ui.visuals().widgets.hovered.weak_bg_fill,
                            );
                        }
                        let name = self.sources[r.src]
                            .data
                            .as_ref()
                            .and_then(|d| d.names.get(r.col))
                            .cloned()
                            .unwrap_or_default();
                        let ov = if r.groups.is_empty() {
                            String::new()
                        } else {
                            format!("{}{}", tr!("重", "Ov"), numbers(&r.groups, false))
                        };
                        let cells = [
                            ov,
                            numbers(&r.shown, true),
                            tr!(format!("ソース{}", r.src + 1), format!("Src{}", r.src + 1)),
                            name.clone(),
                        ];
                        let dx = rect.left() - (table.left() + 1.0);
                        for (i, text) in cells.iter().enumerate() {
                            let left = col_x[i] + dx;
                            let right = col_x.get(i + 1).map_or(rect.right(), |v| v + dx) - 2.0;
                            let cell = Rect::from_x_y_ranges(left..=right, rect.y_range());
                            ui.painter()
                                .with_clip_rect(cell.intersect(ui.clip_rect()))
                                .text(
                                    pos2(cell.left(), cell.center().y),
                                    Align2::LEFT_CENTER,
                                    text,
                                    ui_font(),
                                    theme::text(),
                                );
                        }
                        let src_name = &src_names[r.src];
                        let resp = resp.on_hover_text(format!("{name}\n{src_name}"));
                        if resp.clicked() {
                            new_pick = Some(key);
                        }
                        if resp.double_clicked() {
                            add = Some(key);
                        }
                        // グラフ領域へドラッグして置く（落とす所はグラフ側で決める）
                        if resp.drag_started() {
                            (drag, new_pick) = (Some(key), Some(key));
                        }
                        // 右クリック：新しいグラフ・選んでいるグラフに置く、外す、表示中のグラフを選ぶ
                        resp.context_menu(|ui| {
                            if ui
                                .button(tr!("新しいグラフに置く", "Put on a new graph"))
                                .clicked()
                            {
                                add_new = Some(key);
                                ui.close();
                            }
                            let text = if selected.len() > 1 {
                                tr!(
                                    format!("選んでいるグラフ（{} 個）に置く", selected.len()),
                                    format!("Put on the {} selected graphs", selected.len())
                                )
                            } else {
                                tr!("選んでいるグラフに置く", "Put on the selected graph")
                                    .to_string()
                            };
                            if ui
                                .add_enabled(!selected.is_empty(), egui::Button::new(text))
                                .on_disabled_hover_text(tr!(
                                    "グラフをクリックして選ぶと使える",
                                    "Click a graph to select it first"
                                ))
                                .clicked()
                            {
                                add = Some(key);
                                ui.close();
                            }
                            if ui
                                .add_enabled(
                                    !r.shown.is_empty(),
                                    egui::Button::new(tr!(
                                        "表示中のグラフを選ぶ",
                                        "Select the graphs showing it"
                                    )),
                                )
                                .clicked()
                            {
                                select = Some(r.shown.clone());
                                ui.close();
                            }
                            let is_derived = sources
                                .get(r.src)
                                .is_some_and(|s| s.derived.iter().any(|(n, _)| *n == name));
                            if ui
                                .add_enabled(
                                    is_derived,
                                    egui::Button::new(tr!("名前を変える…", "Rename...")),
                                )
                                .on_disabled_hover_text(tr!(
                                    "名前を変えられるのは、足した演算列（近似線の列も）だけ",
                                    "Only added calculated columns (including trend columns) can be renamed"
                                ))
                                .clicked()
                            {
                                rename = Some(key);
                                ui.close();
                            }
                            if ui
                                .button(tr!("単位を付ける…", "Set Unit..."))
                                .on_hover_text(tr!(
                                    "凡例・軸・吹き出し・範囲の統計に出す単位（V、℃ など）",
                                    "Unit shown in the legend, axis, tooltip and statistics (V, °C, ...)"
                                ))
                                .clicked()
                            {
                                set_unit = Some(key);
                                ui.close();
                            }
                            if !r.shown.is_empty() {
                                ui.separator();
                            }
                            for &gi in &r.shown {
                                let text = tr!(
                                    format!("グラフ{} から外す", gi + 1),
                                    format!("Remove from Graph {}", gi + 1)
                                );
                                if ui.button(text).clicked() {
                                    remove = Some(gi);
                                    ui.close();
                                }
                            }
                        });
                    }
                });
        });
        self.list_pick = new_pick;
        if drag.is_some() {
            self.list_drag = drag;
        }
        if let Some(gi) = remove {
            self.remove_line(gi);
        }
        if let Some((src, col)) = add {
            self.add_line(src, col);
        }
        if let Some((src, col)) = add_new {
            self.add_new_graph(src, col);
        }
        if let Some((src, col)) = rename {
            self.open_rename(src, col, false);
        }
        if let Some((src, col)) = set_unit {
            self.open_rename(src, col, true);
        }
        // 表示中のグラフを選ぶ（重ねた線は重ね先の枠を選ぶ）
        if let Some(list) = select {
            self.selected = list
                .into_iter()
                .filter(|&gi| gi < self.graph_count)
                .map(|gi| {
                    let g = &self.graphs[gi];
                    if g.is_frame(gi) { gi } else { g.overlay_to }
                })
                .collect();
            self.selected = self.selected_graphs();
        }
        if rows.is_empty() {
            let msg = if self.sources.is_empty() {
                tr!(
                    "データを読み込むと\nここに列が並ぶ",
                    "Columns appear here\nafter loading data"
                )
            } else {
                tr!("合う列がない", "No matching column")
            };
            ui.painter().text(
                body.center(),
                Align2::CENTER_CENTER,
                msg,
                ui_font(),
                theme::label(),
            );
        }
        if hidden > 0 {
            let r = Rect::from_min_size(pos2(x, table.bottom() + 2.0), vec2(w, foot_h));
            let text = tr!(
                format!("一覧の外で表示中：{hidden} 列"),
                format!("Shown but not listed: {hidden}")
            );
            ui.painter().text(
                pos2(r.left(), r.center().y),
                Align2::LEFT_CENTER,
                text,
                ui_font(),
                theme::label(),
            );
            ui.interact(r, ui.scope_id().with("list_hidden"), Sense::hover())
                .on_hover_text(tr!(
                    "ソースや列名の絞り込みで一覧に出ていない、グラフに表示中の列の数",
                    "Columns shown in graphs but hidden by the source or name filter"
                ));
        }
    }

    /// 列一覧を畳んだときの細い帯（開くボタンと縦書きの「列一覧」）
    pub fn column_list_strip(&mut self, ui: &mut Ui) {
        let full = ui.max_rect();
        ui.painter().rect_filled(full, 0.0, theme::btnface());
        let btn = Rect::from_min_size(full.min + vec2(2.0, PAD), vec2(LIST_STRIP_W - 4.0, 24.0));
        if super::panel::button(ui, btn, "▶", tr!("列一覧を開く", "Open the column list")) {
            self.list_open = true;
        }
        // 1 文字ずつ縦に並べる
        let mut y = btn.bottom() + 12.0;
        for ch in tr!("列一覧", "Columns").chars() {
            ui.painter().text(
                pos2(full.center().x, y),
                Align2::CENTER_TOP,
                ch,
                ui_font(),
                theme::text(),
            );
            y += 16.0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hayanami::core::data::LogData;
    use std::sync::Arc;

    fn source(names: &[&str]) -> Source {
        let cols = names.iter().map(|_| vec![]).collect();
        let names = names.iter().map(|s| s.to_string()).collect();
        Source {
            data: Some(Arc::new(LogData::new("a.csv".into(), vec![], cols, names))),
            ..Source::default()
        }
    }

    fn line(src: usize, col: usize) -> GraphState {
        GraphState {
            src: Some(src),
            col: Some(col),
            ..GraphState::default()
        }
    }

    #[test]
    fn groups_are_numbered_by_frame_order() {
        // 0 ／ 1 ← 3 ／ 2 ← 4。重ねた線のある枠 1・2 が重1・重2
        let mut g = vec![line(0, 0), line(0, 1), line(0, 2), line(0, 3), line(0, 4)];
        for (i, to) in [(3, 1), (4, 2)] {
            (g[i].overlay, g[i].overlay_to) = (true, to);
        }
        assert_eq!(overlay_groups(&g), vec![0, 1, 2, 1, 2]);
    }

    #[test]
    fn rows_show_graph_numbers_and_groups() {
        let sources = [source(&["Aaa", "Eee", "Ggg"]), source(&["Aaa", "bbb"])];
        // G1 Src1 Aaa ／ G2 Src1 Eee ← G3 Src1 Ggg ／ G4 Src2 Aaa ／ G5 Src1 Aaa（同じ列 2 本目）
        let mut g = vec![line(0, 0), line(0, 1), line(0, 2), line(1, 0), line(0, 0)];
        (g[2].overlay, g[2].overlay_to) = (true, 1);
        let (rows, hidden) = list_rows(&sources, &g, None, "");
        assert_eq!(rows.len(), 5);
        assert_eq!(hidden, 0);
        assert_eq!(rows[0].shown, vec![0, 4]);
        assert_eq!(numbers(&rows[0].shown, true), "1,5");
        assert_eq!(rows[1].groups, vec![1]);
        assert_eq!(rows[2].groups, vec![1]);
        assert!(rows[0].groups.is_empty());
        assert!(rows[4].shown.is_empty());
        // ソース 2 だけにすると、ソース 1 の表示中の列（Aaa・Eee・Ggg）が一覧の外になる
        let (rows, hidden) = list_rows(&sources, &g, Some(1), "");
        assert_eq!(rows.iter().map(|r| r.col).collect::<Vec<_>>(), vec![0, 1]);
        assert_eq!(hidden, 3);
        // 列名の絞り込みは大小を区別しない
        let (rows, hidden) = list_rows(&sources, &g, None, "B");
        assert_eq!((rows.len(), rows[0].src, hidden), (1, 1, 4));
    }

    #[test]
    fn loading_sources_are_not_listed() {
        let sources = [Source::default(), source(&["v"])];
        let (rows, _) = list_rows(&sources, &[], None, "");
        assert_eq!(rows.len(), 1);
        assert_eq!((rows[0].src, rows[0].col), (1, 0));
    }
}
