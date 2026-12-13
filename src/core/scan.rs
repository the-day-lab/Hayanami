//! ドロップされたパスの展開（フォルダの再帰探索・ZIP の解凍）

use super::parser::{is_loadable, table_extension};
use super::text::decode;
use std::path::{Component, Path, PathBuf};

/// フォルダ/ZIP の探索深さ（直下＋2 階層下まで）
pub const FOLDER_RECURSE_DEPTH: usize = 2;

/// 拡張子が .zip か
pub fn is_zip(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("zip"))
}

/// フォルダ内のファイルを名前順にたどる（名前が '.' で始まるものは飛ばす）。
/// フォルダは depth 階層下まで
fn walk(dir: &Path, depth: usize, found: &mut impl FnMut(PathBuf)) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = rd.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        if e.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        if e.file_type().is_ok_and(|t| t.is_dir()) {
            if depth > 0 {
                walk(&e.path(), depth - 1, found);
            }
        } else {
            found(e.path());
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
            // フォルダ内は、読み込めるファイルと ZIP を集める
            walk(p, FOLDER_RECURSE_DEPTH, &mut |path| {
                if is_zip(&path) {
                    zips.push(path);
                    return;
                }
                let s = path.to_string_lossy().into_owned();
                if is_loadable(&s) {
                    logs.push(s);
                }
            });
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
    // ZIP の直下のファイルも、どの ZIP のものか見分けられるように、ZIP 名のフォルダへ展開する。
    // 名前がパスに使えないときは、一時フォルダの直下
    let root = zip_path
        .file_stem()
        .and_then(|s| s.to_str())
        // Windows はフォルダ名の末尾の空白と点を落とすので、残すと中へ書き出せない
        .map(|s| s.trim_end_matches([' ', '.']))
        .filter(|s| !s.is_empty())
        .and_then(inside_path)
        .map(|stem| temp.join(stem))
        .filter(|dir| std::fs::create_dir(dir).is_ok())
        .unwrap_or_else(|| temp.clone());
    for i in 0..archive.len() {
        let Ok(mut entry) = archive.by_index(i) else {
            continue;
        };
        // UTF-8 でない名前は CP932（Windows で作った ZIP の日本語名）
        let name = decode(entry.name_raw());
        let Some(rel) = inside_path(&name) else {
            continue;
        };
        let out = root.join(rel);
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
    walk(&root, FOLDER_RECURSE_DEPTH, &mut |path| {
        if table_extension(&path).is_some() {
            files.push(path.to_string_lossy().into_owned());
        }
    });
    Some((temp, files))
}

/// extract_zip のうち、表として読み込めるファイルだけを返す
pub fn extract_zip_loadable(zip_path: &Path) -> Option<(PathBuf, Vec<String>)> {
    let (temp, mut files) = extract_zip(zip_path)?;
    files.retain(|f| is_loadable(f));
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

/// ZIP を展開する一時フォルダの名前の先頭。後ろに 16 進 8 桁が続く
const TEMP_PREFIX: &str = "Hayanami_";

/// ZIP を展開するために作った一時フォルダの名前か
pub fn is_temp_dir_name(name: &str) -> bool {
    name.strip_prefix(TEMP_PREFIX)
        .is_some_and(|id| id.len() == 8 && id.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// %TEMP%\Hayanami_XXXXXXXX の一時フォルダを作る
pub fn unique_temp_dir() -> Option<PathBuf> {
    let base = std::env::temp_dir();
    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    for i in 0..1000u64 {
        let name = format!("{TEMP_PREFIX}{:08X}", (seed.wrapping_add(i)) as u32);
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
        // 直下のファイルも ZIP の名前で見分けられるように、ZIP 名のフォルダへ展開する
        let want = ["a.tsv", "sub/b.csv", "sub/sub2/c.tsv"].map(|n| format!("/データ一式/{n}"));
        assert_eq!(names, want);
        let _ = std::fs::remove_dir_all(&temp);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn zip_named_with_trailing_space_or_dots_is_still_extracted() {
        let dir = std::env::temp_dir().join(format!("波形ビューア_zip空白_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for name in ["data .zip", "data...zip", "data . .zip"] {
            let zp = dir.join(name);
            {
                let mut z = zip::ZipWriter::new(std::fs::File::create(&zp).unwrap());
                z.start_file("a.csv", zip::write::SimpleFileOptions::default())
                    .unwrap();
                z.write_all(b"x").unwrap();
                z.finish().unwrap();
            }
            let (temp, files) = extract_zip(&zp).unwrap();
            let want = temp.join("data").join("a.csv");
            assert_eq!(files, [want.to_string_lossy()], "{name}");
            let _ = std::fs::remove_dir_all(&temp);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn zip_named_with_dots_stays_in_the_temp_folder() {
        let dir = std::env::temp_dir().join(format!("波形ビューア_zip点_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // 拡張子を除いた名前が「..」になる
        let zp = dir.join("...zip");
        {
            let mut z = zip::ZipWriter::new(std::fs::File::create(&zp).unwrap());
            z.start_file("a.csv", zip::write::SimpleFileOptions::default())
                .unwrap();
            z.write_all(b"x").unwrap();
            z.finish().unwrap();
        }
        let (temp, files) = extract_zip(&zp).unwrap();
        assert_eq!(files, [temp.join("a.csv").to_string_lossy()]);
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
