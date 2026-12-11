//! 取り込み（パース）ジョブの管理
//!
//! 大きなファイルはメモリを多く使うため、1 件ずつ順に処理する。
//! ZIP の解凍は別スレッドで並行して行い、終わったら通常の取り込みの流れへ合流させる。

use hayanami::core::data::LogData;
use hayanami::core::parser::{is_loadable, parse_files};
use hayanami::core::scan::extract_zip;
use hayanami::core::text::base_name;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// 取り込みジョブ 1 件（1 シリーズ分のファイル群）
struct ParseJob {
    id: u64,
    files: Vec<String>,
}

/// スレッドから画面へ届く知らせ
pub enum ImportEvent {
    /// パース完了（id, 結果, 所要秒）。Err は中止した理由の文章
    Parsed(u64, Result<Option<LogData>, String>, f64),
    /// ZIP の解凍完了（中のデータファイル）
    ZipExpanded(Vec<String>),
}

pub struct ImportManager {
    queue: VecDeque<ParseJob>,
    running: Option<(u64, Instant)>,
    tx: Sender<ImportEvent>,
    pub rx: Receiver<ImportEvent>,
    zip_active: Arc<Mutex<(usize, Option<Instant>)>>,
    temp_dirs: Arc<Mutex<Vec<PathBuf>>>,
    pub cancel: Arc<AtomicBool>,
    ctx: egui::Context,
}

impl ImportManager {
    pub fn new(ctx: egui::Context) -> Self {
        let (tx, rx) = channel();
        Self {
            queue: VecDeque::new(),
            running: None,
            tx,
            rx,
            zip_active: Arc::new(Mutex::new((0, None))),
            temp_dirs: Arc::new(Mutex::new(Vec::new())),
            cancel: Arc::new(AtomicBool::new(false)),
            ctx,
        }
    }

    /// 読み込み中のジョブがあるか（待機中を含む）
    pub fn is_busy(&self) -> bool {
        self.running.is_some() || !self.queue.is_empty()
    }

    /// 読み込み中の件数（実行中＋待機中）と、最も古い開始時刻
    pub fn active_info(&self) -> Option<(usize, Instant)> {
        self.running.map(|(_, t)| (1 + self.queue.len(), t))
    }

    /// ZIP 展開中の件数と開始時刻
    pub fn zip_info(&self) -> Option<(usize, Instant)> {
        let g = self.zip_active.lock().ok()?;
        match *g {
            (n, Some(t)) if n > 0 => Some((n, t)),
            _ => None,
        }
    }

    /// 待機中＋実行中の件数（完了表示の「残り N 件」用）
    pub fn remaining(&self) -> usize {
        self.queue.len() + usize::from(self.running.is_some())
    }

    /// ジョブを積む（何も実行していなければすぐ始める）
    pub fn enqueue(&mut self, id: u64, files: Vec<String>) {
        self.queue.push_back(ParseJob { id, files });
        if self.running.is_none() {
            self.start_next();
        }
    }

    fn start_next(&mut self) {
        let Some(job) = self.queue.pop_front() else {
            return;
        };
        let start = Instant::now();
        self.running = Some((job.id, start));
        let tx = self.tx.clone();
        let cancel = self.cancel.clone();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let data = if job.files.is_empty() {
                Ok(None)
            } else {
                parse_files(&job.files, &cancel)
                    .map_err(|e| format!("{}\n{e}", base_name(&job.files[0])))
            };
            let _ = tx.send(ImportEvent::Parsed(
                job.id,
                data,
                start.elapsed().as_secs_f64(),
            ));
            ctx.request_repaint();
        });
    }

    /// パース完了を受け取ったら呼ぶ（次のジョブを始める）
    pub fn job_finished(&mut self, id: u64) {
        if self.running.is_some_and(|(r, _)| r == id) {
            self.running = None;
        }
        if !is_cancelled(&self.cancel) {
            self.start_next();
        }
    }

    /// 待機中のジョブを取り消す（削除されたソースの分）
    pub fn forget(&mut self, ids: &[u64]) {
        self.queue.retain(|j| !ids.contains(&j.id));
    }

    /// ZIP を別スレッドで解凍する
    pub fn start_zip(&self, zip: PathBuf) {
        if let Ok(mut g) = self.zip_active.lock() {
            if g.0 == 0 {
                g.1 = Some(Instant::now());
            }
            g.0 += 1;
        }
        let tx = self.tx.clone();
        let active = self.zip_active.clone();
        let temps = self.temp_dirs.clone();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let mut files = Vec::new();
            if let Some((temp, list)) = extract_zip(&zip) {
                if let Ok(mut t) = temps.lock() {
                    t.push(temp);
                }
                files = list.into_iter().filter(|f| is_loadable(f)).collect();
            }
            if let Ok(mut g) = active.lock() {
                g.0 = g.0.saturating_sub(1);
                if g.0 == 0 {
                    g.1 = None;
                }
            }
            let _ = tx.send(ImportEvent::ZipExpanded(files));
            ctx.request_repaint();
        });
    }

    /// 終了時：処理中のパースに中止を伝え、ZIP の一時フォルダを消す
    pub fn shutdown(&self) {
        self.cancel
            .store(true, std::sync::atomic::Ordering::Relaxed);
        if let Ok(t) = self.temp_dirs.lock() {
            for d in t.iter() {
                let _ = std::fs::remove_dir_all(d);
            }
        }
    }
}

fn is_cancelled(c: &AtomicBool) -> bool {
    c.load(std::sync::atomic::Ordering::Relaxed)
}
