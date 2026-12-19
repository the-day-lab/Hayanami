//! 2 つの波形の時間のずれを、相互相関（ずらしながら形の似かたを比べる）で求める。
//!
//! 両方を同じ間隔の点に取り直し、ずらす量ごとに相関係数を計算して、いちばん大きい所を採る。
//! 長いデータでも時間がかからないよう、粗い間隔で全体を探してから、見つけた付近を細かく探す。

/// 粗く探すときの点の数
const COARSE_POINTS: usize = 4000;
/// 細かく探すときの点の数の上限
const FINE_POINTS: usize = 20000;
/// 粗く探すときに試すずらし量の数の上限（大きな範囲を入れても時間とメモリが膨らまないように）
const MAX_STEPS: f64 = 20000.0;
/// 相関を計算するのに要る、重なった点の数の下限（点の数に対する割合）
const MIN_OVERLAP: f64 = 0.1;

/// ずれを求めた結果
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Lag {
    /// 合わせる側に足すずらし量（ts と同じ単位）
    pub shift: f64,
    /// そのときの相関係数（-1〜1。1 に近いほど形が合っている）
    pub corr: f64,
}

/// target を何だけずらせば reference に重なるかを求める。ずらす量は ±max_shift の範囲で探す。
/// ts は昇順。重なりが足りない・値が一定などで求められなければ None
pub fn estimate_lag(
    ref_ts: &[f64],
    ref_vals: &[f64],
    tgt_ts: &[f64],
    tgt_vals: &[f64],
    max_shift: f64,
) -> Option<Lag> {
    let (r0, r1) = (*ref_ts.first()?, *ref_ts.last()?);
    let (t0, t1) = (*tgt_ts.first()?, *tgt_ts.last()?);
    // NaN も弾く
    if max_shift.is_nan() || max_shift <= 0.0 {
        return None;
    }
    // 重なりうるずらし量より大きく探しても意味がない
    let max_shift = max_shift.min((r1 - t0).abs().max((t1 - r0).abs()));
    if max_shift <= 0.0 {
        return None;
    }
    // 基準の範囲のうち、ずらした相手と重なりうる所だけを使う
    let (a, b) = (r0.max(t0 - max_shift), r1.min(t1 + max_shift));
    if b <= a {
        return None;
    }
    let coarse_dt = (b - a) / COARSE_POINTS as f64;
    let spacing = median_spacing(ref_ts).min(median_spacing(tgt_ts));
    let dt = coarse_dt.max(spacing).max(2.0 * max_shift / MAX_STEPS);
    let (best, corr) = search(
        (ref_ts, ref_vals),
        (tgt_ts, tgt_vals),
        (a, b),
        dt,
        -max_shift,
        max_shift,
    )?;
    // 見つけた付近を細かく探す（すでに元の点の間隔なら、そのまま）
    let fine_dt = spacing.max((b - a) / FINE_POINTS as f64).max(dt / 50.0);
    if fine_dt >= dt {
        return Some(Lag { shift: best, corr });
    }
    let (lo, hi) = (
        (best - 2.0 * dt).max(-max_shift),
        (best + 2.0 * dt).min(max_shift),
    );
    let fine = search(
        (ref_ts, ref_vals),
        (tgt_ts, tgt_vals),
        (a, b),
        fine_dt,
        lo,
        hi,
    );
    Some(match fine {
        Some((shift, c)) if c >= corr - 0.05 => Lag { shift, corr: c },
        _ => Lag { shift: best, corr },
    })
}

/// 間隔 dt の点で、ずらす量 lo〜hi を 1 点ずつ試し、相関がいちばん大きい (ずらす量, 相関) を返す
fn search(
    reference: (&[f64], &[f64]),
    target: (&[f64], &[f64]),
    (a, b): (f64, f64),
    dt: f64,
    lo: f64,
    hi: f64,
) -> Option<(f64, f64)> {
    let n = ((b - a) / dt).floor() as usize + 1;
    let k_lo = (lo / dt).ceil() as i64;
    let k_hi = (hi / dt).floor() as i64;
    if n < 3 || k_hi < k_lo {
        return None;
    }
    let r = resample(reference.0, reference.1, a, dt, n);
    // 合わせる側は、ずらしたときに要る分だけ前後へ広げて取り直す。
    // ずらし量 k 点のとき、基準の i 点目には、合わせる側の i - k 点目（tg では i - k + pad_front）が重なる
    let pad_front = k_hi.max(0) as usize;
    let pad_back = (-k_lo).max(0) as usize;
    let tg = resample(
        target.0,
        target.1,
        a - pad_front as f64 * dt,
        dt,
        n + pad_front + pad_back,
    );
    let min_pairs = ((n as f64 * MIN_OVERLAP) as usize).max(3);
    let mut best: Option<(f64, f64)> = None;
    for k in k_lo..=k_hi {
        // 基準の時刻 t に、合わせる側の時刻 t - shift の値を重ねる
        let start = (pad_front as i64 - k) as usize;
        let Some(c) = pearson(&r, &tg[start..start + n], min_pairs) else {
            continue;
        };
        if best.is_none_or(|(_, bc)| c > bc) {
            best = Some((k as f64 * dt, c));
        }
    }
    best
}

/// 両方に値がある点どうしの相関係数。点が足りない・どちらかが一定なら None
fn pearson(x: &[f64], y: &[f64], min_pairs: usize) -> Option<f64> {
    let (mut n, mut sx, mut sy, mut sxx, mut syy, mut sxy) = (0usize, 0.0, 0.0, 0.0, 0.0, 0.0);
    for (&a, &b) in x.iter().zip(y) {
        if a.is_finite() && b.is_finite() {
            n += 1;
            sx += a;
            sy += b;
            sxx += a * a;
            syy += b * b;
            sxy += a * b;
        }
    }
    if n < min_pairs {
        return None;
    }
    let nf = n as f64;
    let vx = sxx - sx * sx / nf;
    let vy = syy - sy * sy / nf;
    if vx <= 1e-300 || vy <= 1e-300 {
        return None;
    }
    Some((sxy - sx * sy / nf) / (vx * vy).sqrt())
}

/// 隣どうしの時刻の差の中央値（点が 2 つ未満なら無限大）
fn median_spacing(ts: &[f64]) -> f64 {
    let mut d: Vec<f64> = ts
        .windows(2)
        .map(|w| w[1] - w[0])
        .filter(|d| *d > 0.0)
        .collect();
    if d.is_empty() {
        return f64::INFINITY;
    }
    let mid = d.len() / 2;
    *d.select_nth_unstable_by(mid, f64::total_cmp).1
}

/// start から間隔 dt で n 点に取り直す。各点は前後 dt/2 の中の値の平均、
/// 中に点がなければ前後の点から直線で補う。データの外や、値のない所は NaN
fn resample(ts: &[f64], vals: &[f64], start: f64, dt: f64, n: usize) -> Vec<f64> {
    let mut out = Vec::with_capacity(n);
    let mut j = 0; // ts[j] は今の区間の左端以上の最初の点
    for i in 0..n {
        let g = start + i as f64 * dt;
        let (lo, hi) = (g - dt / 2.0, g + dt / 2.0);
        while j < ts.len() && ts[j] < lo {
            j += 1;
        }
        let (mut sum, mut cnt) = (0.0, 0usize);
        let mut k = j;
        while k < ts.len() && ts[k] < hi {
            if vals[k].is_finite() {
                sum += vals[k];
                cnt += 1;
            }
            k += 1;
        }
        let v = if cnt > 0 {
            sum / cnt as f64
        } else if j > 0 && j < ts.len() {
            // 前後の点（ts[j-1] < lo、ts[j] >= hi）から補う
            let (ta, tb) = (ts[j - 1], ts[j]);
            let (va, vb) = (vals[j - 1], vals[j]);
            va + (vb - va) * (g - ta) / (tb - ta)
        } else {
            f64::NAN
        };
        out.push(v);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 形がはっきりした波（周期の違う 2 つの正弦波）
    fn wave(t: f64) -> f64 {
        (t / 700.0).sin() + 0.5 * (t / 2300.0).cos() + if t > 20_000.0 { 1.0 } else { 0.0 }
    }

    #[test]
    fn finds_the_shift_that_lines_up_two_waves() {
        // 基準は 10ms ごと、合わせる側は 1234.5ms 遅れて、25ms ごと（間隔が違っても求まる）
        let ref_ts: Vec<f64> = (0..5000).map(|i| i as f64 * 10.0).collect();
        let ref_vals: Vec<f64> = ref_ts.iter().map(|&t| wave(t)).collect();
        let tgt_ts: Vec<f64> = (0..1800).map(|i| 3000.0 + i as f64 * 25.0).collect();
        let tgt_vals: Vec<f64> = tgt_ts.iter().map(|&t| wave(t - 1234.5)).collect();
        let lag = estimate_lag(&ref_ts, &ref_vals, &tgt_ts, &tgt_vals, 5000.0).unwrap();
        assert!((lag.shift + 1234.5).abs() < 15.0, "{lag:?}");
        assert!(lag.corr > 0.99, "{lag:?}");
    }

    #[test]
    fn huge_search_range_is_capped() {
        // とても大きな範囲を入れても、重なりうる範囲だけを探す（時間もメモリも膨らまない）
        let ref_ts: Vec<f64> = (0..5000).map(|i| i as f64 * 10.0).collect();
        let ref_vals: Vec<f64> = ref_ts.iter().map(|&t| wave(t)).collect();
        let tgt_ts: Vec<f64> = (0..1800).map(|i| 3000.0 + i as f64 * 25.0).collect();
        let tgt_vals: Vec<f64> = tgt_ts.iter().map(|&t| wave(t - 1234.5)).collect();
        let lag = estimate_lag(&ref_ts, &ref_vals, &tgt_ts, &tgt_vals, 1e15).unwrap();
        assert!((lag.shift + 1234.5).abs() < 15.0, "{lag:?}");
    }

    #[test]
    fn flat_or_separate_data_gives_nothing() {
        let ts: Vec<f64> = (0..100).map(f64::from).collect();
        let flat = vec![1.0; 100];
        let wavy: Vec<f64> = ts.iter().map(|&t| wave(t * 100.0)).collect();
        assert_eq!(estimate_lag(&ts, &wavy, &ts, &flat, 10.0), None);
        let far: Vec<f64> = ts.iter().map(|t| t + 1e6).collect();
        assert_eq!(estimate_lag(&ts, &wavy, &far, &wavy, 10.0), None);
        assert_eq!(estimate_lag(&ts, &wavy, &ts, &wavy, 0.0), None);
    }

    #[test]
    fn resample_averages_and_interpolates() {
        let ts = [0.0, 1.0, 2.0, 10.0];
        let v = [0.0, 2.0, 4.0, 20.0];
        let r = resample(&ts, &v, 0.0, 2.0, 7);
        // 0: [-1,1) は 0 だけ、2: [1,3) は 2 と 4、6: 点がないので 4 と 20 の間を補う
        assert_eq!(r[0], 0.0);
        assert_eq!(r[1], 3.0);
        assert_eq!(r[3], 4.0 + 16.0 * 4.0 / 8.0);
        assert!(r[6].is_nan());
    }
}
