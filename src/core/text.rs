//! 文字列処理（CSV/TSV の列分割・数値変換・文字コード変換）
//!
//! 文字コードを問わず扱えるよう、バイト列（&[u8]）単位で処理する。

use std::borrow::Cow;
use std::io::BufRead;

/// 1 行あたりの列数の上限
pub const MAX_COLUMNS: usize = 1024;

/// UTF-8 の BOM（EF BB BF）を取り除く
pub fn strip_bom(b: &[u8]) -> &[u8] {
    b.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(b)
}

/// 行末の CR/LF を取り除く（SplitCSV の先頭処理と同じ）
pub fn trim_newline(mut line: &[u8]) -> &[u8] {
    while let [rest @ .., b'\r' | b'\n'] = line {
        line = rest;
    }
    line
}

/// バイト列を行ごとに分ける（LF 区切り。行末の CR は残す＝C のテキストモード読みと同じく
/// 呼び出し側の SplitCSV/SplitTSV が取り除く）。最後の行に改行がなくても 1 行として返す
pub fn lines(buf: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut rest = buf;
    std::iter::from_fn(move || {
        let start = rest;
        // skip_until は改行をまとめて探すので、1 バイトずつ調べるより速い（改行を含む長さを返す）
        let n = rest.skip_until(b'\n').ok().filter(|&n| n > 0)?;
        let line = &start[..n];
        Some(line.strip_suffix(b"\n").unwrap_or(line))
    })
}

/// CSV の列分割（引用符で囲まれた列は引用符の中だけを取り出す。
/// 引用符の中の `""` はエスケープとして扱わない。末尾のカンマの後ろは列にならない）
pub fn split_csv(line: &[u8]) -> Vec<&[u8]> {
    let mut fields = Vec::new();
    split_csv_into(line, &mut fields);
    fields
}

/// split_csv の結果を、呼び出し側の入れ物に入れる（行ごとのメモリ確保を避ける）
pub fn split_csv_into<'a>(line: &'a [u8], fields: &mut Vec<&'a [u8]>) {
    split_csv_by_into(line, b',', fields);
}

/// split_csv の区切りを sep にしたもの（; 区切りの CSV 用）
pub fn split_csv_by(line: &[u8], sep: u8) -> Vec<&[u8]> {
    let mut fields = Vec::new();
    split_csv_by_into(line, sep, &mut fields);
    fields
}

/// split_csv_by の結果を、呼び出し側の入れ物に入れる
pub fn split_csv_by_into<'a>(line: &'a [u8], sep: u8, fields: &mut Vec<&'a [u8]>) {
    fields.clear();
    let line = trim_newline(line);
    let mut p = 0;
    let len = line.len();
    while p < len && fields.len() < MAX_COLUMNS {
        if line[p] == b'"' {
            p += 1;
            let start = p;
            while p < len && line[p] != b'"' {
                p += 1;
            }
            fields.push(&line[start..p]);
            if p < len {
                p += 1; // 閉じ引用符
            }
            if p < len && line[p] == sep {
                p += 1;
            }
        } else {
            let start = p;
            while p < len && line[p] != sep {
                p += 1;
            }
            fields.push(&line[start..p]);
            if p < len {
                p += 1; // 区切り
            }
        }
    }
}

/// タブ区切りの列分割（空行でも 1 列として返す）
pub fn split_tsv(line: &[u8]) -> Vec<&[u8]> {
    let mut fields = Vec::new();
    split_tsv_into(line, &mut fields);
    fields
}

/// split_tsv の結果を、呼び出し側の入れ物に入れる
pub fn split_tsv_into<'a>(line: &'a [u8], fields: &mut Vec<&'a [u8]>) {
    fields.clear();
    let line = trim_newline(line);
    let mut start = 0;
    for (i, &c) in line.iter().enumerate() {
        if fields.len() + 1 >= MAX_COLUMNS {
            break;
        }
        if c == b'\t' {
            fields.push(&line[start..i]);
            start = i + 1;
        }
    }
    fields.push(&line[start..]);
}

/// ASCII の大文字小文字を区別しない比較（C の _stricmp == 0 相当）
pub fn eq_ignore_case(a: &[u8], b: &str) -> bool {
    a.eq_ignore_ascii_case(b.as_bytes())
}

/// C の isspace と同じ ASCII 空白（' ' \t \n \v \f \r）
fn is_c_space(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n' | 0x0B | 0x0C | b'\r')
}

/// C の strtod 相当。数値として読めた部分の値と、読んだバイト数を返す
/// （1 文字も読めなければ None＝C で endptr == 先頭 になる場合）
pub fn strtod_prefix(s: &[u8]) -> Option<(f64, usize)> {
    let n = s.len();
    let mut p = 0;
    while p < n && is_c_space(s[p]) {
        p += 1;
    }
    let num_start = p;
    if p < n && (s[p] == b'+' || s[p] == b'-') {
        p += 1;
    }
    // inf / infinity / nan
    let rest = &s[p..];
    let lower: Vec<u8> = rest
        .iter()
        .take(8)
        .map(|c| c.to_ascii_lowercase())
        .collect();
    let neg = num_start < n && s[num_start] == b'-';
    if lower.starts_with(b"infinity") {
        return Some((
            if neg {
                f64::NEG_INFINITY
            } else {
                f64::INFINITY
            },
            p + 8,
        ));
    }
    if lower.starts_with(b"inf") {
        return Some((
            if neg {
                f64::NEG_INFINITY
            } else {
                f64::INFINITY
            },
            p + 3,
        ));
    }
    if lower.starts_with(b"nan") {
        return Some((f64::NAN, p + 3));
    }
    let digits_start = p;
    while p < n && s[p].is_ascii_digit() {
        p += 1;
    }
    let mut mant_digits = p - digits_start;
    if p < n && s[p] == b'.' {
        let dot = p;
        p += 1;
        let frac_start = p;
        while p < n && s[p].is_ascii_digit() {
            p += 1;
        }
        mant_digits += p - frac_start;
        if mant_digits == 0 {
            p = dot;
        }
    }
    if mant_digits == 0 {
        return None;
    }
    // 指数部（e の後ろに数字が続く場合のみ）
    if p < n && (s[p] == b'e' || s[p] == b'E') {
        let mut q = p + 1;
        if q < n && (s[q] == b'+' || s[q] == b'-') {
            q += 1;
        }
        let exp_start = q;
        while q < n && s[q].is_ascii_digit() {
            q += 1;
        }
        if q > exp_start {
            p = q;
        }
    }
    let text = std::str::from_utf8(&s[num_start..p]).ok()?;
    let text = text.strip_prefix('+').unwrap_or(text);
    let v: f64 = text.parse().ok()?;
    Some((v, p))
}

/// C の atoi 相当（先頭の空白・符号・数字列のみ。読めなければ 0）
pub fn atoi(s: &[u8]) -> i64 {
    let n = s.len();
    let mut p = 0;
    while p < n && is_c_space(s[p]) {
        p += 1;
    }
    let mut neg = false;
    if p < n && (s[p] == b'+' || s[p] == b'-') {
        neg = s[p] == b'-';
        p += 1;
    }
    let mut v: i64 = 0;
    while p < n && s[p].is_ascii_digit() {
        v = v.saturating_mul(10).saturating_add(i64::from(s[p] - b'0'));
        p += 1;
    }
    if neg { -v } else { v }
}

/// C の strtol(…, 10) 相当（数字が 1 つも読めなければ None）
pub fn strtol_prefix(s: &[u8]) -> Option<i64> {
    let n = s.len();
    let mut p = 0;
    while p < n && is_c_space(s[p]) {
        p += 1;
    }
    if p < n && (s[p] == b'+' || s[p] == b'-') {
        p += 1;
    }
    if p < n && s[p].is_ascii_digit() {
        Some(atoi(s))
    } else {
        None
    }
}

// ------------------------------------------------------------
// 文字コード変換
// ------------------------------------------------------------

/// バイト列を文字列にする（UTF-8 として正しければそのまま、そうでなければ CP932）
pub fn decode(b: &[u8]) -> String {
    match std::str::from_utf8(b) {
        Ok(s) => s.to_string(),
        Err(_) => decode_cp932(b),
    }
}

/// CP932 のバイト列を文字列にする（CP932 として読めないバイトは U+FFFD）
pub fn decode_cp932(b: &[u8]) -> String {
    encoding_rs::SHIFT_JIS
        .decode_without_bom_handling(b)
        .0
        .into_owned()
}

/// 文字列を CP932 のバイト列にする（CP932 にない文字は '?'。出力ファイルは Excel で開ける CP932 にする）。
/// 出力は 1 欄ごとに呼ぶので、変換が要らない ASCII は借りたまま返す
pub fn encode_cp932(s: &str) -> Cow<'_, [u8]> {
    let (bytes, _, had_errors) = encoding_rs::SHIFT_JIS.encode(s);
    if !had_errors {
        return bytes;
    }
    // encoding_rs は変換できない文字を "&#数字;" にするので、そのときだけ 1 文字ずつ変換して '?' にする
    let mut out = Vec::with_capacity(s.len());
    let mut buf = [0u8; 4];
    for c in s.chars() {
        let (b, _, err) = encoding_rs::SHIFT_JIS.encode(c.encode_utf8(&mut buf));
        if err {
            out.push(b'?');
        } else {
            out.extend_from_slice(&b);
        }
    }
    Cow::Owned(out)
}

/// パスの最後の要素（ファイル名）。 '\\' と '/' の両方を区切りとみなす
pub fn base_name(path: &str) -> &str {
    match path.rfind(['\\', '/']) {
        Some(i) => &path[i + 1..],
        None => path,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_keep_cr_and_the_last_line() {
        let got: Vec<&[u8]> = lines(b"a\r\n\nb").collect();
        assert_eq!(got, vec![&b"a\r"[..], b"", b"b"]);
        assert_eq!(lines(b"a\n").count(), 1);
        assert_eq!(lines(b"").count(), 0);
    }

    #[test]
    fn split_csv_like_c() {
        let f = split_csv(b"a,b,c\r\n");
        assert_eq!(f, vec![&b"a"[..], b"b", b"c"]);
        // 末尾カンマの後ろは列にならない
        assert_eq!(split_csv(b"a,b,").len(), 2);
        // 空の列
        assert_eq!(split_csv(b"a,,c"), vec![&b"a"[..], b"", b"c"]);
        // 引用符
        assert_eq!(split_csv(b"\"x,y\",z"), vec![&b"x,y"[..], b"z"]);
        // 空行は 0 列
        assert!(split_csv(b"\r\n").is_empty());
    }

    #[test]
    fn split_tsv_like_c() {
        assert_eq!(split_tsv(b"a\tb\t\n"), vec![&b"a"[..], b"b", b""]);
        assert_eq!(split_tsv(b""), vec![&b""[..]]);
    }

    #[test]
    fn strtod_like_c() {
        assert_eq!(strtod_prefix(b"12abc"), Some((12.0, 2)));
        assert_eq!(strtod_prefix(b" 1.5e3x"), Some((1500.0, 6)));
        assert_eq!(strtod_prefix(b"1e"), Some((1.0, 1)));
        assert_eq!(strtod_prefix(b"abc"), None);
        assert_eq!(strtod_prefix(b"-.5"), Some((-0.5, 3)));
        assert_eq!(strtod_prefix(b"."), None);
        assert!(strtod_prefix(b"nan").unwrap().0.is_nan());
        assert_eq!(atoi(b" 42x"), 42);
        assert_eq!(strtol_prefix(b"x"), None);
    }

    #[test]
    fn cp932_round_trip() {
        let s = "時刻,温度";
        let b = encode_cp932(s);
        assert_ne!(*b, *s.as_bytes());
        assert_eq!(decode(&b), s);
        assert_eq!(decode(s.as_bytes()), s);
        // CP932 にない文字は C の WideCharToMultiByte と同じく '?'
        assert_eq!(*encode_cp932("a😀b"), *b"a?b");
    }
}
