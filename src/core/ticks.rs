//! 目盛りを「きりのいい値」の位置に置く

use super::time::{civil_from_days, days_from_civil, is_row_ts, row_to_ts};

const SEC: f64 = 1000.0;
const MIN: f64 = 60.0 * SEC;
const HOUR: f64 = 60.0 * MIN;
const DAY: f64 = 24.0 * HOUR;

/// 時刻の目盛りに使う間隔（ミリ秒）。これより広いときは月・年の区切りにする
#[rustfmt::skip]
const TIME_STEPS: [f64; 32] = [
    1.0, 2.0, 5.0, 10.0, 20.0, 50.0, 100.0, 200.0, 500.0,
    SEC, 2.0 * SEC, 5.0 * SEC, 10.0 * SEC, 15.0 * SEC, 20.0 * SEC, 30.0 * SEC,
    MIN, 2.0 * MIN, 5.0 * MIN, 10.0 * MIN, 15.0 * MIN, 20.0 * MIN, 30.0 * MIN,
    HOUR, 2.0 * HOUR, 3.0 * HOUR, 6.0 * HOUR, 12.0 * HOUR,
    DAY, 2.0 * DAY, 5.0 * DAY, 10.0 * DAY,
];

/// `raw` 以上で最も小さい 1・2・5 × 10^n
pub fn nice_step(raw: f64) -> f64 {
    let mag = 10f64.powf(raw.log10().floor());
    [1.0, 2.0, 5.0]
        .into_iter()
        .map(|k| k * mag)
        .find(|&s| s >= raw * (1.0 - 1e-9))
        .unwrap_or(10.0 * mag)
}

/// `[lo, hi]` の中にある `step` の倍数。`step` は幅を区切る間隔なので、数は区切りの数までになる
fn multiples(lo: f64, hi: f64, step: f64) -> Vec<f64> {
    let first = (lo / step - 1e-9).ceil();
    let n = (hi / step + 1e-9).floor() - first;
    // + 0.0 は -0 を 0 にする
    (0..)
        .map(f64::from)
        .take_while(|&i| i <= n)
        .map(|i| (first + i) * step + 0.0)
        .collect()
}

/// 目盛りの（軸上の位置 0〜1, 値）。`nice`（きりのいい値）が 2 つ以上あればその位置に置き、
/// それ以外は `divs` 等分する。戻り値の 2 つ目は、きりのいい値に置いたか
pub fn place_ticks(nice: Vec<f64>, lo: f64, hi: f64, divs: i32) -> (Vec<(f64, f64)>, bool) {
    if nice.len() >= 2 {
        let at = nice
            .into_iter()
            .map(|v| (((v - lo) / (hi - lo)).clamp(0.0, 1.0), v))
            .collect();
        return (at, true);
    }
    let at = (0..=divs)
        .filter(|_| divs > 0)
        .map(|i| f64::from(i) / f64::from(divs))
        .map(|f| (f, lo + (hi - lo) * f))
        .collect();
    (at, false)
}

/// `[lo, hi]` の中のきりのいい値。区切りが `max_divs` を超えない間隔（`min_step` 以上）にする
pub fn nice_ticks(lo: f64, hi: f64, max_divs: i32, min_step: f64) -> Vec<f64> {
    let span = hi - lo;
    if !(span > 0.0 && span.is_finite()) || max_divs < 1 {
        return Vec::new();
    }
    let step = nice_step(span / f64::from(max_divs)).max(min_step);
    multiples(lo, hi, step)
}

/// 時刻軸のきりのいい値（10 秒ごと・5 分ごと・毎正時・月初など）。行番号軸はきりのいい行にする
pub fn time_ticks(t_min: f64, t_max: f64, max_divs: i32, min_step: f64) -> Vec<f64> {
    let span = t_max - t_min;
    if !(span > 0.0 && span.is_finite()) || max_divs < 1 {
        return Vec::new();
    }
    if is_row_ts(t_min) {
        let base = row_to_ts(0);
        let row = |t: f64| (t - base) / SEC;
        return nice_ticks(row(t_min), row(t_max), max_divs, 1.0)
            .into_iter()
            .map(|r| base + r * SEC)
            .collect();
    }
    let raw = (span / f64::from(max_divs)).max(min_step);
    match TIME_STEPS.iter().find(|&&s| s >= raw) {
        Some(&step) => multiples(t_min, t_max, step),
        None => month_ticks(t_min, t_max, raw),
    }
}

/// 月初の 0 時に置く（間隔は 1・2・3・6 か月か、1・2・5… 年）
fn month_ticks(t_min: f64, t_max: f64, raw: f64) -> Vec<f64> {
    let months = [1, 2, 3, 6]
        .into_iter()
        .find(|&m| f64::from(m) * 30.0 * DAY >= raw)
        .map_or_else(
            || 12 * nice_step(raw / (365.0 * DAY)).max(1.0) as i64,
            i64::from,
        );
    let (year, mon, _) = civil_from_days((t_min / DAY).floor() as i64);
    let mut index = (year * 12 + mon - 1).div_euclid(months) * months;
    let mut out = Vec::new();
    loop {
        let day = days_from_civil(index.div_euclid(12), index.rem_euclid(12) + 1, 1);
        let t = day as f64 * DAY;
        if t > t_max || out.len() >= 1000 {
            return out;
        }
        if t >= t_min {
            out.push(t);
        }
        index += months;
    }
}

/// 対数軸の目盛り線の位置（0〜1）。10 の累乗を使い、少なければ 2・5 倍も足す。
/// それでも 2 本に満たない狭い範囲は、max_lines + 1 等分にする。lo と hi は 0 < lo < hi
pub fn log_fracs(lo: f64, hi: f64, max_lines: i32) -> Vec<f64> {
    let (a, b) = (lo.log10(), hi.log10());
    let max = max_lines.max(2) as usize;
    let inside = |v: &f64| *v >= lo * (1.0 - 1e-9) && *v <= hi * (1.0 + 1e-9);
    let decades: Vec<f64> = (a.floor() as i32..=b.floor() as i32)
        .map(|k| 10f64.powi(k))
        .filter(inside)
        .collect();
    let values: Vec<f64> = if decades.len() >= 3 {
        let step = decades.len().div_ceil(max);
        decades.into_iter().step_by(step).collect()
    } else {
        (a.floor() as i32..=b.floor() as i32)
            .flat_map(|k| [1.0, 2.0, 5.0].map(|m| m * 10f64.powi(k)))
            .filter(inside)
            .collect()
    };
    if values.len() < 2 || values.len() > max * 3 {
        return (0..=max).map(|i| i as f64 / max as f64).collect();
    }
    values
        .into_iter()
        .map(|v| ((v.log10() - a) / (b - a)).clamp(0.0, 1.0))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::time::{format_timestamp_ms, parse_datetime_to_ms};

    fn times(a: &str, b: &str, max_divs: i32) -> Vec<String> {
        let (a, b) = (
            parse_datetime_to_ms(a.as_bytes()),
            parse_datetime_to_ms(b.as_bytes()),
        );
        time_ticks(a, b, max_divs, 1.0)
            .into_iter()
            .map(format_timestamp_ms)
            .collect()
    }

    #[test]
    fn values_are_multiples_of_1_2_5() {
        assert_eq!(
            nice_ticks(89.0, 111.6, 5, 0.0),
            [90.0, 95.0, 100.0, 105.0, 110.0]
        );
        // 端がきりのいい値なら端にも置く。-0 は作らない
        let t = nice_ticks(-1.0, 1.0, 4, 0.0);
        assert_eq!(t, [-1.0, -0.5, 0.0, 0.5, 1.0]);
        assert!(t[2].is_sign_positive());
        // 件数の軸は 1 より細かくしない
        assert_eq!(nice_ticks(0.0, 3.0, 10, 1.0), [0.0, 1.0, 2.0, 3.0]);
        // 幅がなければ空
        assert!(nice_ticks(1.0, 1.0, 5, 0.0).is_empty());
    }

    #[test]
    fn times_fall_on_clock_boundaries() {
        assert_eq!(
            times("2026/09/14 11:50:04", "2026/09/14 14:00:15", 5),
            [
                "09/14 12:00:00.000",
                "09/14 12:30:00.000",
                "09/14 13:00:00.000",
                "09/14 13:30:00.000",
                "09/14 14:00:00.000"
            ]
        );
        assert_eq!(
            times("2026/01/15 00:00:00", "2026/04/15 00:00:00", 4),
            [
                "02/01 00:00:00.000",
                "03/01 00:00:00.000",
                "04/01 00:00:00.000"
            ]
        );
    }

    #[test]
    fn row_axis_uses_round_row_numbers() {
        let t: Vec<String> = time_ticks(row_to_ts(1), row_to_ts(1000), 5, 1000.0)
            .into_iter()
            .map(format_timestamp_ms)
            .collect();
        assert_eq!(t, ["200行目", "400行目", "600行目", "800行目", "1000行目"]);
    }

    #[test]
    fn log_lines_sit_on_powers_of_ten() {
        let near = |a: &[f64], b: &[f64]| {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-9)
        };
        assert!(near(
            &log_fracs(1.0, 1000.0, 5),
            &[0.0, 1.0 / 3.0, 2.0 / 3.0, 1.0]
        ));
        // 1 桁の範囲は 1・2・5・10
        assert_eq!(log_fracs(1.0, 10.0, 5).len(), 4);
        // ごく狭い範囲は等分
        assert!(near(&log_fracs(3.0, 3.3, 2), &[0.0, 0.5, 1.0]));
    }
}
