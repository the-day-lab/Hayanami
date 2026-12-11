//! 画面を出さずに読み込み〜出力をする試験用の処理
//!
//! 画面の「ファイルを開く」→「CSV/TSV 形式で保存 → すべて保存」と同じ順序で処理する：
//! パスの展開（フォルダ・ZIP）→ シリーズごとのグループ化 → 1 件ずつパース → 全ソース・全列を時刻順にマージして出力。

use super::export::{ExportBlock, ExportProgress, write_blocks};
use super::grouping::group_files;
use super::parser::{is_loadable, parse_files};
use super::scan::{expand_paths, extract_zip};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

/// inputs を読み込み、out へ出力する（拡張子 .tsv なら TSV、それ以外は CSV）。
/// 所要時間を out と同じ場所の "<out>.time.txt" に書く
pub fn export_all(out: &str, inputs: &[String]) -> Result<(), String> {
    let start = Instant::now();
    let paths: Vec<PathBuf> = inputs.iter().map(PathBuf::from).collect();
    let (mut logs, zips) = expand_paths(&paths);
    let mut temps = Vec::new();
    let mut groups = group_files(std::mem::take(&mut logs));
    // ZIP は画面と同じく後から届く（直接のファイルの後ろに並ぶ）
    for z in zips {
        if let Some((temp, files)) = extract_zip(&z) {
            temps.push(temp);
            let files: Vec<String> = files.into_iter().filter(|f| is_loadable(f)).collect();
            groups.extend(group_files(files));
        }
    }
    let cancel = AtomicBool::new(false);
    let mut sources = Vec::new();
    let mut times = String::new();
    let mut shortage = None;
    for g in groups.iter().take(32) {
        let t = Instant::now();
        match parse_files(g, &cancel) {
            Ok(Some(d)) => {
                times += &format!(
                    "{}\t{:.3}\t{}\n",
                    d.display_name(),
                    t.elapsed().as_secs_f64(),
                    d.count()
                );
                sources.push(Arc::new(d));
            }
            Ok(None) => {}
            Err(e) => {
                shortage = Some(e.to_string());
                break;
            }
        }
    }
    let parse_secs = start.elapsed().as_secs_f64();
    let blocks: Vec<ExportBlock> = sources
        .iter()
        .filter(|d| d.count() > 0 && d.column_count() > 0)
        .map(|d| ExportBlock::new(d.clone(), (0..d.column_count()).collect(), None))
        .collect();
    let is_csv = !out.to_ascii_lowercase().ends_with(".tsv");
    let result = (|| {
        // 一部だけの出力にならないよう、足りないときは出力しない
        if let Some(e) = shortage {
            return Err(e);
        }
        if blocks.is_empty() {
            return Err("出力対象のデータがありません".to_string());
        }
        let f = std::fs::File::create(out).map_err(|e| e.to_string())?;
        let mut w = std::io::BufWriter::with_capacity(1 << 20, f);
        write_blocks(&mut w, &blocks, is_csv, &ExportProgress::default()).map_err(|e| e.to_string())
    })();
    times += &format!(
        "parse_total\t{parse_secs:.3}\nall_total\t{:.3}\n",
        start.elapsed().as_secs_f64()
    );
    let _ = std::fs::write(format!("{out}.time.txt"), times);
    for t in temps {
        let _ = std::fs::remove_dir_all(t);
    }
    result
}
