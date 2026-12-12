//! クレートに無い Win32 API だけの包み（操作できないときの警告音・別窓の持ち主と無効化・別窓の画像）。
//! メッセージ・ファイル選択・クリップボード等は platform.rs（クレート）で行う

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows_sys::Win32::Foundation::{HWND, LPARAM, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleBitmap, CreateCompatibleDC,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, GetMonitorInfoW,
    MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow, ReleaseDC, SelectObject,
};
use windows_sys::Win32::Storage::Xps::{PW_CLIENTONLY, PrintWindow};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, IsWindowEnabled};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumThreadWindows, FindWindowExW, GW_OWNER, GWLP_HWNDPARENT, GetClassNameW, GetClientRect,
    GetWindow, GetWindowRect, GetWindowTextW, GetWindowThreadProcessId, SWP_NOACTIVATE,
    SWP_NOZORDER, SetWindowLongPtrW, SetWindowPos,
};

/// 操作できないときの警告音
pub fn beep() {
    // SAFETY: 引数は音の種類だけ
    unsafe {
        windows_sys::Win32::System::Diagnostics::Debug::MessageBeep(0xFFFF_FFFF);
    }
}

/// メイン画面の HWND
pub fn main_hwnd(frame: &eframe::Frame) -> Option<HWND> {
    match frame.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(h) => Some(h.hwnd.get() as HWND),
        _ => None,
    }
}

/// 窓を、今ある画面の作業領域（タスクバーを除いた範囲）の中央へ置く。収まらなければ縮める
pub fn center_in_work_area(h: HWND) {
    // SAFETY: 生きている窓。構造体は 0 で初期化でき、大きさを設定して渡している
    unsafe {
        let mut info: MONITORINFO = std::mem::zeroed();
        info.cbSize = size_of::<MONITORINFO>() as u32;
        let mut win: RECT = std::mem::zeroed();
        let monitor = MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST);
        if GetMonitorInfoW(monitor, &mut info) == 0 || GetWindowRect(h, &mut win) == 0 {
            return;
        }
        let work = info.rcWork;
        let (ww, wh) = (work.right - work.left, work.bottom - work.top);
        let (w, height) = (
            (win.right - win.left).min(ww),
            (win.bottom - win.top).min(wh),
        );
        SetWindowPos(
            h,
            std::ptr::null_mut(),
            work.left + (ww - w) / 2,
            work.top + (wh - height) / 2,
            w,
            height,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

/// このアプリの、題名が title の窓の中身（枠を除く）を画像にする。
/// eframe は別窓の画面の取り込み依頼に返事をしないので、Windows の機能で取り込む
pub fn capture_window(title: &str) -> Option<egui::ColorImage> {
    let h = find_own_window(title)?;
    /// DirectX で描いた中身も写す指定（windows-sys に定義がない）
    const PW_RENDERFULLCONTENT: u32 = 2;
    // SAFETY: h は自分の窓。作った GDI の物は同じ所で解放し、pixels は w×h×4 バイトある
    unsafe {
        let mut rect: RECT = std::mem::zeroed();
        if GetClientRect(h, &mut rect) == 0 {
            return None;
        }
        let (w, height) = (rect.right, rect.bottom);
        if w <= 0 || height <= 0 {
            return None;
        }
        let screen = GetDC(h);
        let memory = CreateCompatibleDC(screen);
        let bitmap = CreateCompatibleBitmap(screen, w, height);
        let old = SelectObject(memory, bitmap);
        let printed = PrintWindow(h, memory, PW_CLIENTONLY | PW_RENDERFULLCONTENT) != 0;
        SelectObject(memory, old);

        let mut info: BITMAPINFO = std::mem::zeroed();
        info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        info.bmiHeader.biWidth = w;
        // 負の高さは、上の行から順に並べる指定
        info.bmiHeader.biHeight = -height;
        info.bmiHeader.biPlanes = 1;
        info.bmiHeader.biBitCount = 32;
        info.bmiHeader.biCompression = BI_RGB;
        let mut pixels = vec![0u8; w as usize * height as usize * 4];
        let rows = GetDIBits(
            memory,
            bitmap,
            0,
            height as u32,
            pixels.as_mut_ptr().cast(),
            &mut info,
            DIB_RGB_COLORS,
        );
        DeleteObject(bitmap);
        DeleteDC(memory);
        ReleaseDC(h, screen);
        if !printed || rows != height {
            return None;
        }
        // 並びは BGRA
        for p in pixels.as_chunks_mut::<4>().0 {
            p.swap(0, 2);
            p[3] = 255;
        }
        Some(egui::ColorImage::from_rgba_unmultiplied(
            [w as usize, height as usize],
            &pixels,
        ))
    }
}

/// 同じ題名の窓のうち、このアプリのもの（別に起動した Hayanami の窓は除く）
fn find_own_window(title: &str) -> Option<HWND> {
    let title: Vec<u16> = title.encode_utf16().chain([0]).collect();
    let mut h: HWND = std::ptr::null_mut();
    loop {
        // SAFETY: title は 0 で終わる。親と種類は指定しない
        h = unsafe { FindWindowExW(std::ptr::null_mut(), h, std::ptr::null(), title.as_ptr()) };
        if h.is_null() {
            return None;
        }
        let mut process = 0;
        // SAFETY: process は書き込める
        unsafe { GetWindowThreadProcessId(h, &mut process) };
        if process == std::process::id() {
            return Some(h);
        }
    }
}

/// 別窓の持ち主と、操作できる・できないを Win32 の持ち主付きの窓と同じにする（毎フレーム最後に呼ぶ）。
///
/// - 別窓（ダイアログ・散布図などのサブ窓・ヘルプ・メッセージ）はすべてメイン画面を持ち主にする。
///   持ち主付きの窓は持ち主より後ろに回らないので、メイン画面を押しても裏に隠れない。
/// - `chain` は手前に重なっているモーダルの題名（下から順。例：データ整理 → 結合順の確認 → メッセージ）。
///   2 つ目からは 1 つ前の窓を持ち主にし、いちばん上以外（メイン画面を含む）を無効にする。
///   無効な持ち主を押すと、Windows が上の窓を点滅させて警告音を鳴らす。
///
/// モーダルを閉じたフレームのうちにメイン画面を有効へ戻す（窓が消える前に戻さないと、
/// Windows が別のアプリを前面に出してしまうため）。egui は閉じた窓を次のフレームで消すので間に合う。
pub fn sync_owned_windows(main: HWND, chain: &[&str]) {
    let main_class = class_name(main);
    let mut wins: Vec<(HWND, String)> = Vec::new();
    // SAFETY: 第 2 引数は null（スレッド番号だけ欲しい）
    let tid = unsafe { GetWindowThreadProcessId(main, std::ptr::null_mut()) };
    // SAFETY: lparam は wins を指し、列挙が終わるまで生きている
    unsafe {
        EnumThreadWindows(tid, Some(collect), &mut wins as *mut _ as LPARAM);
    }
    // 同じスレッドには IME の窓などもあるので、メイン画面と同じ種類（winit の窓）だけを扱う
    wins.retain(|(h, _)| *h != main && class_name(*h) == main_class);

    let find = |title: &str| wins.iter().find(|(_, t)| t == title).map(|(h, _)| *h);
    let chain_hwnds: Vec<HWND> = chain.iter().filter_map(|t| find(t)).collect();

    for (h, _) in &wins {
        let owner = match chain_hwnds.iter().position(|c| c == h) {
            Some(i) if i > 0 => chain_hwnds[i - 1],
            _ => main,
        };
        set_owner(*h, owner);
        let top = chain_hwnds.last() == Some(h);
        set_enabled(*h, !chain_hwnds.contains(h) || top);
    }
    set_enabled(main, chain_hwnds.is_empty());
}

unsafe extern "system" fn collect(h: HWND, lparam: LPARAM) -> i32 {
    // SAFETY: lparam は sync_owned_windows の wins
    let wins = unsafe { &mut *(lparam as *mut Vec<(HWND, String)>) };
    let mut buf = [0u16; 256];
    // SAFETY: buf の長さを渡している
    let n = unsafe { GetWindowTextW(h, buf.as_mut_ptr(), buf.len() as i32) };
    wins.push((h, String::from_utf16_lossy(&buf[..n.max(0) as usize])));
    1
}

fn class_name(h: HWND) -> String {
    let mut buf = [0u16; 256];
    // SAFETY: buf の長さを渡している
    let n = unsafe { GetClassNameW(h, buf.as_mut_ptr(), buf.len() as i32) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

fn set_owner(h: HWND, owner: HWND) {
    // SAFETY: どちらも同じスレッドの生きている窓
    unsafe {
        if GetWindow(h, GW_OWNER) != owner {
            SetWindowLongPtrW(h, GWLP_HWNDPARENT, owner as isize);
        }
    }
}

fn set_enabled(h: HWND, enabled: bool) {
    // SAFETY: 生きている窓。変わるときだけ送る（毎フレーム送ると WM_ENABLE が無駄に飛ぶ）
    unsafe {
        if (IsWindowEnabled(h) != 0) != enabled {
            EnableWindow(h, enabled as i32);
        }
    }
}
