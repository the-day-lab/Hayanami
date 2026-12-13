//! 表示言語（日本語／英語）
//!
//! 文言は使う場所に `tr!("日本語", "English")` の形で 2 言語を並べて書く。
//! 今の言語は 1 か所（原子的な真偽値）に持つ。指定がなければ日本語。

use std::sync::atomic::{AtomicBool, Ordering};

static ENGLISH: AtomicBool = AtomicBool::new(false);

pub fn set_english(english: bool) {
    ENGLISH.store(english, Ordering::Relaxed);
}

pub fn is_english() -> bool {
    ENGLISH.load(Ordering::Relaxed)
}

/// 今の言語の方の式だけを評価する（`format!` もそのまま書ける）
#[macro_export]
macro_rules! tr {
    ($ja:expr, $en:expr $(,)?) => {
        if $crate::core::lang::is_english() {
            $en
        } else {
            $ja
        }
    };
}
