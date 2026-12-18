//! メッセージ・確認・クリップボード・ファイル選択・デスクトップ・現地時刻
//! （以前は Win32 API の包み。いまはクレートで行う。警告音だけ win32.rs に残す）

use super::msgbox::{self, Answer, Buttons, Icon};
use hayanami::core::image::RgbImage;
use hayanami::core::parser::EXTENSIONS;
use hayanami::tr;
use std::path::PathBuf;

/// アプリの英語名（メッセージボックスの題名・出力ファイル名に使う）
pub const APP_NAME_EN: &str = "Hayanami";
/// アプリの日本語名
pub fn app_name() -> &'static str {
    tr!("波形ビューア", "Waveform Viewer")
}

/// はい・いいえの確認の名札（答えは `confirm_answer` で受け取る）
const CONFIRM_TAG: &str = "confirm";

/// 情報（i）のメッセージ
pub fn info(text: &str) {
    msgbox::push(APP_NAME_EN, text, Icon::Info);
}

/// 題名を指定した情報のメッセージ
pub fn info_titled(text: &str, title: &str) {
    msgbox::push(title, text, Icon::Info);
}

/// 警告（!）のメッセージ
/// メイン画面の題名
pub fn window_title() -> String {
    format!("{APP_NAME_EN} - {}", app_name())
}

/// Windows の表示言語が日本語かどうか
pub fn ui_language_is_japanese() -> bool {
    // 言語 ID の下位 10 ビットが言語の種類（0x11 が日本語）
    // SAFETY: 引数がなく、値を返すだけの関数
    let id = unsafe { windows_sys::Win32::Globalization::GetUserDefaultUILanguage() };
    id & 0x3ff == 0x11
}

pub fn warn(text: &str) {
    msgbox::push(APP_NAME_EN, text, Icon::Warn);
}

/// エラー（×）のメッセージ
pub fn error(text: &str) {
    msgbox::push(APP_NAME_EN, text, Icon::Error);
}

/// 題名を指定したエラーのメッセージ
pub fn error_titled(text: &str, title: &str) {
    msgbox::push(title, text, Icon::Error);
}

/// はい/いいえの確認を出す。答えは `confirm_answer` で受け取る
/// （MessageBox と違い呼んだ場所で止まらないので、続きは答えが出たフレームで行う）
pub fn confirm(text: &str) {
    msgbox::ask(
        CONFIRM_TAG,
        APP_NAME_EN,
        text,
        Icon::Question,
        Buttons::YesNo,
    );
}

/// 確認の答え（はいなら true。まだ答えていなければ None）
pub fn confirm_answer() -> Option<bool> {
    msgbox::take_answer(CONFIRM_TAG).map(|a| a == Answer::Yes)
}

/// デスクトップのフォルダ。テスト用に環境変数 WLA_DESKTOP_DIR で差し替えられる
pub fn desktop_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("WLA_DESKTOP_DIR") {
        return PathBuf::from(d);
    }
    dirs::desktop_dir()
        .or_else(|| std::env::var_os("USERPROFILE").map(|p| PathBuf::from(p).join("Desktop")))
        .unwrap_or_default()
}

/// 現地時刻（年, 月, 日, 時, 分, 秒）
pub fn local_time() -> (i64, i64, i64, i64, i64, i64) {
    use chrono::{Datelike, Timelike};
    let t = chrono::Local::now();
    (
        i64::from(t.year()),
        i64::from(t.month()),
        i64::from(t.day()),
        i64::from(t.hour()),
        i64::from(t.minute()),
        i64::from(t.second()),
    )
}

/// デスクトップの "{prefix}_YYYYMMDD_HHMMSS.{ext}"
pub fn timestamped_desktop_path(prefix: &str, ext: &str) -> PathBuf {
    let (y, mo, d, h, mi, s) = local_time();
    desktop_dir().join(format!(
        "{prefix}_{y:04}{mo:02}{d:02}_{h:02}{mi:02}{s:02}.{ext}"
    ))
}

/// 「以下の場所にファイルを保存しました。」のメッセージ
pub fn saved_message(path: &std::path::Path) -> String {
    tr!(
        format!("以下の場所にファイルを保存しました。\n\n{}", path.display()),
        format!("The file was saved to:\n\n{}", path.display())
    )
}

/// ファイルを開くダイアログ（Windows 標準の「開く」画面。複数選択可）。
/// parent はメイン画面で、閉じるまでメイン画面は操作できない。キャンセル時は空
pub fn open_file_dialog(parent: &eframe::Frame) -> Vec<PathBuf> {
    let tables: Vec<&str> = EXTENSIONS
        .iter()
        .copied()
        .chain(["zip", "gz", "xlsx", "xlsm"])
        .collect();
    rfd::FileDialog::new()
        .set_parent(parent)
        .add_filter(
            tr!("CSV/TSV/ZIP/GZ/Excelファイル", "CSV/TSV/ZIP/GZ/Excel files"),
            &tables,
        )
        .add_filter(tr!("すべてのファイル", "All files"), &["*"])
        .pick_files()
        .unwrap_or_default()
}

/// レイアウトの保存先を選ぶ。キャンセル時は None
pub fn save_layout_dialog(parent: &eframe::Frame) -> Option<PathBuf> {
    layout_dialog(parent)
        .set_file_name(format!("layout.{}", super::layout::EXTENSION))
        .save_file()
}

/// 読み込むレイアウトを選ぶ。キャンセル時は None
pub fn open_layout_dialog(parent: &eframe::Frame) -> Option<PathBuf> {
    layout_dialog(parent).pick_file()
}

fn layout_dialog(parent: &eframe::Frame) -> rfd::FileDialog {
    rfd::FileDialog::new().set_parent(parent).add_filter(
        tr!("Hayanami レイアウト", "Hayanami layout"),
        &[super::layout::EXTENSION],
    )
}

/// クリップボードの文字（文字がなければ None）
pub fn clipboard_get_text() -> Option<String> {
    arboard::Clipboard::new()
        .and_then(|mut c| c.get_text())
        .ok()
}

/// テキストをクリップボードへ
pub fn clipboard_set_text(text: &str) -> bool {
    arboard::Clipboard::new()
        .and_then(|mut c| c.set_text(text))
        .is_ok()
}

/// 画像をクリップボードへ（arboard が DIB と PNG の両方で置く）
pub fn clipboard_set_image(img: &RgbImage) -> bool {
    let rgba: Vec<u8> = img
        .rgb
        .as_chunks::<3>()
        .0
        .iter()
        .flat_map(|p| [p[0], p[1], p[2], 255])
        .collect();
    let data = arboard::ImageData {
        width: img.width,
        height: img.height,
        bytes: rgba.into(),
    };
    arboard::Clipboard::new()
        .and_then(|mut c| c.set_image(data))
        .is_ok()
}

/// 「クリップボードを開けませんでした」の文言
pub fn clipboard_failed() -> &'static str {
    tr!(
        "クリップボードを開けませんでした（他のアプリが使用中の可能性があります）。",
        "Could not open the clipboard (another application may be using it)."
    )
}
