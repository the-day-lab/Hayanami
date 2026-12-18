//! 日時の解析・書式化
//!
//! 日時は「現地時刻をそのまま UTC とみなした通算ミリ秒」で持つ。取り込みと表示の両方で
//! 同じ扱いにするため、画面・出力ファイルの日時文字列は入力と一致する

use crate::tr;
use std::sync::atomic::{AtomicBool, Ordering};

/// 年が最後で、日と月のどちらが先か決められない日付（04/05/2026 など）を「日/月/年」と読むか。
/// 偽なら「月/日/年」。画面の設定から変える
static DAY_FIRST: AtomicBool = AtomicBool::new(false);

/// 決められない日付の読み方を設定する
pub fn set_day_first_by_default(day_first: bool) {
    DAY_FIRST.store(day_first, Ordering::Relaxed);
}

/// 決められない日付を「日/月/年」と読むか
pub fn day_first_by_default() -> bool {
    DAY_FIRST.load(Ordering::Relaxed)
}
// ------------------------------------------------------------
// 行番号軸（日時の列がない CSV）
// ------------------------------------------------------------
// 時刻の代わりに「通常の日時ではありえない負の値」を持たせる。1 行を 1000（＝1 秒ぶん）とし、
// 描画・ズーム・範囲選択は日時のデータと同じ処理のまま使う。表示する所だけ行番号に切り替える。

/// 行番号 0 に当たる値
const ROW_AXIS_BASE: f64 = -1.0e12;

/// 行番号（1 始まり）→ 内部の時刻値
pub fn row_to_ts(row: usize) -> f64 {
    ROW_AXIS_BASE + row as f64 * 1000.0
}

/// 内部の時刻値が行番号軸のものか
pub fn is_row_ts(ts: f64) -> bool {
    ts.is_finite() && ts < 0.0
}

/// 内部の時刻値 → 行番号（行の間の位置は四捨五入）
pub fn ts_to_row(ts: f64) -> i64 {
    ((ts - ROW_AXIS_BASE) / 1000.0).round() as i64
}

/// 年月日時分秒（mktime と同じく範囲外の値は繰り上げ・繰り下げる）→ 通算秒。
/// 扱えない範囲（1970 年より前など）の場合は None
fn civil_to_secs(year: i64, month: i64, day: i64, h: i64, mi: i64, s: i64) -> Option<i64> {
    // 月の繰り上げ（13 月 → 翌年 1 月など）
    let y = year + (month - 1).div_euclid(12);
    let m = (month - 1).rem_euclid(12) + 1;
    let days = days_from_civil(y, m, 1) + (day - 1);
    let secs = days * 86400 + h * 3600 + mi * 60 + s;
    // MSVC の mktime が扱える範囲（1970-01-01〜3000-12-31）外は失敗扱い
    if !(0..=32_535_215_999).contains(&secs) {
        return None;
    }
    Some(secs)
}

/// 1970-01-01 からの通算日数（Howard Hinnant のアルゴリズム）
pub fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// 通算日数 → (年, 月, 日)
pub fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// C の struct tm 相当
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tm {
    pub year: i64,
    pub mon: i64, // 1〜12
    pub mday: i64,
    pub hour: i64,
    pub min: i64,
    pub sec: i64,
    pub wday: i64, // 0=日曜
    pub yday: i64, // 0〜365
    pub msec: i64, // 0〜999（C の struct tm にはない。%f 用）
}

/// 通算秒 → Tm（C の localtime 相当。負の値は None）
pub fn secs_to_tm(secs: i64) -> Option<Tm> {
    if secs < 0 {
        return None;
    }
    let days = secs.div_euclid(86400);
    let rem = secs.rem_euclid(86400);
    let (year, mon, mday) = civil_from_days(days);
    Some(Tm {
        year,
        mon,
        mday,
        hour: rem / 3600,
        min: (rem % 3600) / 60,
        sec: rem % 60,
        wday: (days + 4).rem_euclid(7), // 1970-01-01 は木曜
        yday: days - days_from_civil(year, 1, 1),
        msec: 0,
    })
}

/// sscanf の %d（先頭の空白を読み飛ばし、符号・数字。width>0 なら符号を含めて最大 width 文字）
fn scan_int(s: &[u8], p: &mut usize, width: usize) -> Option<i64> {
    while *p < s.len() && matches!(s[*p], b' ' | b'\t' | b'\n' | 0x0B | 0x0C | b'\r') {
        *p += 1;
    }
    let limit = if width == 0 { usize::MAX } else { width };
    let start = *p;
    let mut q = *p;
    let mut neg = false;
    if q < s.len() && (s[q] == b'+' || s[q] == b'-') && q - start < limit {
        neg = s[q] == b'-';
        q += 1;
    }
    let digits_start = q;
    let mut v: i64 = 0;
    while q < s.len() && s[q].is_ascii_digit() && q - start < limit {
        v = v.saturating_mul(10).saturating_add(i64::from(s[q] - b'0'));
        q += 1;
    }
    if q == digits_start {
        return None;
    }
    *p = q;
    Some(if neg { -v } else { v })
}

/// "YYYY-MM-DD HH:MM:SS.mmm" / "YYYY/MM/DD HH:MM:SS.mmm" → ミリ秒。
/// 失敗時は 0.0
pub fn parse_datetime_to_ms(s: &[u8]) -> f64 {
    // 63 文字までをコピーしてから '/' '-' を空白に置き換えて sscanf する（行ごとに呼ぶので確保しない）
    let mut buf = [0u8; 63];
    let len = s.len().min(buf.len());
    buf[..len].copy_from_slice(&s[..len]);
    let len = buf[..len].iter().position(|&c| c == 0).unwrap_or(len);
    let tmp = &mut buf[..len];
    for c in tmp.iter_mut() {
        if *c == b'/' || *c == b'-' {
            *c = b' ';
        }
    }
    // 書式 "%d %d %d %d:%d:%d"
    let mut p = 0;
    let mut vals = [0i64; 6];
    let mut n = 0;
    let seps: [Option<u8>; 6] = [
        None,
        Some(b' '),
        Some(b' '),
        Some(b' '),
        Some(b':'),
        Some(b':'),
    ];
    for (i, sep) in seps.iter().enumerate() {
        match sep {
            Some(b' ') => {} // 書式中の空白は 0 個以上の空白に一致（%d 側で読み飛ばす）
            Some(c) => {
                if p < tmp.len() && tmp[p] == *c {
                    p += 1;
                } else {
                    break;
                }
            }
            None => {}
        }
        match scan_int(tmp, &mut p, 0) {
            Some(v) => {
                vals[i] = v;
                n += 1;
            }
            None => break,
        }
    }
    if n < 6 {
        return 0.0;
    }
    match civil_to_secs(vals[0], vals[1], vals[2], vals[3], vals[4], vals[5]) {
        Some(secs) => secs as f64 * 1000.0 + fraction_ms(&tmp[p..]),
        None => 0.0,
    }
}

/// 秒の後ろの ".ddd" をミリ秒にする。桁数は問わない（".5" は 500、".123456" は 123.456）
fn fraction_ms(rest: &[u8]) -> f64 {
    let Some(digits) = rest.strip_prefix(b".") else {
        return 0.0;
    };
    let (mut value, mut scale) = (0u64, 1u64);
    for &c in digits.iter().take_while(|c| c.is_ascii_digit()).take(9) {
        value = value * 10 + u64::from(c - b'0');
        scale *= 10;
    }
    (value * 1000) as f64 / scale as f64
}

/// 手入力の日時を時刻の値にする。省いた年・日付は base（今の表示の時刻）のものを使う。
/// 「年/月/日 時:分:秒.ミリ秒」「月/日 時:分」「時:分:秒」「年/月/日」の形。
/// base が行番号軸のときは、行番号の数字
pub fn parse_input_time(text: &str, base: f64) -> Option<f64> {
    let text = text.trim();
    if is_row_ts(base) {
        return text.parse().ok().filter(|&r| r > 0).map(row_to_ts);
    }
    let (tm, _) = split_ms(base)?;
    let mut parts = text.split_whitespace();
    let (first, second) = (parts.next()?, parts.next());
    if parts.next().is_some() {
        return None;
    }
    let (date, time) = match second {
        Some(time) => (Some(first), time),
        None if first.contains(':') => (None, first),
        None => (Some(first), "0:0"),
    };
    let number = |s: &str| s.parse::<i64>().ok().filter(|&v| v >= 0);
    let (year, mon, mday) = match date {
        None => (tm.year, tm.mon, tm.mday),
        Some(date) => {
            let v: Vec<i64> = date.split(['/', '-']).map(number).collect::<Option<_>>()?;
            match v[..] {
                [y, m, d] => (y, m, d),
                [m, d] => (tm.year, m, d),
                _ => return None,
            }
        }
    };
    let mut fields = time.split(':');
    let hour = number(fields.next()?)?;
    let min = number(fields.next()?)?;
    let sec = fields.next().unwrap_or("0");
    let (sec, fraction) = match sec.find('.') {
        Some(i) => sec.split_at(i),
        None => (sec, ""),
    };
    let sec = number(sec)?;
    let digits = fraction.get(1..).unwrap_or("");
    if fields.next().is_some()
        || !digits.bytes().all(|c| c.is_ascii_digit())
        || !(1..=12).contains(&mon)
        || !(1..=31).contains(&mday)
        || hour > 23
        || min > 59
        || sec > 59
    {
        return None;
    }
    let secs = civil_to_secs(year, mon, mday, hour, min, sec)?;
    Some(secs as f64 * 1000.0 + fraction_ms(fraction.as_bytes()))
}

/// ミリ秒 → (秒の Tm, ミリ秒部分 0〜999)。C の (time_t)(ms / 1000.0) と同じく 0 方向へ切り捨てる
fn split_ms(ts_ms: f64) -> Option<(Tm, i64)> {
    if !ts_ms.is_finite() {
        return None;
    }
    let t = (ts_ms / 1000.0).trunc();
    if !(i64::MIN as f64..=i64::MAX as f64).contains(&t) {
        return None;
    }
    let t = t as i64;
    let ms = ((ts_ms - t as f64 * 1000.0) as i64).clamp(0, 999);
    secs_to_tm(t).map(|tm| (tm, ms))
}

/// "MM/DD HH:MM:SS.mmm"
pub fn format_timestamp_ms(ts_ms: f64) -> String {
    if is_row_ts(ts_ms) {
        return tr!(
            format!("{}行目", ts_to_row(ts_ms)),
            format!("Row {}", ts_to_row(ts_ms))
        );
    }
    match split_ms(ts_ms) {
        Some((tm, ms)) => format!(
            "{:02}/{:02} {:02}:{:02}:{:02}.{:03}",
            tm.mon, tm.mday, tm.hour, tm.min, tm.sec, ms
        ),
        None => "--/--".to_string(),
    }
}

/// "YYYY/MM/DD HH:MM:SS.mmm"（行番号軸なら行番号）を out の末尾に足す
pub fn format_timestamp_full_into(out: &mut Vec<u8>, ts_ms: f64) {
    use std::io::Write as _;
    // Vec への書き込みは失敗しない
    let _ = if is_row_ts(ts_ms) {
        write!(out, "{}", ts_to_row(ts_ms))
    } else {
        match split_ms(ts_ms) {
            Some((tm, ms)) => write!(
                out,
                "{:04}/{:02}/{:02} {:02}:{:02}:{:02}.{:03}",
                tm.year, tm.mon, tm.mday, tm.hour, tm.min, tm.sec, ms
            ),
            None => write!(out, "----/--/-- --:--:--.---"),
        }
    };
}

/// X 軸ラベル用
pub fn format_timestamp_axis(ts_ms: f64, fmt: &str) -> String {
    if is_row_ts(ts_ms) {
        return ts_to_row(ts_ms).to_string();
    }
    match split_ms(ts_ms) {
        Some((tm, msec)) => strftime(fmt, &Tm { msec, ..tm }),
        None => "--/--".to_string(),
    }
}

const WDAY_ABBR: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const WDAY_FULL: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];
const MON_ABBR: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];
const MON_FULL: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// MSVC の strftime 相当（"C" ロケール）。`%#m` のように # を付けると先頭の 0 を省く。
/// `%f` は独自の指定子で、ミリ秒の 3 桁（# を付けても 0 を省かない）
pub fn strftime(fmt: &str, tm: &Tm) -> String {
    let mut out = String::new();
    let mut chars = fmt.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        let mut alt = false;
        if chars.peek() == Some(&'#') {
            alt = true;
            chars.next();
        }
        let Some(spec) = chars.next() else {
            break;
        };
        let num = |v: i64, w: usize| -> String {
            if alt {
                v.to_string()
            } else {
                format!("{v:0w$}")
            }
        };
        let hour12 = if tm.hour % 12 == 0 { 12 } else { tm.hour % 12 };
        let wday = tm.wday.clamp(0, 6) as usize;
        let mon = (tm.mon - 1).clamp(0, 11) as usize;
        match spec {
            'Y' => out.push_str(&tm.year.to_string()),
            'y' => out.push_str(&num(tm.year.rem_euclid(100), 2)),
            'm' => out.push_str(&num(tm.mon, 2)),
            'd' => out.push_str(&num(tm.mday, 2)),
            'H' => out.push_str(&num(tm.hour, 2)),
            'I' => out.push_str(&num(hour12, 2)),
            'M' => out.push_str(&num(tm.min, 2)),
            'S' => out.push_str(&num(tm.sec, 2)),
            'f' => out.push_str(&format!("{:03}", tm.msec)),
            'j' => out.push_str(&num(tm.yday + 1, 3)),
            'w' => out.push_str(&tm.wday.to_string()),
            'p' => out.push_str(if tm.hour < 12 { "AM" } else { "PM" }),
            'a' => out.push_str(WDAY_ABBR[wday]),
            'A' => out.push_str(WDAY_FULL[wday]),
            'b' => out.push_str(MON_ABBR[mon]),
            'B' => out.push_str(MON_FULL[mon]),
            'x' => out.push_str(&format!(
                "{:02}/{:02}/{:02}",
                tm.mon,
                tm.mday,
                tm.year.rem_euclid(100)
            )),
            'X' => out.push_str(&format!("{:02}:{:02}:{:02}", tm.hour, tm.min, tm.sec)),
            'c' => out.push_str(&format!(
                "{:02}/{:02}/{:02} {:02}:{:02}:{:02}",
                tm.mon,
                tm.mday,
                tm.year.rem_euclid(100),
                tm.hour,
                tm.min,
                tm.sec
            )),
            '%' => out.push('%'),
            other => {
                // 未対応の指定子はそのまま出す
                out.push('%');
                if alt {
                    out.push('#');
                }
                out.push(other);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn datetime_round_trip() {
        let ms = parse_datetime_to_ms(b"2026/09/14 12:34:56.789");
        assert_ne!(ms, 0.0);
        let mut out = Vec::new();
        format_timestamp_full_into(&mut out, ms);
        assert_eq!(out, b"2026/09/14 12:34:56.789");
        assert_eq!(format_timestamp_ms(ms), "09/14 12:34:56.789");
        let ms2 = parse_datetime_to_ms(b"2026-09-14 12:34:56.789");
        assert_eq!(ms, ms2);
        // ミリ秒なしも可
        let ms3 = parse_datetime_to_ms(b"2026-09-14 12:34:56");
        assert_eq!(ms - ms3, 789.0);
        // 読めない
        assert_eq!(parse_datetime_to_ms(b"DateTime"), 0.0);
        assert_eq!(parse_datetime_to_ms(b"2026/09/14"), 0.0);
        // 1970 年より前は C の mktime と同じく失敗
        assert_eq!(parse_datetime_to_ms(b"1969/12/31 00:00:00"), 0.0);
    }

    #[test]
    fn month_overflow_like_mktime() {
        // 13 月 → 翌年 1 月
        let a = parse_datetime_to_ms(b"2025/13/01 00:00:00");
        let b = parse_datetime_to_ms(b"2026/01/01 00:00:00");
        assert_eq!(a, b);
    }

    #[test]
    fn strftime_presets() {
        let ms = parse_datetime_to_ms(b"2026/09/04 03:05:07");
        let tm = secs_to_tm((ms / 1000.0) as i64).unwrap();
        assert_eq!(strftime("%#m/%#d %#H:%M:%S", &tm), "9/4 3:05:07");
        assert_eq!(strftime("%Y/%#m/%#d %#H:%M:%S", &tm), "2026/9/4 3:05:07");
        assert_eq!(strftime("%M:%S", &tm), "05:07");
        assert_eq!(strftime("%a %b %j %%", &tm), "Fri Sep 247 %");
    }

    #[test]
    fn millisecond_specifier() {
        let ms = parse_datetime_to_ms(b"2026/09/04 03:05:07.042");
        assert_eq!(format_timestamp_axis(ms, "%#H:%M:%S.%f"), "3:05:07.042");
        // 桁数は常に 3 桁（# を付けても 0 を省かない）
        assert_eq!(format_timestamp_axis(ms, "%S.%#f"), "07.042");
    }

    #[test]
    fn input_time_fills_missing_parts_from_the_base() {
        let at = |s: &str| parse_datetime_to_ms(s.as_bytes());
        let base = at("2026/09/04 03:05:07");
        let get = |s: &str| parse_input_time(s, base);
        assert_eq!(
            get("2026/1/2 3:04:05.5"),
            Some(at("2026/01/02 03:04:05.500"))
        );
        assert_eq!(get("10-11 12:13"), Some(at("2026/10/11 12:13:00")));
        assert_eq!(get("23:00:01"), Some(at("2026/09/04 23:00:01")));
        assert_eq!(get("2025/12/31"), Some(at("2025/12/31 00:00:00")));
        for bad in ["", "abc", "24:00", "13/1 0:0", "1:2:3:4", "1:2 3 4"] {
            assert_eq!(get(bad), None, "{bad}");
        }
        assert_eq!(parse_input_time("12", row_to_ts(1)), Some(row_to_ts(12)));
        assert_eq!(parse_input_time("0", row_to_ts(1)), None);
    }

    #[test]
    fn fraction_digits_are_decimals_of_a_second() {
        let base = parse_datetime_to_ms(b"2026/01/01 00:00:00");
        for (s, ms) in [
            (".5", 500.0),
            (".05", 50.0),
            (".123", 123.0),
            (".123456", 123.456),
        ] {
            let t = parse_datetime_to_ms(format!("2026/01/01 00:00:00{s}").as_bytes());
            assert!((t - base - ms).abs() < 0.001, "{s}: {}", t - base);
        }
    }
}
