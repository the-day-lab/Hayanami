//! ドロップされたファイル群をシリーズ（連番ファイル）ごとにまとめる

use super::text::{base_name, encode_cp932};
use std::collections::{BTreeMap, HashSet};

/// 読み込めるソース（シリーズ）の数の上限
pub const MAX_SOURCES: usize = 32;

/// 連番ファイルのシリーズ名（拡張子と末尾の "_数字" を除いたファイル名）
pub fn extract_series_name(path: &str) -> String {
    let mut name = base_name(path).to_string();
    if let Some(dot) = name.rfind('.') {
        name.truncate(dot);
    }
    let b = name.as_bytes();
    let len = b.len();
    let mut i = len as isize - 1;
    while i >= 0 && b[i as usize].is_ascii_digit() {
        i -= 1;
    }
    if i >= 1 && b[i as usize] == b'_' && (i as usize) < len - 1 {
        name.truncate(i as usize);
    }
    name
}

/// ファイル名順に並べ、シリーズごとのグループに分ける。
/// 並び順は ファイル名（CP932 のバイト列）の比較で決める
pub fn group_files(mut files: Vec<String>) -> Vec<Vec<String>> {
    files.sort_by_cached_key(|f| encode_cp932(base_name(f)).into_owned());
    let mut groups: Vec<Vec<String>> = Vec::new();
    let mut last_series = String::new();
    for f in files {
        let series = extract_series_name(&f);
        let new_group = match groups.last() {
            None => true,
            Some(_) => series != last_series,
        };
        if new_group {
            groups.push(vec![f]);
        } else if let Some(g) = groups.last_mut() {
            g.push(f);
        }
        last_series = series;
    }
    groups.into_iter().flat_map(split_by_folder).collect()
}

/// 同じファイル名が 2 つ以上あるシリーズは、別々のデータとみなしてフォルダごとに分ける
/// （名前が重ならなければ、フォルダが違っても続きのファイルとしてつなぐ）
fn split_by_folder(group: Vec<String>) -> Vec<Vec<String>> {
    let mut names = HashSet::new();
    if group
        .iter()
        .all(|f| names.insert(base_name(f).to_lowercase()))
    {
        return vec![group];
    }
    let mut folders: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for f in group {
        let folder = f[..f.len() - base_name(&f).len()].to_lowercase();
        folders.entry(folder).or_default().push(f);
    }
    folders.into_values().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn series_name() {
        assert_eq!(
            extract_series_name(r"C:\a\data_20260914_001.log"),
            "data_20260914"
        );
        assert_eq!(extract_series_name("data_abc.log"), "data_abc");
        assert_eq!(extract_series_name("_123.log"), "_123");
        assert_eq!(extract_series_name("abc_.log"), "abc_");
        assert_eq!(extract_series_name("x_1"), "x");
    }

    #[test]
    fn same_file_names_are_split_by_folder() {
        let files = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        // 同じ名前が 2 つのフォルダにあれば別のデータ
        let g = group_files(files(&[
            r"C:\b\t_001.csv",
            r"C:\a\t_001.csv",
            r"C:\a\t_002.csv",
        ]));
        assert_eq!(
            g,
            vec![
                files(&[r"C:\a\t_001.csv", r"C:\a\t_002.csv"]),
                files(&[r"C:\b\t_001.csv"]),
            ]
        );
        // 名前が重ならなければ、フォルダが違ってもつなぐ
        let g = group_files(files(&[r"C:\jan\t_001.csv", r"C:\feb\t_002.csv"]));
        assert_eq!(g.len(), 1);
    }

    #[test]
    fn grouping_by_series() {
        let files = vec![
            r"C:\d\data_a_002.log".to_string(),
            r"C:\d\data_b_001.log".to_string(),
            r"C:\d\data_a_001.log".to_string(),
        ];
        let g = group_files(files);
        assert_eq!(g.len(), 2);
        assert_eq!(g[0], vec![r"C:\d\data_a_001.log", r"C:\d\data_a_002.log"]);
        assert_eq!(g[1], vec![r"C:\d\data_b_001.log"]);
    }
}
