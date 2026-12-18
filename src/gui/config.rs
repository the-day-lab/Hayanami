//! 設定ファイル（exe と同じフォルダの Hayanami.ini）。起動時に読み、終了時に書く。
//!
//! なくても壊れていても動く（読めない行は既定値）。書けない場所では保存しない。
//! 読み込んだデータごとに変わるもの（列の選択・しきい値・Y 範囲）は保存しない。

use super::platform;
use super::state::{
    ColorPreset, DisplaySettings, FRAMES_CAP, GRID_AUTO, GRID_LINES_MAX, LINES_CAP, PALETTE,
    WHEEL_ZOOM_STEP_MAX, WHEEL_ZOOM_STEP_MIN,
};
use super::theme::ThemeMode;
use super::win32::WindowPlace;
use std::ops::RangeInclusive;
use std::path::PathBuf;

const FILE_NAME: &str = "Hayanami.ini";

/// 「最近使ったファイル」に残す数
pub const RECENT_MAX: usize = 10;

/// 表示言語の選び方
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LanguageMode {
    /// Windows の表示言語に合わせる
    #[default]
    System,
    Japanese,
    English,
}

impl LanguageMode {
    /// 英語で表示するか
    pub fn is_english(self) -> bool {
        match self {
            LanguageMode::System => !platform::ui_language_is_japanese(),
            LanguageMode::Japanese => false,
            LanguageMode::English => true,
        }
    }
}

/// 次の起動に引き継ぐ内容
#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub settings: DisplaySettings,
    pub language: LanguageMode,
    pub panel_open: bool,
    pub list_open: bool,
    pub grid_x: usize,
    pub grid_y: usize,
    /// None は初回（画面の中央に出す）
    pub window: Option<WindowPlace>,
    /// 最近開いたファイル・フォルダ・レイアウト（新しい順）
    pub recent: Vec<PathBuf>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            settings: DisplaySettings::default(),
            language: LanguageMode::System,
            panel_open: true,
            list_open: true,
            grid_x: GRID_AUTO,
            grid_y: GRID_AUTO,
            window: None,
            recent: Vec::new(),
        }
    }
}

fn path() -> Option<PathBuf> {
    Some(std::env::current_exe().ok()?.parent()?.join(FILE_NAME))
}

pub fn load() -> Config {
    path()
        .and_then(|p| std::fs::read(p).ok())
        .map(|bytes| Config::parse(&String::from_utf8_lossy(&bytes)))
        .unwrap_or_default()
}

pub fn save(config: &Config) {
    // 書き込めない場所に置かれていても、終了の邪魔はしない
    if let Some(p) = path() {
        let _ = std::fs::write(p, config.to_text());
    }
}

/// 範囲内の整数だけを受け付ける
fn number<T: std::str::FromStr + PartialOrd>(s: &str, range: RangeInclusive<T>) -> Option<T> {
    s.parse().ok().filter(|v| range.contains(v))
}

fn flag(s: &str) -> Option<bool> {
    match s {
        "0" => Some(false),
        "1" => Some(true),
        _ => None,
    }
}

/// 「左,上,右,下」。小さすぎる窓は受け付けない
fn rect(s: &str) -> Option<[i32; 4]> {
    let v: Vec<i32> = s
        .split(',')
        .map(|n| n.trim().parse())
        .collect::<Result<_, _>>()
        .ok()?;
    let r: [i32; 4] = v.try_into().ok()?;
    let at_least = |a: i32, b: i32, min: i32| b.checked_sub(a).is_some_and(|d| d >= min);
    (at_least(r[0], r[2], 200) && at_least(r[1], r[3], 150)).then_some(r)
}

impl Config {
    fn parse(text: &str) -> Self {
        let mut c = Config::default();
        let mut window = None;
        let mut maximized = false;
        // メモ帳などで保存すると付くことがある BOM は読み飛ばす
        for line in text.trim_start_matches('\u{feff}').lines() {
            let Some((key, raw)) = line.split_once('=') else {
                continue;
            };
            let v = raw.trim();
            let s = &mut c.settings;
            match key.trim() {
                "theme" => match v {
                    "system" => s.theme = ThemeMode::System,
                    "light" => s.theme = ThemeMode::Light,
                    "dark" => s.theme = ThemeMode::Dark,
                    _ => {}
                },
                "language" => match v {
                    "system" => c.language = LanguageMode::System,
                    "ja" => c.language = LanguageMode::Japanese,
                    "en" => c.language = LanguageMode::English,
                    _ => {}
                },
                "graph_color" => match number(v, 1..=PALETTE.len()) {
                    Some(n) => s.color = ColorPreset::Single(n - 1),
                    None if v == "varied" => s.color = ColorPreset::Varied,
                    None => {}
                },
                // 書式は前後の空白にも意味があるので、そのまま使う
                "x_time_format" if !raw.is_empty() => s.xaxis_format = raw.to_string(),
                "wheel_normal" => {
                    s.wheel_normal = number(v, WHEEL_ZOOM_STEP_MIN..=WHEEL_ZOOM_STEP_MAX)
                        .unwrap_or(s.wheel_normal);
                }
                "wheel_fine" => {
                    s.wheel_fine = number(v, WHEEL_ZOOM_STEP_MIN..=WHEEL_ZOOM_STEP_MAX)
                        .unwrap_or(s.wheel_fine);
                }
                "break_gaps" => s.break_gaps = flag(v).unwrap_or(s.break_gaps),
                "max_frames" => s.max_frames = number(v, 1..=FRAMES_CAP).unwrap_or(s.max_frames),
                "max_lines" => s.max_lines = number(v, 1..=LINES_CAP).unwrap_or(s.max_lines),
                "day_first" => s.day_first = flag(v).unwrap_or(s.day_first),
                "panel_open" => c.panel_open = flag(v).unwrap_or(c.panel_open),
                "list_open" => c.list_open = flag(v).unwrap_or(c.list_open),
                "grid_x" => c.grid_x = number(v, GRID_AUTO..=GRID_LINES_MAX).unwrap_or(c.grid_x),
                "grid_y" => c.grid_y = number(v, GRID_AUTO..=GRID_LINES_MAX).unwrap_or(c.grid_y),
                "window" => window = rect(v),
                "maximized" => maximized = flag(v).unwrap_or(false),
                // 同じキーを何行でも書ける（上が新しい）
                "recent" if !v.is_empty() && c.recent.len() < RECENT_MAX => {
                    c.recent.push(PathBuf::from(v));
                }
                _ => {}
            }
        }
        c.window = window.map(|rect| WindowPlace { rect, maximized });
        c
    }

    fn to_text(&self) -> String {
        let s = &self.settings;
        let theme = match s.theme {
            ThemeMode::System => "system",
            ThemeMode::Light => "light",
            ThemeMode::Dark => "dark",
        };
        let language = match self.language {
            LanguageMode::System => "system",
            LanguageMode::Japanese => "ja",
            LanguageMode::English => "en",
        };
        let color = match s.color {
            ColorPreset::Varied => "varied".to_string(),
            ColorPreset::Single(i) => (i + 1).to_string(),
        };
        let mut lines = vec![
            "[Hayanami]".to_string(),
            format!("theme={theme}"),
            format!("language={language}"),
            format!("graph_color={color}"),
            format!("x_time_format={}", s.xaxis_format),
            format!("wheel_normal={}", s.wheel_normal),
            format!("wheel_fine={}", s.wheel_fine),
            format!("break_gaps={}", u8::from(s.break_gaps)),
            format!("max_frames={}", s.max_frames),
            format!("max_lines={}", s.max_lines),
            format!("day_first={}", u8::from(s.day_first)),
            format!("panel_open={}", u8::from(self.panel_open)),
            format!("list_open={}", u8::from(self.list_open)),
            format!("grid_x={}", self.grid_x),
            format!("grid_y={}", self.grid_y),
        ];
        if let Some(w) = self.window {
            let [l, t, r, b] = w.rect;
            lines.push(format!("window={l},{t},{r},{b}"));
            lines.push(format!("maximized={}", u8::from(w.maximized)));
        }
        for p in &self.recent {
            lines.push(format!("recent={}", p.display()));
        }
        lines.join("\r\n") + "\r\n"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_text_reads_back_the_same() {
        let c = Config {
            settings: DisplaySettings {
                theme: ThemeMode::Dark,
                color: ColorPreset::Single(9),
                xaxis_format: "%H時 ".into(),
                wheel_normal: 33,
                wheel_fine: 7,
                break_gaps: true,
                max_frames: 12,
                max_lines: 3,
                day_first: true,
            },
            language: LanguageMode::English,
            panel_open: false,
            list_open: false,
            grid_x: 3,
            grid_y: GRID_AUTO,
            window: Some(WindowPlace {
                rect: [-1920, 0, -720, 680],
                maximized: true,
            }),
            recent: vec![
                PathBuf::from(r"D:\データ\a b.csv"),
                PathBuf::from("layout.hylayout"),
            ],
        };
        assert_eq!(Config::parse(&c.to_text()), c);
        assert_eq!(
            Config::parse(&Config::default().to_text()),
            Config::default()
        );
    }

    #[test]
    fn broken_values_fall_back_to_defaults() {
        let text = "\u{feff}theme=pink\ngraph_count=99\ngrid_x=-1\ngraph_color=0\n\
                    wheel_normal=abc\nwindow=0,0,10,10\nx_time_format=\nnonsense\n";
        assert_eq!(Config::parse(text), Config::default());
        // 壊れた行があっても、ほかの行は読む
        // グラフ数（線の数で決まるようになった）の古い行は読み飛ばす
        let c = Config::parse("\u{feff}graph_count=4\n???\nwindow=1,2,3\npanel_open=0\n");
        assert_eq!((c.panel_open, c.window), (false, None));
    }
}
