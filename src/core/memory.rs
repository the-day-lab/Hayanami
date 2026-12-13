//! 読み込み前の空きメモリの確認

use crate::tr;
use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

/// 画面の描画などに残しておく分
const RESERVE: u64 = 512 << 20;

/// この大きさまでの確保は確認しない（小さいファイルは空きが少なくても開けるようにする）
const SMALL: u64 = 64 << 20;

/// 読み込むにはメモリが足りない
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MemoryShortage {
    /// 必要な量（バイト。残しておく分を含む）
    pub need: u64,
    /// 空いている量（バイト）
    pub available: u64,
}

impl std::fmt::Display for MemoryShortage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let gb = |bytes: u64| bytes as f64 / (1u64 << 30) as f64;
        let (need, available) = (gb(self.need), gb(self.available));
        tr!(
            write!(
                f,
                "メモリが足りないため読み込みを中止しました。\n必要：約{need:.1}GB／空き：約{available:.1}GB"
            ),
            write!(
                f,
                "Loading was canceled because of insufficient memory.\nRequired: about {need:.1} GB / Free: about {available:.1} GB"
            ),
        )
    }
}

/// 今すぐ使える物理メモリ（バイト）。調べられないときは確認を通す
pub fn available() -> u64 {
    // SAFETY: 全項目が整数の構造体なので 0 で初期化でき、大きさを設定して渡している
    unsafe {
        let mut status: MEMORYSTATUSEX = std::mem::zeroed();
        status.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
        if GlobalMemoryStatusEx(&mut status) == 0 {
            return u64::MAX;
        }
        status.ullAvailPhys
    }
}

/// bytes を新しく確保してよいか
pub fn check(bytes: u64, available: u64) -> Result<(), MemoryShortage> {
    let need = bytes.saturating_add(RESERVE);
    if bytes > SMALL && need > available {
        return Err(MemoryShortage { need, available });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_loads_pass_and_large_loads_need_room() {
        assert!(check(SMALL, 0).is_ok());
        assert!(check(1 << 30, 2 << 30).is_ok());
        let e = check(8 << 30, 5 << 30).unwrap_err();
        assert_eq!((e.need, e.available), ((8 << 30) + RESERVE, 5 << 30));
        assert!(e.to_string().contains("必要：約8.5GB／空き：約5.0GB"));
        assert!(available() > 0);
    }
}
