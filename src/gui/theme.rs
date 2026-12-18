//! 画面の配色（ライト／ダーク）
//!
//! 描画のたびに今の明暗を参照するため、明暗は 1 か所（原子的な真偽値）に持つ。
//! 毎フレームの先頭で `set_dark` を呼び、egui 側の明暗と合わせる。

use egui::Color32;
use hayanami::tr;
use std::sync::atomic::{AtomicBool, Ordering};

static DARK: AtomicBool = AtomicBool::new(false);

/// 画面の明暗の選び方
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeMode {
    Light,
    Dark,
    /// Windows の設定に合わせる
    System,
}

impl ThemeMode {
    /// 選択肢（メニューと表示設定で同じ並び・名前）
    pub fn choices() -> [(ThemeMode, &'static str); 3] {
        [
            (
                ThemeMode::System,
                tr!("Windowsに合わせる", "Follow Windows"),
            ),
            (ThemeMode::Light, tr!("ライト", "Light")),
            (ThemeMode::Dark, tr!("ダーク", "Dark")),
        ]
    }
}

pub fn set_dark(dark: bool) {
    DARK.store(dark, Ordering::Relaxed);
}

pub fn is_dark() -> bool {
    DARK.load(Ordering::Relaxed)
}

fn pick(light: (u8, u8, u8), dark: (u8, u8, u8)) -> Color32 {
    let (r, g, b) = if is_dark() { dark } else { light };
    Color32::from_rgb(r, g, b)
}

/// 台紙（パネル・グラフの余白）
pub fn btnface() -> Color32 {
    btnface_of(is_dark())
}

/// 明暗を指定した台紙の色（起動時に両方の配色を作るときにも使う）
pub fn btnface_of(dark: bool) -> Color32 {
    if dark {
        Color32::from_rgb(36, 37, 40)
    } else {
        Color32::from_rgb(240, 240, 240)
    }
}

/// グラフ・別窓の描画面
pub fn plot_bg() -> Color32 {
    pick((255, 255, 255), (22, 23, 26))
}

/// 吹き出しの地
pub fn tip_bg() -> Color32 {
    pick((255, 255, 255), (48, 50, 56))
}

/// FFT の値の吹き出しの地と枠（ライトは薄い黄色に黒枠）
pub fn value_tip_bg() -> Color32 {
    pick((255, 255, 210), (48, 50, 56))
}

pub fn value_tip_border() -> Color32 {
    pick((0, 0, 0), (128, 130, 138))
}

/// 並べ替えのつまみの点
pub fn handle_dot() -> Color32 {
    pick((96, 96, 96), (186, 188, 194))
}

/// 文字（描画面の上）
pub fn text() -> Color32 {
    pick((0, 0, 0), (232, 232, 232))
}

pub fn grid() -> Color32 {
    pick((200, 200, 200), (68, 70, 76))
}

pub fn axis_label() -> Color32 {
    pick((80, 80, 80), (186, 188, 194))
}

pub fn graph_border() -> Color32 {
    pick((100, 100, 100), (128, 130, 138))
}

pub fn separator() -> Color32 {
    pick((180, 180, 180), (84, 86, 92))
}

pub fn label() -> Color32 {
    pick((60, 60, 60), (212, 214, 220))
}

/// 移動平均線
pub fn movavg() -> Color32 {
    pick((0, 0, 0), (240, 240, 240))
}

/// 散布図・ヒストグラム・FFT の線や点
pub fn data1() -> Color32 {
    pick((0, 100, 210), (92, 160, 255))
}

/// グラフの近似線と式
pub fn trend() -> Color32 {
    pick((0, 140, 120), (80, 220, 190))
}

pub fn cursor2() -> Color32 {
    pick((0, 90, 220), (110, 170, 255))
}

pub fn diff() -> Color32 {
    pick((160, 0, 190), (214, 128, 240))
}

pub fn threshold() -> Color32 {
    pick((220, 0, 0), (255, 96, 96))
}

/// 暗い背景で見やすいよう、線の色を白へ寄せる（ライトのときはそのまま）
pub fn line_color(c: Color32) -> Color32 {
    if !is_dark() {
        return c;
    }
    let mix = |v: u8| (f32::from(v) + (255.0 - f32::from(v)) * 0.42).round() as u8;
    Color32::from_rgb(mix(c.r()), mix(c.g()), mix(c.b()))
}
