//! 画面の状態

use hayanami::core::data::LogData;
pub use hayanami::core::grouping::MAX_SOURCES;
use hayanami::core::scan::is_temp_dir_name;
use hayanami::core::text;
use hayanami::tr;
use std::sync::Arc;

/// グラフの枠の数の上限（表示設定で 1〜この値を選ぶ）。メモリ不足で落ちないための仮の値
pub const FRAMES_CAP: usize = 50;
/// グラフ 1 つに入れる線（列）の数の上限（表示設定で 1〜この値を選ぶ）
pub const LINES_CAP: usize = 50;
/// 線の数の上限（枠の数 × 1 枠の線の数）
pub const MAX_GRAPHS: usize = FRAMES_CAP * LINES_CAP;
pub const GRID_LINES_MIN: usize = 1;
pub const GRID_LINES_MAX: usize = 10;
/// 目盛り線の本数の「自動」。グラフの大きさで本数を決める
pub const GRID_AUTO: usize = 0;
pub fn grid_auto_label() -> &'static str {
    tr!("自動", "Auto")
}

/// 本数の選択欄の表示
pub fn grid_label(lines: usize) -> String {
    if lines == GRID_AUTO {
        grid_auto_label().to_string()
    } else {
        tr!(format!("{lines}本"), format!("{lines} lines"))
    }
}

/// 目盛りの区切りの数（本数 + 1）。`len` は軸の長さ、`spacing` は「自動」で空ける区切りの最小幅
pub fn grid_divs(lines: usize, len: f32, spacing: f32) -> i32 {
    if lines == GRID_AUTO {
        ((len / spacing) as i32).clamp(1, GRID_LINES_MAX as i32 + 1)
    } else {
        lines as i32 + 1
    }
}
pub const WHEEL_ZOOM_STEP_MIN: i32 = 1;
pub const WHEEL_ZOOM_STEP_MAX: i32 = 90;
pub const OUTLIER_SIGMA_DEFAULT: f64 = 3.0;
/// 既定の X 軸書式（m/d h:mm:ss）
pub const XAXIS_FORMAT_DEFAULT: &str = "%#m/%#d %#H:%M:%S";
/// グラフの幅と表示期間に合わせて書式と目盛りの本数を選ぶ指定（既定）
pub const XAXIS_AUTO: &str = "auto";
/// X 軸書式のプリセット（表示名, 書式）
pub fn xaxis_presets() -> [(&'static str, &'static str); 8] {
    [
        (tr!("自動（幅に合わせる）", "Auto (fit width)"), XAXIS_AUTO),
        ("yyyy/m/d h:mm:ss", "%Y/%#m/%#d %#H:%M:%S"),
        ("m/d h:mm:ss", XAXIS_FORMAT_DEFAULT),
        ("d h:mm:ss", "%#d %#H:%M:%S"),
        ("h:mm:ss", "%#H:%M:%S"),
        ("mm:ss", "%M:%S"),
        (
            tr!("h:mm:ss.000（ミリ秒）", "h:mm:ss.000 (ms)"),
            "%#H:%M:%S.%f",
        ),
        (tr!("mm:ss.000（ミリ秒）", "mm:ss.000 (ms)"), "%M:%S.%f"),
    ]
}

/// 読み込み済み（または読み込み中）のソース 1 つ
#[derive(Clone, Default)]
pub struct Source {
    /// 取り込みジョブとの対応づけ用の通し番号（削除で位置がずれても変わらない）
    pub id: u64,
    /// None は読込中
    pub data: Option<Arc<LogData>>,
    /// 時間ずらしの量（ミリ秒。data の時刻には反映済み）
    pub offset_ms: f64,
    /// 読み込んだファイル（読み込み直しに使う。結合で作ったデータは空）
    pub files: Vec<String>,
    /// 足した演算列（列名, 式）。読み込み直したら計算し直す
    pub derived: Vec<(String, String)>,
    /// 読み込みを始めた時点のファイルの大きさと更新日時（追記の自動追従に使う）
    pub stamp: Vec<FileStamp>,
    /// 列の単位（列名, 単位）。列名で持つので、読み込み直しや並べ替えでも外れない
    pub units: Vec<(String, String)>,
    /// 読み込みの指定（データ整理の「読み込み設定」。既定は全部自動）。読み込み直しにも使う
    pub read: hayanami::core::parser::ReadOptions,
    /// 読み込み設定を変えて読み込み直している間の新しい指定（読めたら read に入れる）
    pub read_next: Option<hayanami::core::parser::ReadOptions>,
    /// 値や時刻が変わるたびに増やす版（時間ずらし・読み込み直し。近似線が古いデータのものか見分ける）
    pub rev: u64,
}

/// ファイルの大きさと更新日時
pub type FileStamp = Option<(u64, std::time::SystemTime)>;

/// 今のファイルの大きさと更新日時（調べられないファイルは None）
pub fn file_stamps(files: &[String]) -> Vec<FileStamp> {
    files
        .iter()
        .map(|f| {
            let m = std::fs::metadata(f).ok()?;
            Some((m.len(), m.modified().ok()?))
        })
        .collect()
}

/// 一覧などに出すソース i の名前
pub fn source_label(sources: &[Source], i: usize) -> String {
    match sources.get(i).map(|s| &s.data) {
        Some(Some(d)) => file_label(sources, d),
        Some(None) => tr!("(読込中...)", "(loading...)").to_string(),
        None => String::new(),
    }
}

/// ファイル名。同じ名前の別のソースがあるときは、見分けられるようにフォルダ名を付ける。
/// フォルダ名まで同じとき（同じファイルを複数読んだときを含む）は、2 つ目以降に番号を付ける
pub fn file_label(sources: &[Source], data: &LogData) -> String {
    let path = data.filepath.as_str();
    let name = data.display_name();
    // 毎フレーム呼ぶので、小文字にした文字列は作らずに比べる
    let same_text = |a: &str, b: &str| {
        a.chars()
            .flat_map(char::to_lowercase)
            .eq(b.chars().flat_map(char::to_lowercase))
    };
    let same_name = |d: &LogData| !std::ptr::eq(d, data) && same_text(d.display_name(), name);
    let mut loaded = sources.iter().filter_map(|s| s.data.as_deref());
    if !loaded.clone().any(same_name) {
        return name.to_string();
    }
    let folder = shown_folder(path);
    // 自分より前にある、同じ表示になるソースの数
    let before = loaded
        .by_ref()
        .take_while(|d| !std::ptr::eq(*d, data))
        .filter(|d| same_name(d) && same_text(shown_folder(&d.filepath), folder))
        .count();
    let number = if before > 0 {
        format!("({})", before + 1)
    } else {
        String::new()
    };
    match (folder.is_empty(), number.is_empty()) {
        (false, _) => format!("{folder}{number}\\{name}"),
        (true, false) => format!("{number} {name}"),
        (true, true) => name.to_string(),
    }
}

/// 表示に使うフォルダ名。ZIP を展開した一時フォルダ（Hayanami_ と 16 進 8 桁）の名前は、
/// 見ても分からないので使わない（空を返す）
fn shown_folder(path: &str) -> &str {
    let name = text::base_name(path);
    let folder = text::base_name(path[..path.len() - name.len()].trim_end_matches(['\\', '/']));
    if is_temp_dir_name(folder) { "" } else { folder }
}

/// 目印（時刻とメモ）
#[derive(Debug, Clone, PartialEq)]
pub struct Mark {
    pub ts: f64,
    pub memo: String,
}

/// 時刻の順を保って目印を足し、その位置を返す
pub fn add_mark(marks: &mut Vec<Mark>, ts: f64, memo: String) -> usize {
    let at = marks.partition_point(|m| m.ts <= ts);
    marks.insert(at, Mark { ts, memo });
    at
}

/// 重ね表示のスケール
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OverlayMode {
    /// 絶対値統一（重ね先の線と同じ軸）
    #[default]
    Absolute,
    /// 実数値共有（投影のみ右軸）
    Shared,
    /// 正規化（0〜100%）
    Normalize,
}

impl OverlayMode {
    pub const ALL: [OverlayMode; 3] = [
        OverlayMode::Absolute,
        OverlayMode::Shared,
        OverlayMode::Normalize,
    ];
    pub fn label(self) -> &'static str {
        match self {
            OverlayMode::Absolute => {
                tr!("絶対値統一（元の線と同じ軸）", "Single axis (same as base)")
            }
            OverlayMode::Shared => tr!("実数値共有（投影のみ右軸）", "Right axis (overlay only)"),
            OverlayMode::Normalize => tr!("正規化（0〜100%）", "Normalized (0-100%)"),
        }
    }
}

/// グラフの色
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ColorPreset {
    /// グラフごとに 10 色を順に割り当て
    #[default]
    Varied,
    /// 全グラフを 1 色（パレット番号 0〜9）
    Single(usize),
}

/// 表示設定（色・X 軸書式・ホイールの刻み幅・欠損の描き方）
#[derive(Debug, Clone, PartialEq)]
pub struct DisplaySettings {
    pub theme: super::theme::ThemeMode,
    pub color: ColorPreset,
    pub xaxis_format: String,
    pub wheel_normal: i32,
    pub wheel_fine: i32,
    /// 値がない所で線を切る（偽なら前後の点をつなぐ）
    pub break_gaps: bool,
    /// グラフの枠の数の上限（1〜FRAMES_CAP）
    pub max_frames: usize,
    /// グラフ 1 つに入れる線の数の上限（1〜LINES_CAP）
    pub max_lines: usize,
    /// 年が最後で日と月を決められない日付（04/05/2026 など）を「日/月/年」と読む（偽なら「月/日/年」）
    pub day_first: bool,
}

impl Default for DisplaySettings {
    fn default() -> Self {
        Self {
            theme: super::theme::ThemeMode::System,
            color: ColorPreset::Varied,
            xaxis_format: XAXIS_AUTO.to_string(),
            wheel_normal: 20,
            wheel_fine: 5,
            break_gaps: false,
            max_frames: FRAMES_CAP,
            max_lines: LINES_CAP,
            day_first: false,
        }
    }
}

/// グラフ 1 つ分の状態
#[derive(Debug, Clone, PartialEq)]
pub struct GraphState {
    pub src: Option<usize>,
    pub col: Option<usize>,
    /// 横軸にする列（同じデータの列）。None は時刻。指定すると XY 表示
    pub x_col: Option<usize>,
    /// XY 表示の点を時刻の順に線でつなぐ
    pub xy_line: bool,
    /// 表示範囲（ms）。max <= min は「データ全体」
    pub view_min: f64,
    pub view_max: f64,
    pub height_ratio: f64,
    pub overlay: bool,
    /// 重ね先のグラフ番号（`overlay` が真のときだけ意味がある）
    pub overlay_to: usize,
    /// 表示する列（0 = 左、1 = 右）。先頭のグラフは常に左
    pub column: usize,
    pub outlier: bool,
    /// 間引き（thin_text の点ごとに 1 点だけ使う）。重ねた線は重ね先の値を使う
    pub thin: bool,
    pub thin_text: String,
    /// Y 軸を対数にする
    pub log_y: bool,
    /// 線の色の番号。並べ替えてもグラフと一緒に移動する
    pub color: usize,
    /// X 軸・Y 軸の目盛り線の本数（GRID_AUTO は自動）。重ねた線は重ね先の値で描く
    pub grid_x: usize,
    pub grid_y: usize,
    /// 重ねた線のスケール。重ね先のグラフの値をグループ全体に使う
    pub overlay_mode: OverlayMode,
    // 入力欄の文字列（値は使うときに解釈する）
    pub th_upper_text: String,
    pub th_lower_text: String,
    pub movavg_text: String,
    pub ymin_text: String,
    pub ymax_text: String,
    /// レイアウトから読んだが、相手のデータがまだ読み込まれていない線。
    /// 同じ名前のファイルを読み込んだときに結び付ける（グラフと一緒に番号を移る）
    pub waiting: Option<WaitingLine>,
    /// 近似線（線を置き換えたら描かない。レイアウトには保存しない）
    pub trend: Option<Trend>,
}

impl Source {
    /// 列 name の単位（付けていなければ None）
    pub fn unit(&self, name: &str) -> Option<&str> {
        self.units
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, u)| u.as_str())
    }

    /// 列 name の単位を unit にする（空なら外す）
    pub fn set_unit(&mut self, name: &str, unit: &str) {
        let unit = unit.trim();
        self.units.retain(|(n, _)| n != name);
        if !unit.is_empty() {
            self.units.push((name.to_string(), unit.to_string()));
        }
    }
}

/// 名前に単位を「名前 [単位]」の形で添える
pub fn with_unit(name: &str, unit: Option<&str>) -> String {
    match unit {
        Some(u) => format!("{name} [{u}]"),
        None => name.to_string(),
    }
}

/// 単位の窓に出す候補の上限
const UNIT_CHOICES_MAX: usize = 24;

/// 列名の言葉から思いつく単位（言葉は小文字で比べる）
const UNIT_HINTS: &[(&[&str], &[&str])] = &[
    (&["temp", "温度"], &["℃"]),
    (&["volt", "電圧"], &["V", "mV"]),
    (&["curr", "amp", "電流"], &["A", "mA"]),
    (&["press", "圧力"], &["kPa", "MPa"]),
    (&["speed", "vel", "速度", "車速"], &["km/h", "m/s"]),
    (&["rpm", "回転"], &["rpm"]),
    (&["freq", "周波数"], &["Hz"]),
    (&["power", "電力"], &["W", "kW"]),
    (&["torque", "トルク"], &["N·m"]),
    (&["acc", "加速度"], &["m/s²", "G"]),
    (&["humid", "湿度"], &["%RH"]),
    (&["load", "force", "荷重"], &["N", "kN"]),
    (&["pos", "disp", "変位", "位置"], &["mm", "m"]),
];

/// どの列にもよく使う単位
const COMMON_UNITS: &[&str] = &[
    "V", "mV", "A", "mA", "℃", "%", "Hz", "rpm", "kPa", "MPa", "m/s", "km/h", "m/s²", "N", "N·m",
    "W", "kW", "mm", "m", "s", "ms", "g",
];

/// 単位の窓に出す候補。列名から思いつくもの（末尾の [単位]・(単位) と言葉）→ ほかの列で使った単位
/// → よく使う単位の順で、重なりは除く
pub fn unit_choices<'a>(name: &str, used: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut push = |u: &str| {
        let u = u.trim();
        if !u.is_empty() && !out.iter().any(|x| x == u) && out.len() < UNIT_CHOICES_MAX {
            out.push(u.to_string());
        }
    };
    // 「温度 [℃]」「flow(L/min)」のように名前の末尾に括弧で書いてある単位
    let trimmed = name.trim_end();
    for (open, close) in [('[', ']'), ('(', ')'), ('（', '）')] {
        if let Some(rest) = trimmed.strip_suffix(close)
            && let Some((_, inner)) = rest.rsplit_once(open)
            && !inner.is_empty()
            && inner.chars().count() <= 8
            && !inner.contains(' ')
        {
            push(inner);
        }
    }
    let lower = name.to_lowercase();
    for (words, units) in UNIT_HINTS {
        if words.iter().any(|w| lower.contains(w)) {
            units.iter().for_each(|u| push(u));
        }
    }
    used.into_iter().for_each(&mut push);
    COMMON_UNITS.iter().for_each(|u| push(u));
    out
}

impl GraphState {
    /// 始めのグラフの並び（色の数だけ。目盛り線の本数は grid_x・grid_y）
    pub fn initial(grid_x: usize, grid_y: usize) -> Vec<GraphState> {
        (0..PALETTE.len())
            .map(|color| GraphState {
                color,
                grid_x,
                grid_y,
                ..GraphState::default()
            })
            .collect()
    }
}

/// グラフに重ねる近似線
#[derive(Debug, Clone, PartialEq)]
pub struct Trend {
    /// 近似したデータ（ソースの id, 列, データの版）。グラフの線やデータが変わったら描かない
    pub line: (u64, usize, u64),
    /// x = 0 の時刻（ms）。演算列の fit と同じく、データの最初の行
    pub origin: f64,
    /// 近似した時刻の範囲（ms）
    pub span: (f64, f64),
    pub fit: hayanami::core::fit::Fit,
}

impl Trend {
    /// 時刻 t（ms）での近似の値
    pub fn at(&self, t: f64) -> f64 {
        self.fit.eval((t - self.origin) / 1000.0)
    }

    /// グラフ g の今の線とデータで近似したものか（ソースの並べ替え・ビューの切り替えでも id で見る）
    pub fn matches(&self, g: &GraphState, sources: &[Source]) -> bool {
        g.src
            .and_then(|s| sources.get(s))
            .zip(g.col)
            .is_some_and(|(s, col)| (s.id, col, s.rev) == self.line)
    }
}

/// 結び付けを待っている線（ファイル名と列名で探す）
#[derive(Debug, Clone, PartialEq)]
pub struct WaitingLine {
    /// レイアウトに記録したソースの番号とファイル名
    pub index: usize,
    pub file: String,
    pub column: String,
    /// 横軸にしていた列（時刻なら None）
    pub x_column: Option<String>,
}

impl WaitingLine {
    /// data がこの線の相手なら（列, 横軸の列）
    pub fn find_in(&self, data: &LogData) -> Option<(usize, Option<usize>)> {
        if !data.display_name().eq_ignore_ascii_case(&self.file) {
            return None;
        }
        let pos = |name: &str| data.names.iter().position(|n| n == name);
        let col = pos(&self.column)?;
        Some((col, self.x_column.as_deref().and_then(pos)))
    }
}

impl Default for GraphState {
    fn default() -> Self {
        Self {
            src: None,
            col: None,
            x_col: None,
            xy_line: false,
            view_min: 0.0,
            view_max: 0.0,
            height_ratio: 1.0,
            overlay: false,
            overlay_to: 0,
            column: 0,
            outlier: false,
            thin: false,
            thin_text: String::new(),
            log_y: false,
            color: 0,
            grid_x: GRID_AUTO,
            grid_y: GRID_AUTO,
            overlay_mode: OverlayMode::Absolute,
            th_upper_text: String::new(),
            th_lower_text: String::new(),
            movavg_text: String::new(),
            ymin_text: String::new(),
            ymax_text: String::new(),
            waiting: None,
            trend: None,
        }
    }
}

impl GraphState {
    /// 表示範囲を指定する（(0, 0) は「データ全体」）
    pub fn set_view(&mut self, min: f64, max: f64) {
        (self.view_min, self.view_max) = (min, max);
    }

    /// データを選び直したとき、今の表示範囲に何も入らないなら全体表示に戻す
    pub fn drop_view_outside(&mut self, data: &LogData) {
        if let (Some(first), Some(last)) = (data.first_ts(), data.last_ts())
            && self.view_max > self.view_min
            && (self.view_max < first || self.view_min > last)
        {
            self.set_view(0.0, 0.0);
        }
    }

    /// 数値の欄を解釈する（空欄は無効、strtod で 1 文字でも読めれば有効）
    fn parse_number(s: &str) -> Option<f64> {
        if s.is_empty() {
            return None;
        }
        text::strtod_prefix(s.as_bytes()).map(|(v, _)| v)
    }

    pub fn th_upper(&self) -> Option<f64> {
        Self::parse_number(&self.th_upper_text)
    }

    pub fn th_lower(&self) -> Option<f64> {
        Self::parse_number(&self.th_lower_text)
    }

    /// 間引きの間隔（チェックがあり、2 以上のときだけ）
    pub fn thin_step(&self) -> Option<usize> {
        let n = text::atoi(self.thin_text.as_bytes());
        (self.thin && n >= 2).then_some(n as usize)
    }

    /// 移動平均の区間数（2 以上）
    pub fn movavg(&self) -> Option<usize> {
        let w = text::atoi(self.movavg_text.as_bytes());
        (w >= 2).then_some(w as usize)
    }

    /// 自動の Y 範囲 auto に、入力された下限・上限を当てはめた範囲（片方だけでもよい）。
    /// 片方の値が自動の範囲の外にあるときは、もう片方は自動の幅だけ離す
    pub fn y_bounds(&self, auto: (f64, f64)) -> (f64, f64) {
        let number = |s: &str| Self::parse_number(s).filter(|v| v.is_finite());
        let width = Some(auto.1 - auto.0).filter(|w| *w > 0.0).unwrap_or(1.0);
        match (number(&self.ymin_text), number(&self.ymax_text)) {
            (Some(lo), Some(hi)) if lo < hi => (lo, hi),
            (Some(lo), None) if lo < auto.1 => (lo, auto.1),
            (Some(lo), None) => (lo, lo + width),
            (None, Some(hi)) if auto.0 < hi => (auto.0, hi),
            (None, Some(hi)) => (hi - width, hi),
            _ => auto,
        }
    }

    /// 自分の枠を持つグラフか（他のグラフへ重ねて隠れていない）。画面に枠として出るのはこのグラフだけ
    pub fn is_frame(&self, gi: usize) -> bool {
        gi == 0 || !self.overlay
    }

    /// 枠に付く設定（表示範囲・高さ・列・目盛り・重複スケール）を other から写す。
    /// 重ね先の線を外して、重ねていた線が枠を引き継ぐときに使う
    fn take_frame_of(&mut self, other: &GraphState) {
        self.view_min = other.view_min;
        self.view_max = other.view_max;
        self.height_ratio = other.height_ratio;
        self.column = other.column;
        self.grid_x = other.grid_x;
        self.grid_y = other.grid_y;
        self.overlay_mode = other.overlay_mode;
        self.thin = other.thin;
        self.thin_text.clone_from(&other.thin_text);
        self.overlay = false;
    }
}

/// グラフの数は置いた線の数で決まる（新しい画面）。
/// graphs[..count] が使っているグラフで、その後ろは空き（色の番号だけを持つ）
///
/// 線（ソース src の列 col）を末尾の空きに置き、その番号を返す。空きがなければ None。
/// 重ねる・間に入れるときは、続けて merge_graph や place_graph で動かす
pub fn append_graph(
    graphs: &mut Vec<GraphState>,
    count: &mut usize,
    src: usize,
    col: usize,
) -> Option<usize> {
    let gi = *count;
    if gi >= MAX_GRAPHS {
        return None;
    }
    ensure_slots(graphs, gi + 1);
    let slot = &mut graphs[gi];
    *slot = GraphState {
        src: Some(src),
        col: Some(col),
        color: slot.color,
        // 新しいグラフは左の列の末尾。右の列だけのときも先頭の列に置く
        column: 0,
        ..GraphState::default()
    };
    *count += 1;
    Some(gi)
}

/// graphs を n 個以上にする。足した空きの色は番号順にパレットを回す
pub fn ensure_slots(graphs: &mut Vec<GraphState>, n: usize) {
    while graphs.len() < n {
        let color = graphs.len() % PALETTE.len();
        graphs.push(GraphState {
            color,
            ..GraphState::default()
        });
    }
}

/// 枠の数（自分の枠を持つ線の数）
pub fn frame_count(graphs: &[GraphState]) -> usize {
    (0..graphs.len()).filter(|&i| graphs[i].is_frame(i)).count()
}

/// 線 i を重ねている先の枠（重ねていない・重ね先が範囲外や自分自身なら None）
pub fn overlay_target(graphs: &[GraphState], i: usize) -> Option<usize> {
    let g = &graphs[i];
    (!g.is_frame(i) && g.overlay_to < graphs.len() && g.overlay_to != i).then_some(g.overlay_to)
}

/// 枠 ti へ重ねた線の番号（小さい順）
pub fn overlays_of(graphs: &[GraphState], ti: usize) -> impl Iterator<Item = usize> + '_ {
    (0..graphs.len()).filter(move |&i| overlay_target(graphs, i) == Some(ti))
}

/// 枠 ti に入っている線の数（自分と、重ねた線）
pub fn lines_in_frame(graphs: &[GraphState], ti: usize) -> usize {
    1 + overlays_of(graphs, ti).count()
}

/// 重ねた線を、重ね先の枠のすぐ後ろへ並べ直す（G3 の枠に重ねた線が G2 になる、のような逆転をなくす）。
/// 枠どうしの順番は変えない。戻り値は「元の番号 → 新しい番号」。並びが変わらなければ None
pub fn group_overlays(graphs: &mut [GraphState]) -> Option<Vec<usize>> {
    let n = graphs.len();
    let frame = |i: usize| graphs[i].is_frame(i);
    // 毎フレーム呼ぶ。どの重ねた線も直前の枠へ重ねていれば並んでいるので、何も作らずに抜ける
    let mut last_frame = 0;
    let grouped = (0..n).all(|i| {
        if frame(i) {
            last_frame = i;
            true
        } else {
            graphs[i].overlay_to == last_frame && last_frame != i
        }
    });
    if grouped {
        return None;
    }
    // 枠ごとの重ねた線（番号の順）
    let mut members: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut stray = Vec::new();
    for i in (0..n).filter(|&i| !frame(i)) {
        match graphs[i].overlay_to {
            t if t < n && t != i && frame(t) => members[t].push(i),
            _ => stray.push(i),
        }
    }
    let mut order = Vec::with_capacity(n);
    for i in (0..n).filter(|&i| frame(i)) {
        order.push(i);
        order.append(&mut members[i]);
    }
    // 重ね先が枠でない線（通常は起きない）は後ろへ
    order.extend(stray);
    if order.iter().enumerate().all(|(k, &i)| k == i) {
        return None;
    }
    let slots: Vec<usize> = (0..n).collect();
    Some(apply_order(graphs, &slots, &order))
}

/// slots の位置へ order の順にグラフを並べ直し、重ね先の番号も付け替える。
/// 戻り値は「元の番号 → 新しい番号」（slots にない番号はそのまま）
fn apply_order(graphs: &mut [GraphState], slots: &[usize], order: &[usize]) -> Vec<usize> {
    let old = graphs.to_vec();
    let mut moved: Vec<usize> = (0..graphs.len()).collect();
    for (&slot, &src) in slots.iter().zip(order) {
        graphs[slot] = old[src].clone();
        moved[src] = slot;
    }
    for g in graphs.iter_mut() {
        if let Some(&m) = moved.get(g.overlay_to) {
            g.overlay_to = m;
        }
    }
    moved
}

/// 間引いたデータ（step 行ごとに 1 行。最後の行は残す）。keep の列だけ値を写し、
/// 他の列は空にする（列の番号と名前はそのまま）
pub fn thinned(data: &LogData, keep: &[usize], step: usize) -> LogData {
    let n = data.count();
    let mut rows: Vec<usize> = (0..n).step_by(step.max(1)).collect();
    if n > 0 && rows.last() != Some(&(n - 1)) {
        rows.push(n - 1);
    }
    let ts = rows.iter().map(|&r| data.ts[r]).collect();
    let cols = (0..data.column_count())
        .map(|c| {
            if keep.contains(&c) {
                rows.iter().map(|&r| data.cols[c][r]).collect()
            } else {
                Vec::new()
            }
        })
        .collect();
    LogData::new(data.filepath.clone(), ts, cols, data.names.clone())
}

/// グラフ gi の線を外し、後ろのグラフを詰める。戻り値は「元の番号 → 新しい番号」（外した線は None）。
///
/// - 外した線の枠へ重ねていた線があれば、最初の 1 本がその枠（位置・設定）を引き継ぎ、残りはそこへ重ね直す
/// - 先頭のグラフは常に自分の枠を持つ。先頭が空いたら、左の列で次に来る枠を先頭へ出す
/// - 外した線の色は空きへ回し、色が重ならないようにする
pub fn remove_graph(
    graphs: &mut [GraphState],
    count: &mut usize,
    gi: usize,
) -> Option<Vec<Option<usize>>> {
    let n = *count;
    if gi >= n || n > graphs.len() {
        return None;
    }
    let mut map: Vec<Option<usize>> = (0..n).map(Some).collect();
    map[gi] = None;
    let removed_color = graphs[gi].color;
    // 枠を引き継ぐ線（外した線へ重ねていた最初の線）
    let heir = graphs[gi]
        .is_frame(gi)
        .then(|| overlays_of(&graphs[..n], gi).next())
        .flatten();
    // 消す枠の番号。引き継ぐ線があれば、その線を gi の位置へ移して、元の位置を消す
    let hole = match heir {
        Some(h) => {
            let frame = graphs[gi].clone();
            graphs[gi] = graphs[h].clone();
            graphs[gi].take_frame_of(&frame);
            map[h] = Some(gi);
            h
        }
        None => gi,
    };
    // hole を詰める
    graphs[hole..n].rotate_left(1);
    for m in map.iter_mut().flatten() {
        if *m > hole {
            *m -= 1;
        }
    }
    let last = n - 1;
    graphs[last] = GraphState {
        color: removed_color,
        ..GraphState::default()
    };
    *count = last;
    // 重ね先の番号を付け替える（gi の枠を引き継いだ線は gi のまま）
    for g in graphs[..last].iter_mut() {
        g.overlay_to = if g.overlay_to == gi && heir.is_some() {
            gi
        } else {
            map.get(g.overlay_to).copied().flatten().unwrap_or(0)
        };
    }
    if last > 0 && graphs[0].overlay {
        // 先頭が重ねた線になった：左の列の最初の枠を先頭へ出す
        let left = graphs[..last]
            .iter()
            .filter(|g| !g.overlay)
            .map(|g| g.column)
            .min();
        let first = (0..last).find(|&i| !graphs[i].overlay && Some(graphs[i].column) == left);
        if let Some(f) = first {
            graphs[..=f].rotate_right(1);
            let shift = |k: usize| match k.cmp(&f) {
                std::cmp::Ordering::Less => k + 1,
                std::cmp::Ordering::Equal => 0,
                std::cmp::Ordering::Greater => k,
            };
            for m in map.iter_mut().flatten() {
                *m = shift(*m);
            }
            for g in graphs[..last].iter_mut() {
                g.overlay_to = shift(g.overlay_to);
            }
        }
    }
    if last > 0 {
        let g = &mut graphs[0];
        g.overlay = false;
        compact_columns(&mut graphs[..last]);
    }
    Some(map)
}

/// 表示中のグラフを並べ替える。from は動かすグラフ、to は表示中のグラフの何番目の前へ入れるか
/// （末尾なら表示中の数）。非表示のグラフは位置を変えない。
/// 戻り値は「元の番号 → 新しい番号」。並びが変わらなければ None
pub fn reorder_graphs(graphs: &mut [GraphState], from: usize, to: usize) -> Option<Vec<usize>> {
    let slots: Vec<usize> = (0..graphs.len())
        .filter(|&i| graphs[i].is_frame(i))
        .collect();
    let at = slots.iter().position(|&i| i == from)?;
    let to = to.min(slots.len());
    let to = if to > at { to - 1 } else { to };
    if to == at {
        return None;
    }
    let mut order = slots.clone();
    order.remove(at);
    order.insert(to, from);
    // 先頭の番号は常に左の列。別の列のグラフが先頭へ来ないよう、左の列の先頭を前へ出す
    if let Some(p) = order.iter().position(|&i| graphs[i].column == 0) {
        let head = order.remove(p);
        order.insert(0, head);
    }
    if order == slots {
        return None;
    }
    let moved = apply_order(graphs, &slots, &order);
    // 先頭は常に表示で、他のグラフへ重ねない
    graphs[0].overlay = false;
    graphs[0].column = 0;
    Some(moved)
}

/// グラフ from を、列 column の表示中の何番目の前へ移す（番号は reorder_graphs の to と同じ）。
/// 並びも列も変わらなければ None
pub fn place_graph(
    graphs: &mut [GraphState],
    from: usize,
    to: usize,
    column: usize,
) -> Option<Vec<usize>> {
    let changed = graphs.get(from)?.column != column;
    graphs[from].column = column;
    // 左端の列が空になったら（先頭のグラフだけの列を右へ移したとき）、全体を左へ詰める
    let left = used_columns(graphs).first().copied().unwrap_or(0);
    for g in graphs.iter_mut() {
        g.column = g.column.saturating_sub(left);
    }
    match reorder_graphs(graphs, from, to) {
        Some(moved) => Some(moved),
        None if changed => Some((0..graphs.len()).collect()),
        None => None,
    }
}

/// 重ねて隠れているグラフ from を独立させ、列 column の表示中（from を除く）の k 番目の前へ置く。
/// 戻り値は「元の番号 → 新しい番号」。番号が変わらなければ None
pub fn split_graph(
    graphs: &mut [GraphState],
    from: usize,
    k: usize,
    column: usize,
) -> Option<Vec<usize>> {
    let g = graphs.get_mut(from)?;
    (g.overlay, g.column) = (false, column);
    let pos = (0..from).filter(|&i| graphs[i].is_frame(i)).count();
    place_graph(graphs, from, if k > pos { k + 1 } else { k }, column)
}

/// グラフ from が列に 1 つだけで、左から at 番目の新しい列がそのすぐ左右になるか（動かしても変わらない）
pub fn alone_beside(graphs: &[GraphState], from: usize, at: usize) -> bool {
    let column = graphs[from].column;
    let alone = graphs
        .iter()
        .enumerate()
        .all(|(i, g)| i == from || !g.is_frame(i) || g.column != column);
    let rank = used_columns(graphs).iter().filter(|&&c| c < column).count();
    alone && (at == rank || at == rank + 1)
}

/// グラフ from を、左から at 番目（0 から。列の数なら右端の次）の新しい列へ移す。
/// 番号は右の列のグラフより前になる。何も変わらなければ None
pub fn place_in_new_column(
    graphs: &mut [GraphState],
    from: usize,
    at: usize,
) -> Option<Vec<usize>> {
    if from >= graphs.len() || alone_beside(graphs, from, at) {
        return None;
    }
    let used = used_columns(graphs);
    let column = match used.get(at) {
        // 挿し込む位置から右の列を 1 つずつずらして空ける
        Some(&c) => {
            for (i, g) in graphs.iter_mut().enumerate() {
                if i != from && g.column >= c {
                    g.column += 1;
                }
            }
            c
        }
        None => used.last().map_or(0, |c| c + 1),
    };
    let visible = (0..graphs.len()).filter(|&i| graphs[i].is_frame(i));
    let to = visible
        .clone()
        .position(|i| i != from && graphs[i].column > column)
        .unwrap_or_else(|| visible.count());
    let count = graphs.len();
    // 並びも from の列の値も同じまま、他の列だけがずれる場合がある
    Some(place_graph(graphs, from, to, column).unwrap_or_else(|| (0..count).collect()))
}

/// 表示中のグラフが使っている列の値（昇順・重複なし）。先頭のグラフは常に左端の列にある
pub fn used_columns(graphs: &[GraphState]) -> Vec<usize> {
    let mut used: Vec<usize> = graphs
        .iter()
        .enumerate()
        .filter(|(i, g)| g.is_frame(*i))
        .map(|(_, g)| g.column)
        .collect();
    used.sort_unstable();
    used.dedup();
    used
}

/// 列の値を左から 0, 1, 2… に詰め直す（移動で空いた列をなくす）
pub fn compact_columns(graphs: &mut [GraphState]) {
    let used = used_columns(graphs);
    for g in graphs.iter_mut() {
        g.column = used.iter().filter(|&&c| c < g.column).count();
    }
}

/// グラフ from を表示中のグラフ to へ重ねて合体する（from の行は隠れる）。
/// 先頭は合体させられない。from へ重ねていたグラフは to へ付け替える。成功したら true
pub fn merge_graph(graphs: &mut [GraphState], from: usize, to: usize) -> bool {
    let n = graphs.len();
    if from == 0 || from == to || from >= n || to >= n {
        return false;
    }
    if !graphs[from].is_frame(from) || !graphs[to].is_frame(to) {
        return false;
    }
    for (i, g) in graphs.iter_mut().enumerate() {
        if i != from && g.overlay && g.overlay_to == from {
            g.overlay_to = to;
            if i == to {
                g.overlay = false;
            }
        }
    }
    graphs[from].overlay = true;
    graphs[from].overlay_to = to;
    true
}

/// 「グラフ別配色」のパレット
pub const PALETTE: [(u8, u8, u8); 10] = [
    (0, 100, 210),
    (160, 140, 0),
    (30, 150, 60),
    (230, 140, 0),
    (150, 60, 190),
    (0, 160, 160),
    (200, 80, 140),
    (70, 120, 100),
    (80, 80, 220),
    (170, 90, 40),
];

/// グラフの線の色
pub fn graph_line_color(settings: &DisplaySettings, color: usize) -> egui::Color32 {
    let idx = match settings.color {
        ColorPreset::Varied => color,
        ColorPreset::Single(i) => i,
    };
    palette_color(idx)
}

/// 色番号の色（画面の明暗に合わせる）
fn palette_color(idx: usize) -> egui::Color32 {
    let (r, g, b) = PALETTE[idx % PALETTE.len()];
    super::theme::line_color(egui::Color32::from_rgb(r, g, b))
}

/// 重ねた線の色。単色の設定では元の線と同じ色になるので、残りの色を重ねた順（order）に割り当てる
pub fn overlay_line_color(settings: &DisplaySettings, color: usize, order: usize) -> egui::Color32 {
    let ColorPreset::Single(base) = settings.color else {
        return graph_line_color(settings, color);
    };
    let n = PALETTE.len();
    palette_color((base + 1 + order % (n - 1)) % n)
}

/// 区間の長さの文言（行番号のデータは行数）
pub fn length_text(ms: f64, row_axis: bool) -> String {
    if row_axis {
        tr!(
            format!("{:.0}行", ms / 1000.0),
            format!("{:.0} rows", ms / 1000.0)
        )
    } else {
        format_elapsed(ms / 1000.0)
    }
}

/// 経過秒を「12.3秒」「1分05秒」にする
pub fn format_elapsed(seconds: f64) -> String {
    if seconds < 60.0 {
        tr!(format!("{seconds:.1}秒"), format!("{seconds:.1} s"))
    } else {
        let total = (seconds + 0.5) as i64;
        tr!(
            format!("{}分{:02}秒", total / 60, total % 60),
            format!("{} min {:02} s", total / 60, total % 60)
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unit_choices_start_from_the_column_name() {
        // 末尾の括弧の単位 → 言葉から思いつく単位 → 使った単位 → よく使う単位
        let c = unit_choices("Temp (degC)", ["bar"]);
        assert_eq!(&c[..3], ["degC", "℃", "bar"]);
        assert!(c.contains(&"V".to_string()));
        // 重なりは 1 つにし、上限を超えない
        let c = unit_choices("電圧[V]", ["V", "mV", "V"]);
        assert_eq!(&c[..2], ["V", "mV"]);
        assert_eq!(c.iter().filter(|u| *u == "V").count(), 1);
        assert!(c.len() <= UNIT_CHOICES_MAX);
        // 空白の入った括弧は単位とみなさない
        assert_ne!(unit_choices("x (raw data)", [])[0], "raw data");
    }

    #[test]
    fn auto_grid_follows_the_axis_length() {
        // 指定した本数は、大きさに関係なく本数 + 1
        assert_eq!(grid_divs(4, 10.0, 40.0), 5);
        // 自動は、区切りが spacing より狭くならない数
        assert_eq!(grid_divs(GRID_AUTO, 210.0, 40.0), 5);
        // 狭くても 1、広くても上限の本数まで
        assert_eq!(grid_divs(GRID_AUTO, 20.0, 40.0), 1);
        assert_eq!(
            grid_divs(GRID_AUTO, 9000.0, 40.0),
            GRID_LINES_MAX as i32 + 1
        );
    }

    #[test]
    fn folder_is_shown_only_for_shared_file_names() {
        let source = |path: &str| Source {
            id: 0,
            data: Some(Arc::new(LogData::new(path.into(), vec![], vec![], vec![]))),
            ..Source::default()
        };
        let s = [
            source(r"C:\d\a\t.csv"),
            source(r"C:\d\b\t.csv"),
            source(r"C:\d\b\u.csv"),
        ];
        assert_eq!(source_label(&s, 0), r"a\t.csv");
        assert_eq!(source_label(&s, 1), r"b\t.csv");
        assert_eq!(source_label(&s, 2), "u.csv");
        // ZIP の展開先の一時フォルダ名は出さないが、似た名前のフォルダは出す
        let s = [
            source(r"C:\tmp\Hayanami_0A1B2C3D\t.csv"),
            source(r"C:\tmp\Hayanami_data\t.csv"),
        ];
        assert_eq!(source_label(&s, 0), "t.csv");
        assert_eq!(source_label(&s, 1), r"Hayanami_data\t.csv");
        // フォルダ名まで同じときは、2 つ目以降に番号を付ける
        let s = [
            source(r"C:\a\data\t.csv"),
            source(r"C:\b\Data\t.csv"),
            source(r"C:\c\data\t.csv"),
            source(r"C:\tmp\Hayanami_0A1B2C3D\u.csv"),
            source(r"C:\tmp\Hayanami_4E5F6A7B\u.csv"),
        ];
        assert_eq!(source_label(&s, 0), r"data\t.csv");
        assert_eq!(source_label(&s, 1), r"Data(2)\t.csv");
        assert_eq!(source_label(&s, 2), r"data(3)\t.csv");
        assert_eq!(source_label(&s, 3), "u.csv");
        assert_eq!(source_label(&s, 4), "(2) u.csv");
        // 同じファイルを 2 回読んだときも番号を付ける
        let s = [source(r"C:\a\data\t.csv"), source(r"C:\a\data\t.csv")];
        assert_eq!(source_label(&s, 0), r"data\t.csv");
        assert_eq!(source_label(&s, 1), r"data(2)\t.csv");
    }

    #[test]
    fn view_is_kept_only_while_it_shows_new_data() {
        let d = LogData::new(
            "a".into(),
            vec![100.0, 200.0],
            vec![vec![1.0, 2.0]],
            vec!["v".into()],
        );
        let view = |a: f64, b: f64| {
            let mut g = GraphState::default();
            g.set_view(a, b);
            g.drop_view_outside(&d);
            (g.view_min, g.view_max)
        };
        // 一部でも重なれば残す
        assert_eq!(view(150.0, 300.0), (150.0, 300.0));
        assert_eq!(view(50.0, 100.0), (50.0, 100.0));
        // 全く重ならなければ全体表示
        assert_eq!(view(300.0, 400.0), (0.0, 0.0));
        assert_eq!(view(10.0, 90.0), (0.0, 0.0));
    }

    fn graphs(n: usize) -> Vec<GraphState> {
        (0..n)
            .map(|color| GraphState {
                color,
                ..GraphState::default()
            })
            .collect()
    }

    fn colors(g: &[GraphState]) -> Vec<usize> {
        g.iter().map(|g| g.color).collect()
    }

    #[test]
    fn reorder_moves_settings_with_the_graph() {
        let mut g = graphs(3);
        g[2].height_ratio = 2.0;
        // 末尾を先頭へ
        assert_eq!(reorder_graphs(&mut g, 2, 0), Some(vec![1, 2, 0]));
        assert_eq!(colors(&g), vec![2, 0, 1]);
        assert_eq!(g[0].height_ratio, 2.0);
        // 先頭を末尾へ
        reorder_graphs(&mut g, 0, 3);
        assert_eq!(colors(&g), vec![0, 1, 2]);
        // 自分の前後へ落としても変わらない
        assert_eq!(reorder_graphs(&mut g, 1, 1), None);
        assert_eq!(reorder_graphs(&mut g, 1, 2), None);
    }

    #[test]
    fn reorder_makes_overlay_target_follow() {
        let mut g = graphs(3);
        g[2].overlay = true;
        g[2].overlay_to = 1;
        // 重ね先（1 番）を先頭へ動かすと、重ね先の番号は 0 になる
        reorder_graphs(&mut g, 1, 0);
        assert_eq!(colors(&g), vec![1, 0, 2]);
        assert_eq!(g[2].overlay_to, 0);
    }

    #[test]
    fn place_changes_column_even_when_order_is_same() {
        let mut g = graphs(3);
        // 末尾のグラフを、並びを変えずに右の列へ
        assert!(place_graph(&mut g, 2, 3, 1).is_some());
        assert_eq!(g[2].column, 1);
        assert_eq!(colors(&g), vec![0, 1, 2]);
        // すでに右の列で並びも同じなら何もしない
        assert_eq!(place_graph(&mut g, 2, 3, 1), None);
        // 先頭の番号は常に左の列
        place_graph(&mut g, 2, 0, 1);
        assert_eq!(g[0].column, 0);
    }

    #[test]
    fn top_graph_can_move_to_the_right_column() {
        let mut g = graphs(3);
        assert!(place_graph(&mut g, 0, 3, 1).is_some());
        // 次のグラフが先頭に繰り上がり、動かしたグラフは右の列
        assert_eq!(colors(&g), vec![1, 2, 0]);
        assert_eq!((g[0].column, g[2].column), (0, 1));
    }

    #[test]
    fn lone_top_graph_swaps_columns() {
        let mut g = graphs(2);
        g[1].column = 1;
        assert!(place_graph(&mut g, 0, 2, 2).is_some());
        assert_eq!(colors(&g), vec![1, 0]);
        assert_eq!((g[0].column, g[1].column), (0, 1));
    }

    #[test]
    fn columns_are_added_and_packed() {
        let mut g = graphs(4);
        place_graph(&mut g, 2, 4, 1);
        place_graph(&mut g, 2, 4, 2);
        assert_eq!(used_columns(&g), vec![0, 1, 2]);
        // 中の列を空にすると、右の列が左へ詰まる
        place_graph(&mut g, 2, 1, 0);
        compact_columns(&mut g);
        assert_eq!(used_columns(&g), vec![0, 1]);
    }

    #[test]
    fn new_column_goes_between_columns() {
        let mut g = graphs(4);
        place_graph(&mut g, 2, 4, 1); // 列 0: 0,1,3 ／ 列 1: 2
        assert_eq!(colors(&g), vec![0, 1, 3, 2]);
        // 左の列の 1 番を、2 つの列の間へ
        assert!(place_in_new_column(&mut g, 1, 1).is_some());
        compact_columns(&mut g);
        assert_eq!(used_columns(&g), vec![0, 1, 2]);
        // 色 1 のグラフが中の列、色 2 は右の列のまま。番号は右の列より前
        let at = |g: &[GraphState], color| g.iter().find(|x| x.color == color).unwrap().column;
        assert_eq!((at(&g, 1), at(&g, 2)), (1, 2));
        assert_eq!(colors(&g), vec![0, 3, 1, 2]);
        // 列に 1 つだけのグラフは、自分のすぐ左右へ落としても変わらない
        assert_eq!(place_in_new_column(&mut g, 2, 1), None);
        assert_eq!(place_in_new_column(&mut g, 2, 2), None);
        // 右端の列のグラフを中の列の左へ
        assert!(place_in_new_column(&mut g, 3, 1).is_some());
        compact_columns(&mut g);
        assert_eq!((at(&g, 2), at(&g, 1)), (1, 2));
    }

    #[test]
    fn waiting_line_binds_only_to_the_same_file_and_column() {
        let data = |path: &str| {
            let names = vec!["time2".to_string(), "pressure".to_string()];
            LogData::new(path.into(), vec![0.0], vec![vec![1.0], vec![2.0]], names)
        };
        let w = WaitingLine {
            index: 0,
            file: "A.csv".into(),
            column: "pressure".into(),
            x_column: Some("time2".into()),
        };
        // ファイル名は大小を区別しない。横軸の列も名前で探す
        assert_eq!(w.find_in(&data("dir/a.CSV")), Some((1, Some(0))));
        // 別のファイルや、列のないファイルには結び付けない
        assert_eq!(w.find_in(&data("dir/b.csv")), None);
        let other = WaitingLine {
            column: "flow".into(),
            ..w.clone()
        };
        assert_eq!(other.find_in(&data("dir/a.csv")), None);
    }

    #[test]
    fn new_column_at_the_left_end_takes_the_first_slot() {
        // 1 列に 0,1,2。2 番を左端の新しい列へ出すと、左の列になり先頭の番号になる
        let mut g = graphs(3);
        let moved = place_in_new_column(&mut g, 2, 0).unwrap();
        compact_columns(&mut g);
        assert_eq!(moved[2], 0);
        assert_eq!(colors(&g), vec![2, 0, 1]);
        assert_eq!((g[0].column, g[1].column, g[2].column), (0, 1, 1));
        // 列に 1 つだけのグラフは、自分のすぐ左へ出しても変わらない
        assert_eq!(place_in_new_column(&mut g, 0, 0), None);
    }

    #[test]
    fn other_column_never_takes_the_first_slot() {
        let mut g = graphs(4);
        g[1].column = 1;
        // 左の列の先頭を左の列の末尾へ動かす。先頭の番号には左の列の次のグラフが来る
        reorder_graphs(&mut g, 0, 4);
        assert_eq!(colors(&g), vec![2, 1, 3, 0]);
        assert_eq!(g[1].column, 1);
    }

    #[test]
    fn merge_hides_the_graph_and_overlays_it() {
        let mut g = graphs(4);
        g[3].overlay = true;
        g[3].overlay_to = 2;
        assert!(merge_graph(&mut g, 2, 1));
        assert!(g[2].overlay && g[2].overlay_to == 1);
        // 2 番へ重ねていた 3 番は 1 番へ付け替わる
        assert_eq!(g[3].overlay_to, 1);
        // 先頭・自分自身・隠れたグラフは合体できない
        assert!(!merge_graph(&mut g, 0, 1));
        assert!(!merge_graph(&mut g, 1, 1));
        assert!(!merge_graph(&mut g, 1, 2));
    }

    #[test]
    fn split_brings_a_merged_graph_back_at_the_chosen_place() {
        let merged = || {
            let mut g = graphs(3);
            assert!(merge_graph(&mut g, 1, 0));
            g
        };
        // 末尾（表示中の 0・2 番の後ろ）へ
        let mut g = merged();
        assert_eq!(split_graph(&mut g, 1, 2, 0), Some(vec![0, 2, 1]));
        assert_eq!(colors(&g), vec![0, 2, 1]);
        assert!(g.iter().all(|g| !g.overlay));
        // 元の番号の位置へ
        let mut g = merged();
        assert_eq!(split_graph(&mut g, 1, 1, 0), None);
        assert_eq!(colors(&g), vec![0, 1, 2]);
        assert!(!g[1].overlay);
    }

    /// 線を置いたグラフ n 本（列 = 番号）と空き。ソース 0 の列 i、色 i
    fn lines(n: usize) -> (Vec<GraphState>, usize) {
        let mut g = graphs(MAX_GRAPHS);
        let mut count = 0;
        for i in 0..n {
            assert_eq!(append_graph(&mut g, &mut count, 0, i), Some(i));
        }
        (g, count)
    }

    fn cols(g: &[GraphState], count: usize) -> Vec<Option<usize>> {
        g[..count].iter().map(|g| g.col).collect()
    }

    #[test]
    fn graph_count_follows_the_lines() {
        let (mut g, mut count) = lines(3);
        assert_eq!(count, 3);
        assert_eq!(cols(&g, count), vec![Some(0), Some(1), Some(2)]);
        // 新しいグラフは既定の設定で、空きの色を使う
        assert_eq!(g[2].color, 2);
        assert_eq!(
            (g[2].grid_x, g[2].overlay_mode),
            (GRID_AUTO, OverlayMode::Absolute)
        );
        // 真ん中を外すと詰まり、色は空きへ回る
        g[1].grid_y = 4;
        assert_eq!(
            remove_graph(&mut g, &mut count, 1),
            Some(vec![Some(0), None, Some(1)])
        );
        assert_eq!(count, 2);
        assert_eq!(cols(&g, count), vec![Some(0), Some(2)]);
        assert_eq!(g[2].color, 1);
        assert_eq!(g[2].col, None);
        // 次に置く線は空いた色を使う
        assert_eq!(append_graph(&mut g, &mut count, 0, 5), Some(2));
        assert_eq!((g[2].color, g[2].grid_y), (1, GRID_AUTO));
        // 全部外すと 0 本
        for _ in 0..3 {
            remove_graph(&mut g, &mut count, 0);
        }
        assert_eq!(count, 0);
        assert_eq!(remove_graph(&mut g, &mut count, 0), None);
        // 上限まで置くと、それ以上は置けない
        let (mut g, mut count) = lines(MAX_GRAPHS);
        assert_eq!(append_graph(&mut g, &mut count, 0, 0), None);
        // 空きが足りなければ足して置く
        let mut g = graphs(1);
        let mut count = 1;
        assert_eq!(append_graph(&mut g, &mut count, 0, 3), Some(1));
        assert_eq!((g.len(), g[1].color), (2, 1));
    }

    #[test]
    fn overlays_are_numbered_right_after_their_frame() {
        // 0 ／ 1 ← 3 が重なる ／ 2。重ねた線は枠のすぐ後ろへ
        let (mut g, count) = lines(4);
        assert!(merge_graph(&mut g[..count], 3, 1));
        let moved = group_overlays(&mut g[..count]).unwrap();
        assert_eq!(moved, vec![0, 1, 3, 2]);
        assert_eq!(cols(&g, count), vec![Some(0), Some(1), Some(3), Some(2)]);
        assert!(g[2].overlay && g[2].overlay_to == 1);
        // もう並んでいれば何もしない
        assert_eq!(group_overlays(&mut g[..count]), None);
        // 先頭へ差し込んで、重ねた線が枠より前の番号になった形（G4 の枠に G3 が重なる）
        let (mut g, count) = lines(4);
        g[2].overlay = true;
        g[2].overlay_to = 3;
        assert_eq!(group_overlays(&mut g[..count]), Some(vec![0, 1, 3, 2]));
        assert!(!g[2].overlay && g[3].overlay && g[3].overlay_to == 2);
    }

    #[test]
    fn limits_count_frames_and_lines() {
        let (mut g, count) = lines(4);
        assert!(merge_graph(&mut g[..count], 2, 1));
        assert!(merge_graph(&mut g[..count], 3, 1));
        assert_eq!(frame_count(&g[..count]), 2);
        assert_eq!(lines_in_frame(&g[..count], 1), 3);
        assert_eq!(lines_in_frame(&g[..count], 0), 1);
    }

    #[test]
    fn thinning_keeps_every_nth_row_and_the_last() {
        let d = LogData::new(
            "a.csv".into(),
            (0..7).map(f64::from).collect(),
            vec![(0..7).map(|v| f64::from(v) * 10.0).collect(), vec![1.0; 7]],
            vec!["x".into(), "y".into()],
        );
        let t = thinned(&d, &[0], 3);
        assert_eq!(t.ts, vec![0.0, 3.0, 6.0]);
        assert_eq!(t.cols[0], vec![0.0, 30.0, 60.0]);
        assert!(t.cols[1].is_empty());
        assert_eq!(t.names, d.names);
        // 端数が出るときは最後の行を足す
        assert_eq!(thinned(&d, &[0], 4).ts, vec![0.0, 4.0, 6.0]);
        let mut g = GraphState {
            thin_text: "3".into(),
            ..GraphState::default()
        };
        assert_eq!(g.thin_step(), None);
        g.thin = true;
        assert_eq!(g.thin_step(), Some(3));
        g.thin_text = "1".into();
        assert_eq!(g.thin_step(), None);
    }

    #[test]
    fn removing_a_frame_hands_it_to_the_first_overlay() {
        // 0 ／ 1 ← 2, 3 が重なる ／ 4（右の列）
        let (mut g, mut count) = lines(5);
        g[1].column = 0;
        g[4].column = 1;
        g[1].height_ratio = 2.0;
        g[1].grid_x = 3;
        g[1].overlay_mode = OverlayMode::Normalize;
        assert!(merge_graph(&mut g[..count], 2, 1));
        assert!(merge_graph(&mut g[..count], 3, 1));
        let map = remove_graph(&mut g, &mut count, 1).unwrap();
        assert_eq!(map, vec![Some(0), None, Some(1), Some(2), Some(3)]);
        // 列 2 の線が 1 番の枠を引き継ぎ、列 3 の線はそこへ重なったまま
        assert_eq!(cols(&g, count), vec![Some(0), Some(2), Some(3), Some(4)]);
        assert!(!g[1].overlay);
        assert_eq!((g[1].height_ratio, g[1].grid_x), (2.0, 3));
        assert_eq!(g[1].overlay_mode, OverlayMode::Normalize);
        assert!(g[2].overlay && g[2].overlay_to == 1);
        assert_eq!(g[3].column, 1);
    }

    #[test]
    fn first_graph_always_has_its_own_frame() {
        // 0 ／ 2 ← 1 が重なる。0 を外すと、重ねた線ではなく枠の 2 が先頭へ
        let (mut g, mut count) = lines(3);
        assert!(merge_graph(&mut g[..count], 1, 2));
        let map = remove_graph(&mut g, &mut count, 0).unwrap();
        assert_eq!(map, vec![None, Some(1), Some(0)]);
        assert_eq!(cols(&g, count), vec![Some(2), Some(1)]);
        assert!(!g[0].overlay);
        assert!(g[1].overlay && g[1].overlay_to == 0);
        // 先頭が重ね先なら、重ねた線が先頭の枠を引き継ぐ
        let (mut g, mut count) = lines(3);
        assert!(merge_graph(&mut g[..count], 2, 0));
        assert_eq!(
            remove_graph(&mut g, &mut count, 0),
            Some(vec![None, Some(1), Some(0)])
        );
        assert_eq!(cols(&g, count), vec![Some(2), Some(1)]);
        assert!(!g[0].overlay && !g[1].overlay);
    }

    #[test]
    fn reorder_keeps_hidden_graphs_in_place() {
        let mut g = graphs(4);
        g[1].overlay = true;
        assert_eq!(reorder_graphs(&mut g, 0, 3), Some(vec![3, 1, 0, 2]));
        assert_eq!(colors(&g), vec![2, 1, 3, 0]);
        assert!(g[1].overlay);
        assert_eq!(reorder_graphs(&mut g, 1, 0), None);
    }
}
