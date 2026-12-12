//! ドロップされたパスの展開（フォルダの再帰探索・ZIP の解凍）

use super::parser::{EXTENSIONS, is_loadable};
use super::text::decode;
use std::path::{Component, Path, PathBuf};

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
        // UTF-8 でない名前は CP932（Windows で作った ZIP の日本語名）
        let name = decode(entry.name_raw());
        let Some(rel) = inside_path(&name) else {
            continue;
        };
        let out = temp.join(rel);
        if name.ends_with(['/', '\\']) {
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

/// 解凍先の中に収まる名前だけをパスにする（../ や絶対パスは、一時フォルダの外へ書き出すので除く）
fn inside_path(name: &str) -> Option<&Path> {
    let path = Path::new(name);
    let inside = path
        .components()
        .all(|c| matches!(c, Component::Normal(_) | Component::CurDir));
    (inside && !name.contains('\0')).then_some(path)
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
    use crate::core::text::{base_name, encode_cp932};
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

    #[test]
    fn zip_names_in_cp932() {
        let dir = std::env::temp_dir().join(format!("波形ビューア_zip名_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // UTF-8 の印がない CP932 の名前は、同じ長さの仮の名前で作ってから差し替える。
        // 「表」の 2 バイト目は '\\' と同じ値
        let real = encode_cp932("表.csv");
        let dummy = vec![b'Q'; real.len()];
        let zp = dir.join("a.zip");
        {
            let f = std::fs::File::create(&zp).unwrap();
            let mut z = zip::ZipWriter::new(f);
            z.start_file(
                String::from_utf8(dummy.clone()).unwrap(),
                zip::write::SimpleFileOptions::default(),
            )
            .unwrap();
            z.write_all(b"x").unwrap();
            z.finish().unwrap();
        }
        let mut bytes = std::fs::read(&zp).unwrap();
        for i in 0..=bytes.len() - dummy.len() {
            if bytes[i..i + dummy.len()] == dummy[..] {
                bytes[i..i + real.len()].copy_from_slice(&real);
            }
        }
        std::fs::write(&zp, bytes).unwrap();
        let (temp, files) = extract_zip(&zp).unwrap();
        let names: Vec<&str> = files.iter().map(|f| base_name(f)).collect();
        assert_eq!(names, vec!["表.csv"]);
        let _ = std::fs::remove_dir_all(&temp);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
