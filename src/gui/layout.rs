//! 表示レイアウト（グラフの並びと設定）の保存・読込。
//! ファイルの場所は利用者が選ぶ。データそのものは入れず、ファイル名と列名で選び直す

use super::state::{GraphState, MAX_GRAPHS, Mark, OverlayMode, Source, add_mark};

/// 保存するファイルの拡張子
pub const EXTENSION: &str = "hylayout";
/// 1 行目の見出し
const HEADER: &str = "[HayanamiLayout]";

/// グラフ 1 つ分
#[derive(Debug, Default)]
pub struct LayoutGraph {
    /// 選んでいた列・ソース番号を除く設定
    pub state: GraphState,
    /// ソースの番号とファイル名
    pub source: Option<(usize, String)>,
    pub column: Option<String>,
    /// 横軸にしていた列（時刻なら None）
    pub x_column: Option<String>,
}

/// レイアウト全体
#[derive(Debug, Default)]
pub struct Layout {
    pub graph_count: usize,
    pub overlay_mode: OverlayMode,
    pub sync_scale: bool,
    pub sync_timescale: bool,
    pub sync_pan: bool,
    pub sync_time: bool,
    pub grid_x: usize,
    pub grid_y: usize,
    pub sigma_text: String,
    pub diff_enabled: bool,
    pub diff_a: usize,
    pub diff_b: usize,
    pub graphs: Vec<LayoutGraph>,
    /// 演算列（ファイル名, 列名, 式）
    pub derived: Vec<(String, String, String)>,
    pub marks: Vec<Mark>,
}

/// 値を 1 行に収める
fn one_line(s: &str) -> String {
    s.replace(['\r', '\n'], " ")
}

fn flag(v: bool) -> &'static str {
    if v { "1" } else { "0" }
}

fn mode_name(m: OverlayMode) -> &'static str {
    match m {
        OverlayMode::Absolute => "absolute",
        OverlayMode::Shared => "shared",
        OverlayMode::Normalize => "normalize",
    }
}

impl Layout {
    pub fn to_text(&self) -> String {
        let mut out = vec![HEADER.to_string()];
        let mut put = |k: &str, v: &str| out.push(format!("{k}={v}"));
        put("graph_count", &self.graph_count.to_string());
        put("overlay_mode", mode_name(self.overlay_mode));
        put("sync_scale", flag(self.sync_scale));
        put("sync_timescale", flag(self.sync_timescale));
        put("sync_pan", flag(self.sync_pan));
        put("sync_time", flag(self.sync_time));
        put("grid_x", &self.grid_x.to_string());
        put("grid_y", &self.grid_y.to_string());
        put("sigma", &one_line(&self.sigma_text));
        put("diff", flag(self.diff_enabled));
        put("diff_a", &self.diff_a.to_string());
        put("diff_b", &self.diff_b.to_string());
        for g in &self.graphs {
            out.push("[graph]".into());
            let mut put = |k: &str, v: &str| out.push(format!("{k}={v}"));
            if let Some((i, name)) = &g.source {
                put("source", &i.to_string());
                put("file", &one_line(name));
            }
            if let Some(c) = &g.column {
                put("column", &one_line(c));
            }
            if let Some(c) = &g.x_column {
                put("xcolumn", &one_line(c));
            }
            let s = &g.state;
            put("height", &s.height_ratio.to_string());
            put("visible", flag(s.visible));
            put("overlay", flag(s.overlay));
            put("overlay_to", &s.overlay_to.to_string());
            put("side", &s.column.to_string());
            put("outlier", flag(s.outlier));
            put("color", &s.color.to_string());
            put("log_y", flag(s.log_y));
            put("xy_line", flag(s.xy_line));
            put("th_upper", &one_line(&s.th_upper_text));
            put("th_lower", &one_line(&s.th_lower_text));
            put("movavg", &one_line(&s.movavg_text));
            put("ymin", &one_line(&s.ymin_text));
            put("ymax", &one_line(&s.ymax_text));
        }
        for (file, name, formula) in &self.derived {
            out.push("[derived]".into());
            out.push(format!("file={}", one_line(file)));
            out.push(format!("name={}", one_line(name)));
            out.push(format!("formula={}", one_line(formula)));
        }
        for m in &self.marks {
            out.push(format!("mark={} {}", m.ts, one_line(&m.memo)));
        }
        out.push(String::new());
        out.join("\r\n")
    }

    /// レイアウトのファイルでなければ None。読めない行は既定値のまま
    pub fn parse(text: &str) -> Option<Self> {
        let mut lines = text.trim_start_matches('\u{feff}').lines();
        if lines.next()?.trim_end() != HEADER {
            return None;
        }
        let mut out = Layout {
            graph_count: 1,
            diff_b: 1,
            ..Layout::default()
        };
        // [derived] の節を読んでいる間は真
        let mut in_derived = false;
        for line in lines {
            if line == "[derived]" {
                in_derived = true;
                out.derived.push(Default::default());
                continue;
            }
            if line == "[graph]" {
                in_derived = false;
                if out.graphs.len() < MAX_GRAPHS {
                    out.graphs.push(LayoutGraph::default());
                }
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            // 目印はどの節の後ろにあってもよい
            if key == "mark" {
                let (ts, memo) = value.split_once(' ').unwrap_or((value, ""));
                if let Some(ts) = ts.parse().ok().filter(|v: &f64| v.is_finite()) {
                    add_mark(&mut out.marks, ts, memo.into());
                }
                continue;
            }
            let number = || value.parse::<usize>().ok();
            let on = value == "1";
            if in_derived {
                if let Some((file, name, formula)) = out.derived.last_mut() {
                    match key {
                        "file" => *file = value.into(),
                        "name" => *name = value.into(),
                        "formula" => *formula = value.into(),
                        _ => {}
                    }
                }
                continue;
            }
            match out.graphs.last_mut() {
                None => match key {
                    "graph_count" => {
                        out.graph_count = number().unwrap_or(1).clamp(1, MAX_GRAPHS);
                    }
                    "overlay_mode" => {
                        out.overlay_mode = OverlayMode::ALL
                            .into_iter()
                            .find(|&m| mode_name(m) == value)
                            .unwrap_or_default();
                    }
                    "sync_scale" => out.sync_scale = on,
                    "sync_timescale" => out.sync_timescale = on,
                    "sync_pan" => out.sync_pan = on,
                    "sync_time" => out.sync_time = on,
                    "grid_x" => out.grid_x = number().unwrap_or(0).min(10),
                    "grid_y" => out.grid_y = number().unwrap_or(0).min(10),
                    "sigma" => out.sigma_text = value.into(),
                    "diff" => out.diff_enabled = on,
                    "diff_a" => out.diff_a = number().unwrap_or(0).min(MAX_GRAPHS - 1),
                    "diff_b" => out.diff_b = number().unwrap_or(1).min(MAX_GRAPHS - 1),
                    _ => {}
                },
                Some(g) => {
                    let s = &mut g.state;
                    match key {
                        "source" => g.source = number().map(|i| (i, String::new())),
                        "file" => {
                            if let Some((_, name)) = &mut g.source {
                                *name = value.into();
                            }
                        }
                        "column" => g.column = Some(value.into()),
                        "xcolumn" => g.x_column = Some(value.into()),
                        "height" => {
                            s.height_ratio = value
                                .parse()
                                .ok()
                                .filter(|v: &f64| v.is_finite() && *v > 0.0)
                                .unwrap_or(1.0);
                        }
                        "visible" => s.visible = on,
                        "overlay" => s.overlay = on,
                        "overlay_to" => s.overlay_to = number().unwrap_or(0).min(MAX_GRAPHS - 1),
                        "side" => s.column = number().unwrap_or(0).min(MAX_GRAPHS - 1),
                        "outlier" => s.outlier = on,
                        "log_y" => s.log_y = on,
                        "xy_line" => s.xy_line = on,
                        "color" => s.color = number().unwrap_or(0).min(MAX_GRAPHS - 1),
                        "th_upper" => s.th_upper_text = value.into(),
                        "th_lower" => s.th_lower_text = value.into(),
                        "movavg" => s.movavg_text = value.into(),
                        "ymin" => s.ymin_text = value.into(),
                        "ymax" => s.ymax_text = value.into(),
                        _ => {}
                    }
                }
            }
        }
        Some(out)
    }
}

/// 保存したグラフの指定に合う、今のソースと列の番号。
/// 同じファイル名のソースを先に探し（同じ番号を優先）、なければ同じ番号のソースの同じ名前の列
pub fn resolve(sources: &[Source], g: &LayoutGraph) -> (Option<usize>, Option<usize>) {
    let Some((index, name)) = &g.source else {
        return (None, None);
    };
    let data = |i: usize| sources.get(i).and_then(|s| s.data.as_deref());
    let same = |i: usize| data(i).is_some_and(|d| d.display_name().eq_ignore_ascii_case(name));
    let column = |i: usize| {
        let wanted = g.column.as_ref()?;
        data(i)?.names.iter().position(|n| n == wanted)
    };
    let found = Some(*index)
        .filter(|&i| same(i))
        .or_else(|| (0..sources.len()).find(|&i| same(i)))
        .or_else(|| Some(*index).filter(|&i| column(i).is_some()));
    (found, found.and_then(column))
}

#[cfg(test)]
mod tests {
    use super::*;
    use hayanami::core::data::LogData;
    use std::sync::Arc;

    fn source(path: &str, names: &[&str]) -> Source {
        let cols = names.iter().map(|_| vec![]).collect();
        let names = names.iter().map(|s| s.to_string()).collect();
        Source {
            data: Some(Arc::new(LogData::new(path.into(), vec![], cols, names))),
            ..Source::default()
        }
    }

    #[test]
    fn saved_text_reads_back_the_same() {
        let layout = Layout {
            graph_count: 2,
            overlay_mode: OverlayMode::Normalize,
            sync_time: true,
            grid_x: 4,
            sigma_text: "2.5".into(),
            diff_b: 1,
            graphs: vec![LayoutGraph {
                state: GraphState {
                    height_ratio: 1.5,
                    th_upper_text: "10".into(),
                    ymin_text: "-1".into(),
                    ..GraphState::default()
                },
                source: Some((1, "a=b.csv".into())),
                column: Some("temp [C] ".into()),
                x_column: Some("time [s]".into()),
            }],
            derived: vec![("x.csv".into(), "p".into(), "[v]*2".into())],
            marks: vec![Mark {
                ts: 1234.5,
                memo: "開始 = ここ".into(),
            }],
            ..Layout::default()
        };
        let text = layout.to_text();
        let back = Layout::parse(&text).unwrap();
        assert_eq!(back.to_text(), text);
        assert_eq!(back.graphs[0].column.as_deref(), Some("temp [C] "));
        assert!(Layout::parse("DateTime,a\n").is_none());
    }

    #[test]
    fn graphs_find_their_data_again() {
        let sources = [
            source(r"C:\a\x.csv", &["v", "w"]),
            source(r"C:\a\y.csv", &["w"]),
        ];
        let graph = |i: usize, file: &str, col: &str| LayoutGraph {
            source: Some((i, file.into())),
            column: Some(col.into()),
            ..LayoutGraph::default()
        };
        // 読み込んだ順が違っても、ファイル名で探す
        assert_eq!(
            resolve(&sources, &graph(0, "Y.CSV", "w")),
            (Some(1), Some(0))
        );
        // 別のデータでも、同じ番号に同じ名前の列があれば使う
        assert_eq!(
            resolve(&sources, &graph(0, "z.csv", "w")),
            (Some(0), Some(1))
        );
        assert_eq!(resolve(&sources, &graph(1, "z.csv", "v")), (None, None));
    }
}
