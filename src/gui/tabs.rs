//! ビューのタブ。グラフの並び（どのグラフにどの列を置くか）を別々に持ち、切り替えて見る。
//!
//! 今のタブのグラフは App::graphs にあり、ほかのタブのグラフはここにしまっておく。
//! しまっている間にデータを消したり並べ替えたりしても合うよう、ソースは番号でなく id で覚える。

use super::app::App;
use super::state::GraphState;
use hayanami::tr;

/// しまってあるビュー 1 つ分
pub struct ViewTab {
    pub name: String,
    graphs: Vec<GraphState>,
    graph_count: usize,
    /// しまったときのソースの id（graphs の src はこの並びでの番号）
    source_ids: Vec<u64>,
}

impl ViewTab {
    fn new(name: String) -> Self {
        Self {
            name,
            graphs: Vec::new(),
            graph_count: 1,
            source_ids: Vec::new(),
        }
    }
}

/// ビューのタブ全体
pub struct ViewTabs {
    pub list: Vec<ViewTab>,
    pub current: usize,
    /// 次に付けるビューの番号
    next_number: usize,
}

impl Default for ViewTabs {
    fn default() -> Self {
        Self {
            list: vec![ViewTab::new(view_name(1))],
            current: 0,
            next_number: 2,
        }
    }
}

impl ViewTabs {
    /// しまってあるビューで、ソース id の線の列を f で付け替える（読み込み直しで列の並びが変わったとき）
    pub fn remap_columns(&mut self, id: u64, f: impl Fn(Option<usize>) -> Option<usize>) {
        for (i, tab) in self.list.iter_mut().enumerate() {
            // 今のビューのグラフは App::graphs にある
            if i == self.current {
                continue;
            }
            let Some(src) = tab.source_ids.iter().position(|&x| x == id) else {
                continue;
            };
            for g in tab.graphs.iter_mut().filter(|g| g.src == Some(src)) {
                (g.col, g.x_col) = (f(g.col), f(g.x_col));
            }
        }
    }

    /// しまってあるビューのグラフを全部、全体の表示に戻す（横軸の単位が変わったとき）
    pub fn reset_views(&mut self) {
        for (i, tab) in self.list.iter_mut().enumerate() {
            // 今のビューのグラフは App::graphs にある
            if i == self.current {
                continue;
            }
            for g in &mut tab.graphs {
                g.set_view(0.0, 0.0);
            }
        }
    }
}

fn view_name(n: usize) -> String {
    tr!(format!("ビュー {n}"), format!("View {n}"))
}

impl App {
    /// 中身のないビューを足して、そこへ移る
    pub fn add_view_tab(&mut self) {
        let n = self.tabs.next_number;
        self.tabs.next_number += 1;
        self.tabs.list.push(ViewTab::new(view_name(n)));
        self.switch_view_tab(self.tabs.list.len() - 1);
    }

    /// ビュー i を閉じる（最後の 1 つは閉じない）。今のビューなら隣へ移ってから閉じる
    pub fn close_view_tab(&mut self, i: usize) {
        if self.tabs.list.len() <= 1 || i >= self.tabs.list.len() {
            return;
        }
        if i == self.tabs.current {
            self.switch_view_tab(if i == 0 { 1 } else { i - 1 });
        }
        self.tabs.list.remove(i);
        if self.tabs.current > i {
            self.tabs.current -= 1;
        }
    }

    /// 今のグラフをしまい、ビュー to のグラフを出す
    pub fn switch_view_tab(&mut self, to: usize) {
        let from = self.tabs.current;
        if to == from || to >= self.tabs.list.len() {
            return;
        }
        let ids: Vec<u64> = self.sources.iter().map(|s| s.id).collect();
        let tab = &mut self.tabs.list[from];
        tab.graphs = std::mem::take(&mut self.graphs);
        tab.graph_count = self.graph_count;
        tab.source_ids = ids;
        self.tabs.current = to;

        let tab = &mut self.tabs.list[to];
        let mut graphs = std::mem::take(&mut tab.graphs);
        if graphs.is_empty() {
            // 新しいビュー：目盛り線の本数は今のグラフのものを引き継ぐ
            let (gx, gy) = tab_grid(&self.tabs.list[from].graphs);
            graphs = GraphState::initial(gx, gy);
        }
        let old_ids = std::mem::take(&mut self.tabs.list[to].source_ids);
        for g in &mut graphs {
            // しまっていた間に消えたデータの線は外す。列が減っていたらその列も外す
            g.src = g
                .src
                .and_then(|s| old_ids.get(s))
                .and_then(|id| self.sources.iter().position(|x| x.id == *id));
            let cols = g
                .src
                .and_then(|s| self.sources[s].data.as_ref())
                .map_or(0, |d| d.names.len());
            if g.src.is_none() || g.col.is_some_and(|c| c >= cols) {
                (g.col, g.x_col) = (None, None);
            }
            if g.x_col.is_some_and(|c| c >= cols) {
                g.x_col = None;
            }
        }
        self.graph_count = self.tabs.list[to].graph_count.max(1);
        self.graphs = graphs;
        self.selected.clear();
        // 近似線の窓はグラフの番号で覚えているので、別のビューでは閉じる
        self.trend = None;
        self.drop_lines_without_data();
        // グラフの番号で持っている計算済みの値と、取り消し・表示範囲の履歴は、別のビューには使えない
        self.forget_graph_caches();
    }
}

/// 目盛り線の本数（先頭のグラフのもの）
fn tab_grid(graphs: &[GraphState]) -> (usize, usize) {
    graphs.first().map_or_else(
        || {
            let d = GraphState::default();
            (d.grid_x, d.grid_y)
        },
        |g| (g.grid_x, g.grid_y),
    )
}
