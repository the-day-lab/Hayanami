//! printf 互換の数値書式（%g・%f・%e）と、グラフ軸ラベルの桁数決定

use std::io::Write as _;

/// 指数部を C の printf と同じ「e+05」形式（符号付き・最低 2 桁）にする
fn fix_exponent(s: &str) -> String {
    match s.find('e') {
        Some(i) => {
            let (mant, exp) = s.split_at(i);
            let exp = &exp[1..];
            let (sign, digits) = match exp.strip_prefix('-') {
                Some(d) => ('-', d),
                None => ('+', exp),
            };
            format!("{mant}e{sign}{digits:0>2}")
        }
        None => s.to_string(),
    }
}

fn special(v: f64) -> Option<String> {
    if v.is_nan() {
        Some("nan".to_string())
    } else if v.is_infinite() {
        Some(if v > 0.0 { "inf" } else { "-inf" }.to_string())
    } else {
        None
    }
}

/// 小数の数字列（"1234" など）の末尾に 1 を足す（繰り上がりで桁が増えたら true）
fn increment_digits(d: &mut Vec<u8>) -> bool {
    for c in d.iter_mut().rev() {
        if *c == b'9' {
            *c = b'0';
        } else {
            *c += 1;
            return false;
        }
    }
    d.insert(0, b'1');
    true
}

/// 残りの桁がちょうど「5000…」（中間の値）か
fn is_exact_tie(rest: &str) -> bool {
    rest.starts_with('5') && rest[1..].bytes().all(|c| c == b'0')
}

/// 固定小数の prec 桁でちょうど中間になりうるか
/// （最短表記 short の小数部が prec+1 桁で末尾が 5 のときだけ）
fn may_tie_fixed(short: &str, prec: usize) -> bool {
    short
        .find('.')
        .is_some_and(|d| short.len() - d - 1 == prec + 1 && short.ends_with('5'))
}

/// 指数表記の小数 prec 桁でちょうど中間になりうるか
/// （最短表記の仮数 mant が prec+2 桁で末尾が 5 のときだけ）
fn may_tie_exp(mant: &str, prec: usize) -> bool {
    mant.bytes().filter(|&c| c != b'.').count() == prec + 2 && mant.ends_with('5')
}

/// "%.*f"。C の printf と同じく、ちょうど中間の値は 0 から遠い方へ丸める
/// （Rust の書式は偶数側へ丸めるため、1711.125 が C では 1711.13、Rust では 1711.12 になる）
fn fixed_half_away(v: f64, prec: usize) -> String {
    // 大半はここで抜ける
    if !may_tie_fixed(&format!("{}", v.abs()), prec) {
        return format!("{v:.prec$}");
    }
    let long = format!("{:.*}", prec + 60, v.abs());
    let dot = long.find('.').unwrap_or(long.len());
    let frac = long.get(dot + 1..).unwrap_or("");
    if !is_exact_tie(&frac[prec.min(frac.len())..]) {
        return format!("{v:.prec$}");
    }
    let mut d: Vec<u8> = format!("{}{}", &long[..dot], &frac[..prec]).into_bytes();
    increment_digits(&mut d);
    let s = String::from_utf8(d).unwrap_or_default();
    let split = s.len() - prec;
    let mut out = s[..split].to_string();
    if prec > 0 {
        out.push('.');
        out.push_str(&s[split..]);
    }
    if v.is_sign_negative() {
        format!("-{out}")
    } else {
        out
    }
}

/// "%.*e" の仮数と指数（中間の値は 0 から遠い方へ丸める）。戻り値は Rust 形式 "1.23e5"
fn exp_half_away(v: f64, prec: usize) -> String {
    // 中間になりうるときだけ精密に調べる
    let short = format!("{:e}", v.abs());
    if !may_tie_exp(short.split('e').next().unwrap_or_default(), prec) {
        return format!("{v:.prec$e}");
    }
    let long = format!("{:.*e}", prec + 60, v.abs());
    let (mant, exp) = long.split_at(long.find('e').unwrap_or(long.len()));
    let mut exp: i32 = exp.get(1..).and_then(|x| x.parse().ok()).unwrap_or(0);
    let digits: String = mant.chars().filter(|c| *c != '.').collect();
    if !is_exact_tie(&digits[(prec + 1).min(digits.len())..]) {
        return format!("{v:.prec$e}");
    }
    let mut d: Vec<u8> = digits.as_bytes()[..prec + 1].to_vec();
    if increment_digits(&mut d) {
        d.pop();
        exp += 1;
    }
    let s = String::from_utf8(d).unwrap_or_default();
    let mut out = s[..1].to_string();
    if prec > 0 {
        out.push('.');
        out.push_str(&s[1..]);
    }
    let sign = if v.is_sign_negative() { "-" } else { "" };
    format!("{sign}{out}e{exp}")
}

/// printf("%.*f", prec, v)
pub fn fmt_f(v: f64, prec: usize) -> String {
    if let Some(s) = special(v) {
        return s;
    }
    fixed_half_away(v, prec)
}

/// printf("%.*e", prec, v)
pub fn fmt_e(v: f64, prec: usize) -> String {
    if let Some(s) = special(v) {
        return s;
    }
    fix_exponent(&exp_half_away(v, prec))
}

/// 末尾の 0 と小数点を取り除く（%g の既定動作）
fn strip_trailing_zeros(s: &str) -> &str {
    if !s.contains('.') {
        return s;
    }
    s.trim_end_matches('0').trim_end_matches('.')
}

/// stack_format の作業場所の大きさ（"{}" は f64 の最大値でも 309 文字）
const STACK_TEXT: usize = 400;

/// buf へ書式化して、その文字列を返す。CSV 出力は 1 欄ごとに呼ぶのでヒープを使わない
fn stack_format<'a>(buf: &'a mut [u8; STACK_TEXT], args: std::fmt::Arguments) -> &'a str {
    let mut rest = &mut buf[..];
    // 収まる長さしか渡さないので失敗しない
    let _ = rest.write_fmt(args);
    let len = STACK_TEXT - rest.len();
    std::str::from_utf8(&buf[..len]).unwrap_or_default()
}

/// 指数部 "e+05"
fn push_exponent(out: &mut Vec<u8>, exp: i32) {
    let sign = if exp < 0 { '-' } else { '+' };
    // Vec への書き込みは失敗しない
    let _ = write!(out, "e{sign}{:02}", exp.unsigned_abs());
}

/// printf("%.*g", prec, v)
pub fn fmt_g(v: f64, prec: usize) -> String {
    let mut out = Vec::new();
    fmt_g_into(&mut out, v, prec);
    // 書くのは ASCII だけ
    String::from_utf8(out).unwrap_or_default()
}

/// fmt_g の結果を out の末尾に足す
pub fn fmt_g_into(out: &mut Vec<u8>, v: f64, prec: usize) {
    if let Some(s) = special(v) {
        out.extend_from_slice(s.as_bytes());
        return;
    }
    let p = if prec == 0 { 1 } else { prec };
    let negative = v.is_sign_negative();
    if v == 0.0 {
        out.extend_from_slice(if negative { b"-0" } else { b"0" });
        return;
    }
    // 最短表記 "d.ddde5" を、数字の並びと指数に分ける
    let mut buf = [0; STACK_TEXT];
    let short = stack_format(&mut buf, format_args!("{:e}", v.abs()));
    let (mant, e) = short.split_once('e').unwrap_or_default();
    let x: i32 = e.parse().unwrap_or(0);
    let mut digits = [0u8; 24];
    let mut n = 0;
    for c in mant.bytes().filter(|&c| c != b'.') {
        digits[n] = c;
        n += 1;
    }
    let digits = &digits[..n];
    // 速い道：最短表記の有効数字が p 桁以内なら丸めは起きないので、その数字をそのまま並べる
    // （CSV 出力のほとんどの値はここで済む）
    if n <= p {
        if negative {
            out.push(b'-');
        }
        if x < -4 || x >= p as i32 {
            out.push(digits[0]);
            if n > 1 {
                out.push(b'.');
                out.extend_from_slice(&digits[1..]);
            }
            push_exponent(out, x);
        } else if x < 0 {
            out.extend_from_slice(b"0.");
            out.resize(out.len() + (-x - 1) as usize, b'0');
            out.extend_from_slice(digits);
        } else {
            let int_len = x as usize + 1;
            if n <= int_len {
                out.extend_from_slice(digits);
                out.resize(out.len() + int_len - n, b'0');
            } else {
                out.extend_from_slice(&digits[..int_len]);
                out.push(b'.');
                out.extend_from_slice(&digits[int_len..]);
            }
        }
        return;
    }
    // 有効数字 p 桁に丸める。ちょうど中間になりうる値だけ、精密な方で丸める
    let precise;
    let mut buf = [0; STACK_TEXT];
    let e_str = if may_tie_exp(mant, p - 1) {
        precise = exp_half_away(v, p - 1);
        precise.as_str()
    } else {
        stack_format(&mut buf, format_args!("{v:.*e}", p - 1))
    };
    let (mant, e) = e_str.split_once('e').unwrap_or((e_str, "0"));
    let exp: i32 = e.parse().unwrap_or(0);
    if exp < -4 || exp >= p as i32 {
        out.extend_from_slice(strip_trailing_zeros(mant).as_bytes());
        push_exponent(out, exp);
        return;
    }
    let decimals = (p as i32 - 1 - exp).max(0) as usize;
    let mut buf = [0; STACK_TEXT];
    if may_tie_fixed(
        stack_format(&mut buf, format_args!("{}", v.abs())),
        decimals,
    ) {
        let s = fixed_half_away(v, decimals);
        out.extend_from_slice(strip_trailing_zeros(&s).as_bytes());
    } else {
        let s = stack_format(&mut buf, format_args!("{v:.decimals$}"));
        out.extend_from_slice(strip_trailing_zeros(s).as_bytes());
    }
}

/// printf("%+.*g", prec, v)（散布図の近似直線の式）
pub fn fmt_g_signed(v: f64, prec: usize) -> String {
    let s = fmt_g(v, prec);
    if s.starts_with('-') || v.is_nan() {
        s
    } else {
        format!("+{s}")
    }
}

/// Y 軸目盛り全体で共通の小数点以下桁数。負なら指数表記
fn determine_axis_decimals(v_min: f64, v_max: f64) -> i32 {
    let av = v_min.abs().max(v_max.abs());
    if av == 0.0 {
        return 0;
    }
    if !(1e-9..1e15).contains(&av) {
        return -1;
    }
    let mut decimals = if av >= 1.0 {
        let int_digits = av.log10().floor() as i32 + 1;
        (5 - int_digits).max(0)
    } else {
        let neg_exp = av.log10().floor() as i32;
        -neg_exp + 3
    };
    if decimals > 12 {
        decimals = 12;
    }
    decimals
}

/// 目盛り値が区別できる最小の桁数
pub fn determine_axis_decimals_for_ticks(
    v_min: f64,
    v_max: f64,
    ticks: impl IntoIterator<Item = f64>,
) -> i32 {
    let max_dec = determine_axis_decimals(v_min, v_max);
    if max_dec <= 0 {
        return max_dec;
    }
    let mut actual = 0;
    for v in ticks {
        let s = fmt_f(v, max_dec as usize);
        if let Some(dot) = s.find('.') {
            let frac = s[dot + 1..].trim_end_matches('0');
            actual = actual.max(frac.len() as i32);
        }
    }
    actual
}

/// 軸の数値ラベル
pub fn format_axis_number_fixed(v: f64, decimals: i32) -> String {
    if decimals < 0 {
        return fmt_e(v, 3);
    }
    let s = fmt_f(v, decimals as usize);
    if let Some(rest) = s.strip_prefix('-')
        && rest.chars().all(|c| c == '0' || c == '.')
    {
        return rest.to_string();
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn g_format_like_printf() {
        assert_eq!(fmt_g(1234.5678, 6), "1234.57");
        assert_eq!(fmt_g(0.0001234, 6), "0.0001234");
        assert_eq!(fmt_g(0.00001234, 6), "1.234e-05");
        assert_eq!(fmt_g(1234567.0, 6), "1.23457e+06");
        assert_eq!(fmt_g(100.0, 6), "100");
        assert_eq!(fmt_g(0.5, 4), "0.5");
        assert_eq!(fmt_g(-2.0, 4), "-2");
        assert_eq!(fmt_g(0.0, 6), "0");
        assert_eq!(fmt_g(1e100, 6), "1e+100");
        assert_eq!(fmt_g(123456.0, 6), "123456");
        assert_eq!(fmt_g(1.0e5, 6), "100000");
        assert_eq!(fmt_g(1.0e6, 6), "1e+06");
        assert_eq!(fmt_g(0.0001, 6), "0.0001");
        assert_eq!(fmt_g(0.00001, 6), "1e-05");
        assert_eq!(fmt_g(-12.5, 6), "-12.5");
        assert_eq!(fmt_g(1.5e-7, 6), "1.5e-07");
        assert_eq!(fmt_g(999999.5, 6), "1e+06");
        assert_eq!(fmt_g_signed(3.5, 4), "+3.5");
        assert_eq!(fmt_g_signed(-3.5, 4), "-3.5");
        // ちょうど中間の値は C（msvcrt）と同じく 0 から遠い方へ丸める
        assert_eq!(fmt_g(1711.125, 6), "1711.13");
        assert_eq!(fmt_g(-1711.125, 6), "-1711.13");
        assert_eq!(fmt_f(0.125, 2), "0.13");
        assert_eq!(fmt_f(2.5, 0), "3");
        assert_eq!(fmt_f(9.995, 2), "9.99"); // 9.995 は 2 進数で 9.99499… のため中間ではない
        assert_eq!(fmt_g(999999.5, 6), "1e+06");
        assert_eq!(fmt_e(1.25, 1), "1.3e+00");
        assert_eq!(fmt_e(9.5, 0), "1e+01");
    }

    #[test]
    fn e_format_like_printf() {
        assert_eq!(fmt_e(12345.678, 3), "1.235e+04");
        assert_eq!(fmt_e(0.000123, 3), "1.230e-04");
    }

    #[test]
    fn axis_decimals() {
        // 0〜480 は小数不要
        assert_eq!(
            determine_axis_decimals_for_ticks(0.0, 480.0, [0.0, 120.0, 240.0]),
            0
        );
        assert_eq!(
            determine_axis_decimals_for_ticks(0.0, 1.0, [0.0, 0.25, 0.5]),
            2
        );
        assert_eq!(format_axis_number_fixed(-0.0001, 2), "0.00");
        assert_eq!(format_axis_number_fixed(1e20, -1), "1.000e+20");
        assert_eq!(determine_axis_decimals_for_ticks(0.0, 1e20, [0.0]), -1);
    }
}

#[cfg(test)]
mod tmp_snapshot {
    use super::*;
    use std::hash::{DefaultHasher, Hash, Hasher};

    #[test]
    fn tmp_print_hash() {
        let mut h = DefaultHasher::new();
        let mut x = 0x9E37_79B9_7F4A_7C15u64;
        let mut n = 0u32;
        let mut check = |v: f64| {
            for p in 0..12 {
                (fmt_g(v, p), fmt_f(v, p), fmt_e(v, p)).hash(&mut h);
                n += 1;
            }
        };
        for i in -200_000i64..200_000 {
            check(i as f64 / 8.0);
            check(i as f64 / 1000.0);
        }
        for _ in 0..200_000 {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            check(f64::from_bits(x));
        }
        println!("HASH {} {}", h.finish(), n);
    }
}
