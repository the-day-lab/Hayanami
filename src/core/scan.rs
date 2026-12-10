//! ドロップされたパスの展開（フォルダの再帰探索・ZIP の解凍）

use super::parser::{EXTENSIONS, is_loadable};
use std::path::{Path, PathBuf};

/// フォルダ/ZIP の探索深さ（直下＋2 階層下まで）
pub const FOLDER_RECURSE_DEPTH: usize = 2;

/// 拡張子が .zip か
pub fn is_zip(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("zip"))
}

/// フォルダ内のファイルを集める（名前が '.' で始まるものは飛ばす）。
/// 読み込めるファイルは logs へ、ZIP は zips へ入れる
pub fn collect_dir(dir: &Path, depth: usize, logs: &mut Vec<String>, zips: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = rd.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let name = e.file_name();
        if name.to_string_lossy().starts_with('.') {
            continue;
        }
        let path = e.path();
        let is_dir = e.file_type().map(|t| t.is_dir()).unwrap_or(false);
        if is_dir {
            if depth > 0 {
                collect_dir(&path, depth - 1, logs, zips);
            }
            continue;
        }
        if is_zip(&path) {
            zips.push(path);
            continue;
        }
        let s = path.to_string_lossy().into_owned();
        if is_loadable(&s) {
            logs.push(s);
        }
    }
}

/// ドロップ/選択されたパスを展開する。フォルダは中のファイルへ、ZIP は zips へ分け、
/// 通常のファイルはそのまま logs へ入れる
pub fn expand_paths(paths: &[PathBuf]) -> (Vec<String>, Vec<PathBuf>) {
    let mut logs = Vec::new();
    let mut zips = Vec::new();
    for p in paths {
        if p.is_dir() {
            collect_dir(p, FOLDER_RECURSE_DEPTH, &mut logs, &mut zips);
        } else if is_zip(p) {
            zips.push(p.clone());
        } else {
            logs.push(p.to_string_lossy().into_owned());
        }
    }
    (logs, zips)
}

/// ZIP を一時フォルダへ解凍し、中のデータファイル（csv/tsv/txt/log、2 階層下まで）を返す。
/// 戻り値は (一時フォルダ, ファイルのパス)。失敗時は None
pub fn extract_zip(zip_path: &Path) -> Option<(PathBuf, Vec<String>)> {
    let f = std::fs::File::open(zip_path).ok()?;
    let mut archive = zip::ZipArchive::new(f).ok()?;
    let temp = unique_temp_dir()?;
    for i in 0..archive.len() {
        let Ok(mut entry) = archive.by_index(i) else {
            continue;
        };
        // 一時フォルダの外へ書き出す名前（../ 等）は無視する
        let Some(rel) = entry.enclosed_name() else {
            continue;
        };
        let out = temp.join(&rel);
        if entry.is_dir() {
            let _ = std::fs::create_dir_all(&out);
            continue;
        }
        if let Some(parent) = out.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let Ok(mut w) = std::fs::File::create(&out) else {
            continue;
        };
        let _ = std::io::copy(&mut entry, &mut w);
    }
    let mut files = Vec::new();
    collect_zip_logs(&temp, FOLDER_RECURSE_DEPTH, &mut files);
    Some((temp, files))
}

/// 解凍先から 対象の拡張子のファイルを集める
fn collect_zip_logs(dir: &Path, depth: usize, out: &mut Vec<String>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = rd.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        if e.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        let path = e.path();
        if e.file_type().map(|t| t.is_dir()).unwrap_or(false) {
            if depth > 0 {
                collect_zip_logs(&path, depth - 1, out);
            }
            continue;
        }
        let ok = path
            .extension()
            .is_some_and(|x| EXTENSIONS.iter().any(|e| x.eq_ignore_ascii_case(e)));
        if ok {
            out.push(path.to_string_lossy().into_owned());
        }
    }
}

/// %TEMP%\Hayanami_XXXXXXXX の一時フォルダを作る
fn unique_temp_dir() -> Option<PathBuf> {
    let base = std::env::temp_dir();
    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    for i in 0..1000u64 {
        let name = format!("Hayanami_{:08X}", (seed.wrapping_add(i)) as u32);
        let p = base.join(name);
        if std::fs::create_dir(&p).is_ok() {
            return Some(p);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn zip_extract_and_depth() {
        let dir = std::env::temp_dir().join(format!("波形ビューア_zip_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let zp = dir.join("データ一式.zip");
        {
            let f = std::fs::File::create(&zp).unwrap();
            let mut z = zip::ZipWriter::new(f);
            let opt = zip::write::SimpleFileOptions::default();
            for name in [
                "a.tsv",
                "sub/b.csv",
                "sub/sub2/c.tsv",
                "sub/sub2/sub3/d.csv",
                "e.bin",
                "../evil.csv",
            ] {
                z.start_file(name, opt).unwrap();
                z.write_all(b"x").unwrap();
            }
            z.finish().unwrap();
        }
        let (temp, files) = extract_zip(&zp).unwrap();
        let names: Vec<String> = files
            .iter()
            .map(|f| f.replace(&*temp.to_string_lossy(), "").replace('\\', "/"))
            .collect();
        assert_eq!(names, vec!["/a.tsv", "/sub/b.csv", "/sub/sub2/c.tsv"]);
        let _ = std::fs::remove_dir_all(&temp);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
