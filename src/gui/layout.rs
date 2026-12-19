//! 表示レイアウト（グラフの並びと設定）の保存・読込。
//! ファイルの場所は利用者が選ぶ。データそのものは入れず、ファイル名と列名で選び直す

use super::state::{
    GRID_AUTO, GRID_LINES_MAX, GraphState, MAX_GRAPHS, Mark, OverlayMode, Source, add_mark,
};

/// 保存するファイルの拡張子
pub const EXTENSION: &str = "hylayout";

/// レイアウトのファイルか（拡張子で見分ける。大文字でもよい）
pub fn is_layout_path(path: &std::path::Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(EXTENSION))
}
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
    pub sync_scale: bool,
    pub sync_timescale: bool,
    pub sync_pan: bool,
    pub sync_time: bool,
    pub sigma_text: String,
    pub diff_enabled: bool,
    pub diff_a: usize,
    pub diff_b: usize,
    pub graphs: Vec<LayoutGraph>,
    /// 演算列（ファイル名, 列名, 式）
    pub derived: Vec<(String, String, String)>,
    /// 列の単位（ファイル名, 列名, 単位）
    pub units: Vec<(String, String, String)>,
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
        put("sync_scale", flag(self.sync_scale));
        put("sync_timescale", flag(self.sync_timescale));
        put("sync_pan", flag(self.sync_pan));
        put("sync_time", flag(self.sync_time));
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
            put("overlay", flag(s.overlay));
            put("overlay_to", &s.overlay_to.to_string());
            put("side", &s.column.to_string());
            put("outlier", flag(s.outlier));
            put("thin", flag(s.thin));
            put("color", &s.color.to_string());
            put("grid_x", &s.grid_x.to_string());
            put("grid_y", &s.grid_y.to_string());
            put("overlay_mode", mode_name(s.overlay_mode));
            put("log_y", flag(s.log_y));
            put("xy_line", flag(s.xy_line));
            put("th_upper", &one_line(&s.th_upper_text));
            put("th_lower", &one_line(&s.th_lower_text));
            put("movavg", &one_line(&s.movavg_text));
            put("thin_n", &one_line(&s.thin_text));
            put("ymin", &one_line(&s.ymin_text));
            put("ymax", &one_line(&s.ymax_text));
        }
        for (file, name, formula) in &self.derived {
            out.push("[derived]".into());
            out.push(format!("file={}", one_line(file)));
            out.push(format!("name={}", one_line(name)));
            out.push(format!("formula={}", one_line(formula)));
        }
        for (file, name, unit) in &self.units {
            out.push("[unit]".into());
            out.push(format!("file={}", one_line(file)));
            out.push(format!("name={}", one_line(name)));
            out.push(format!("unit={}", one_line(unit)));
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
        // [derived]・[unit] の節を読んでいる間は真
        let (mut in_derived, mut in_unit) = (false, false);
        for line in lines {
            if line == "[derived]" {
                (in_derived, in_unit) = (true, false);
                out.derived.push(Default::default());
                continue;
            }
            if line == "[unit]" {
                (in_derived, in_unit) = (false, true);
                out.units.push(Default::default());
                continue;
            }
            if line == "[graph]" {
                (in_derived, in_unit) = (false, false);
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
            if in_unit {
                if let Some((file, name, unit)) = out.units.last_mut() {
                    match key {
                        "file" => *file = value.into(),
                        "name" => *name = value.into(),
                        "unit" => *unit = value.into(),
                        _ => {}
                    }
                }
                continue;
            }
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
                    "sync_scale" => out.sync_scale = on,
                    "sync_timescale" => out.sync_timescale = on,
                    "sync_pan" => out.sync_pan = on,
                    "sync_time" => out.sync_time = on,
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
                        "overlay" => s.overlay = on,
                        "overlay_to" => s.overlay_to = number().unwrap_or(0).min(MAX_GRAPHS - 1),
                        "side" => s.column = number().unwrap_or(0).min(MAX_GRAPHS - 1),
                        "outlier" => s.outlier = on,
                        "thin" => s.thin = on,
                        "log_y" => s.log_y = on,
                        "xy_line" => s.xy_line = on,
                        "color" => s.color = number().unwrap_or(0).min(MAX_GRAPHS - 1),
                        // 目盛りと重複スケールはグラフごと。古いファイル（全体で 1 つ）は既定値のまま
                        "grid_x" => s.grid_x = number().unwrap_or(GRID_AUTO).min(GRID_LINES_MAX),
                        "grid_y" => s.grid_y = number().unwrap_or(GRID_AUTO).min(GRID_LINES_MAX),
                        "overlay_mode" => {
                            s.overlay_mode = OverlayMode::ALL
                                .into_iter()
                                .find(|&m| mode_name(m) == value)
                                .unwrap_or_default();
                        }
                        "th_upper" => s.th_upper_text = value.into(),
                        "th_lower" => s.th_lower_text = value.into(),
                        "movavg" => s.movavg_text = value.into(),
                        "thin_n" => s.thin_text = value.into(),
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
            sync_time: true,
            sigma_text: "2.5".into(),
            diff_b: 1,
            graphs: vec![LayoutGraph {
                state: GraphState {
                    height_ratio: 1.5,
                    grid_x: 4,
                    overlay_mode: OverlayMode::Normalize,
                    th_upper_text: "10".into(),
                    ymin_text: "-1".into(),
                    ..GraphState::default()
                },
                source: Some((1, "a=b.csv".into())),
                column: Some("temp [C] ".into()),
                x_column: Some("time [s]".into()),
            }],
            derived: vec![("x.csv".into(), "p".into(), "[v]*2".into())],
            units: vec![("x.csv".into(), "p".into(), "mV".into())],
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
        assert_eq!(back.units, layout.units);
        assert!(Layout::parse("DateTime,a\n").is_none());
    }

    #[test]
    fn old_files_use_default_grid_and_overlay_scale() {
        // 目盛りと重複スケールが全体で 1 つだった頃のファイル。グラフごとの値は既定（自動・絶対値統一）
        let text = "[HayanamiLayout]\r\ngraph_count=2\r\noverlay_mode=shared\r\ngrid_x=4\r\n\
                    grid_y=3\r\n[graph]\r\ncolumn=a\r\n[graph]\r\ncolumn=b\r\n";
        let back = Layout::parse(text).unwrap();
        assert_eq!(back.graphs.len(), 2);
        for g in &back.graphs {
            assert_eq!((g.state.grid_x, g.state.grid_y), (GRID_AUTO, GRID_AUTO));
            assert_eq!(g.state.overlay_mode, OverlayMode::Absolute);
        }
        // 新しいファイルはグラフごとに読む（範囲外の本数は上限にする）
        let text = "[HayanamiLayout]\r\n[graph]\r\ngrid_x=4\r\ngrid_y=99\r\noverlay_mode=normalize\r\n\
                    [graph]\r\n";
        let back = Layout::parse(text).unwrap();
        let s = &back.graphs[0].state;
        assert_eq!((s.grid_x, s.grid_y), (4, GRID_LINES_MAX));
        assert_eq!(s.overlay_mode, OverlayMode::Normalize);
        assert_eq!(back.graphs[1].state.grid_x, GRID_AUTO);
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

    #[test]
    fn layout_files_are_told_by_extension() {
        use std::path::Path;
        assert!(is_layout_path(Path::new(r"C:\a\b.hylayout")));
        assert!(is_layout_path(Path::new("B.HYLAYOUT")));
        assert!(!is_layout_path(Path::new("b.csv")));
        assert!(!is_layout_path(Path::new("hylayout")));
    }
}
