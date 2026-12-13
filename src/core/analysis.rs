//! 散布図・ヒストグラム・FFT の集計

use super::data::{LogData, compute_mean_std, compute_raw_min_max};
use crate::tr;

// ------------------------------------------------------------
// 散布図
// ------------------------------------------------------------

/// 散布図の集計結果
#[derive(Debug, Clone, Default)]
pub struct ScatterResult {
    pub points: Vec<(f64, f64)>,
    pub x_min: f64,
    pub x_max: f64,
    pub y_min: f64,
    pub y_max: f64,
    pub has_regression: bool,
    pub slope: f64,
    pub intercept: f64,
    pub r_squared: f64,
    pub x_label: String,
    pub y_label: String,
}

/// 最小二乗法の近似直線と決定係数
pub fn regression(points: &[(f64, f64)]) -> Option<(f64, f64, f64)> {
    if points.len() < 2 {
        return None;
    }
    let n = points.len() as f64;
    let (sx, sy) = points
        .iter()
        .fold((0.0, 0.0), |(a, b), p| (a + p.0, b + p.1));
    let (mx, my) = (sx / n, sy / n);
    let (mut sxy, mut sxx, mut syy) = (0.0, 0.0, 0.0);
    for &(x, y) in points {
        let (dx, dy) = (x - mx, y - my);
        sxy += dx * dy;
        sxx += dx * dx;
        syy += dy * dy;
    }
    if sxx <= 0.0 || syy <= 0.0 {
        return None;
    }
    let slope = sxy / sxx;
    let intercept = my - slope * mx;
    let r = sxy / (sxx * syy).sqrt();
    Some((slope, intercept, r * r))
}

/// X 軸ソースの時刻 [range_min, range_max] の範囲で XY の組を作る。
/// 同じソースなら同じ行、別ソースなら X の各時刻に最も近い Y の行を組にする。
/// 欠損値（NaN）は、最小・最大や近似直線が壊れるため除外する
pub fn compute_scatter(
    dx: &LogData,
    x_col: usize,
    dy: &LogData,
    y_col: usize,
    same_source: bool,
    range_min: f64,
    range_max: f64,
) -> ScatterResult {
    let mut r = ScatterResult {
        x_label: dx.names[x_col].clone(),
        y_label: dy.names[y_col].clone(),
        ..Default::default()
    };
    // 日時のデータと行番号のデータは横軸で対応づけられない
    let comparable = same_source || dx.is_row_axis() == dy.is_row_axis();
    for (i, &t) in dx.ts.iter().enumerate().filter(|_| comparable) {
        if t < range_min || t > range_max {
            continue;
        }
        let xv = dx.cols[x_col][i];
        let yv = if same_source {
            dx.cols[y_col][i]
        } else {
            match dy.find_nearest(t) {
                Some(j) => dy.cols[y_col][j],
                None => continue,
            }
        };
        if !xv.is_finite() || !yv.is_finite() {
            continue;
        }
        r.points.push((xv, yv));
    }
    if let Some(&(x0, y0)) = r.points.first() {
        let (mut x_min, mut x_max, mut y_min, mut y_max) = (x0, x0, y0, y0);
        for &(x, y) in &r.points[1..] {
            x_min = x_min.min(x);
            x_max = x_max.max(x);
            y_min = y_min.min(y);
            y_max = y_max.max(y);
        }
        (r.x_min, r.x_max, r.y_min, r.y_max) = (x_min, x_max, y_min, y_max);
        if let Some((s, b, r2)) = regression(&r.points) {
            r.has_regression = true;
            r.slope = s;
            r.intercept = b;
            r.r_squared = r2;
        }
    }
    r
}

// ------------------------------------------------------------
// ヒストグラム
// ------------------------------------------------------------

pub const HG_BINS_MIN: i64 = 1;
pub const HG_BINS_MAX: i64 = 500;
pub const HG_BINS_DEFAULT: usize = 10;

/// スタージェスの公式によるビン数
pub fn auto_bin_count(record_count: usize) -> usize {
    if record_count <= 1 {
        return HG_BINS_DEFAULT;
    }
    let k = ((record_count as f64).log2() + 1.0).ceil() as i64;
    k.clamp(HG_BINS_MIN, HG_BINS_MAX) as usize
}

/// ヒストグラムの集計結果
#[derive(Debug, Clone, Default)]
pub struct HistogramResult {
    pub counts: Vec<u64>,
    pub v_min: f64,
    pub v_max: f64,
    pub max_count: u64,
    pub total: u64,
    pub mean: f64,
    pub std_dev: f64,
    pub label: String,
}

/// 度数分布を集計する。range が None ならデータ全域（キャッシュ済みの値を使う）
pub fn compute_histogram(
    d: &LogData,
    col: usize,
    bins: usize,
    range: Option<(f64, f64)>,
) -> HistogramResult {
    let bins = bins.max(1);
    let values = &d.cols[col];
    let in_range = |i: usize| range.is_none_or(|(lo, hi)| d.ts[i] >= lo && d.ts[i] <= hi);
    let ((v_min, v_max), (mean, std_dev)) = match range {
        None => (d.raw_min_max(col), d.mean_std(col)),
        Some(_) => {
            let it = (0..d.count()).filter(|&i| in_range(i)).map(|i| values[i]);
            (compute_raw_min_max(it.clone()), compute_mean_std(it))
        }
    };
    let mut counts = vec![0u64; bins];
    let mut span = v_max - v_min;
    if span <= 0.0 {
        span = 1.0;
    }
    let mut total = 0;
    for (i, &v) in values.iter().enumerate() {
        if !in_range(i) || !v.is_finite() {
            continue;
        }
        let b = (((v - v_min) / span * bins as f64) as i64).clamp(0, bins as i64 - 1) as usize;
        counts[b] += 1;
        total += 1;
    }
    HistogramResult {
        max_count: counts.iter().copied().max().unwrap_or(0),
        counts,
        v_min,
        v_max,
        total,
        mean,
        std_dev,
        label: d.names[col].clone(),
    }
}

// ------------------------------------------------------------
// FFT
// ------------------------------------------------------------

/// 窓関数
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FftWindow {
    #[default]
    Rect,
    Hanning,
    FlatTop,
}

/// FFT の結果
#[derive(Debug, Clone, Default)]
pub struct FftResult {
    pub freq: Vec<f64>,
    pub amp: Vec<f64>,
    pub max_amp: f64,
    pub fs: f64,
    pub n: usize,
    pub label: String,
    /// 行番号軸のデータ（周波数の単位は「回/行」）
    pub per_row: bool,
}

/// Cooley-Tukey 基数 2 の in-place FFT
pub fn fft_inplace(re: &mut [f64], im: &mut [f64]) {
    let n = re.len();
    let mut j = 0usize;
    for i in 0..n.saturating_sub(1) {
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
        let mut k = n / 2;
        while k <= j {
            j -= k;
            k /= 2;
        }
        j += k;
    }
    let mut step = 1;
    while step < n {
        let theta = -std::f64::consts::PI / step as f64;
        let wtemp = (0.5 * theta).sin();
        let wpr = -2.0 * wtemp * wtemp;
        let wpi = theta.sin();
        let (mut wr, mut wi) = (1.0f64, 0.0f64);
        for m in 0..step {
            let mut i = m;
            while i < n {
                let jj = i + step;
                let tr = wr * re[jj] - wi * im[jj];
                let ti = wr * im[jj] + wi * re[jj];
                re[jj] = re[i] - tr;
                im[jj] = im[i] - ti;
                re[i] += tr;
                im[i] += ti;
                i += 2 * step;
            }
            let wt = wr;
            wr += wr * wpr - wi * wpi;
            wi += wi * wpr + wt * wpi;
        }
        step *= 2;
    }
}

/// 行 [start, end) の区間を FFT する。
/// N は件数以下の最大の 2 のべき乗（ゼロ詰めなし）。欠損は直前値で埋め、平均を引いてから窓関数をかける
pub fn compute_fft(
    d: &LogData,
    col: usize,
    start: usize,
    end: usize,
    window: FftWindow,
) -> Result<FftResult, String> {
    let count = end.saturating_sub(start);
    if count < 4 {
        return Err(tr!(
            format!("FFT分析にはデータが少なすぎます（対象区間内で{count}件）"),
            format!("Too little data for FFT analysis ({count} points in the range)")
        ));
    }
    let mut n = 1usize;
    while n * 2 <= count {
        n *= 2;
    }
    let duration = (d.ts[start + n - 1] - d.ts[start]) / 1000.0;
    if duration <= 0.0 {
        return Err(tr!("タイムスタンプの範囲が不正です", "Invalid timestamp range").to_string());
    }
    let fs = (n - 1) as f64 / duration;
    let mut interp = Vec::with_capacity(n);
    let section = &d.cols[col][start..start + n];
    // 先頭の欠損には直前の値がないため、区間で最初の値を使う（0 にすると段差ができる）
    let first = section.iter().copied().find(|v| v.is_finite());
    let (mut mean, mut last) = (0.0, first.unwrap_or(0.0));
    for &value in section {
        let mut v = value;
        if !v.is_finite() {
            v = last;
        } else {
            last = v;
        }
        interp.push(v);
        mean += v;
    }
    mean /= n as f64;
    let pi = std::f64::consts::PI;
    let nm1 = (n - 1) as f64;
    let mut re: Vec<f64> = interp
        .iter()
        .enumerate()
        .map(|(i, &v)| {
            let x = i as f64;
            let w = match window {
                FftWindow::Rect => 1.0,
                FftWindow::Hanning => 0.5 - 0.5 * (2.0 * pi * x / nm1).cos(),
                FftWindow::FlatTop => {
                    1.0 - 1.93 * (2.0 * pi * x / nm1).cos() + 1.29 * (4.0 * pi * x / nm1).cos()
                        - 0.388 * (6.0 * pi * x / nm1).cos()
                        + 0.032 * (8.0 * pi * x / nm1).cos()
                }
            };
            (v - mean) * w
        })
        .collect();
    let mut im = vec![0.0; n];
    fft_inplace(&mut re, &mut im);
    let out_n = n / 2;
    let mut freq = Vec::with_capacity(out_n);
    let mut amp = Vec::with_capacity(out_n);
    let mut max_amp = 0.0f64;
    for i in 0..out_n {
        freq.push(i as f64 * fs / n as f64);
        let mut mag = (re[i] * re[i] + im[i] * im[i]).sqrt() * 2.0 / n as f64;
        if window == FftWindow::Hanning {
            mag *= 2.0;
        }
        amp.push(mag);
        if mag > max_amp {
            max_amp = mag;
        }
    }
    Ok(FftResult {
        freq,
        amp,
        max_amp,
        fs,
        n,
        label: d.names[col].clone(),
        per_row: d.is_row_axis(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fft_finds_sine_peak() {
        // 100Hz サンプリングで 10Hz の正弦波
        let n = 256;
        let ts: Vec<f64> = (0..n).map(|i| i as f64 * 10.0).collect();
        let v: Vec<f64> = (0..n)
            .map(|i| (2.0 * std::f64::consts::PI * 10.0 * i as f64 / 100.0).sin())
            .collect();
        let d = LogData::new("x".into(), ts, vec![v], vec!["v".into()]);
        let r = compute_fft(&d, 0, 0, n, FftWindow::Rect).unwrap();
        assert_eq!(r.n, 256);
        let (peak, _) = r
            .amp
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .unwrap();
        assert!((r.freq[peak] - 10.0).abs() < 0.5, "{}", r.freq[peak]);
        assert!(compute_fft(&d, 0, 0, 3, FftWindow::Rect).is_err());
    }

    #[test]
    fn histogram_and_scatter() {
        let ts: Vec<f64> = (0..10).map(|i| f64::from(i) * 1000.0).collect();
        let x: Vec<f64> = (0..10).map(f64::from).collect();
        let y: Vec<f64> = (0..10).map(|i| f64::from(i) * 2.0 + 1.0).collect();
        let d = LogData::new("x".into(), ts, vec![x, y], vec!["x".into(), "y".into()]);
        let h = compute_histogram(&d, 0, 3, None);
        assert_eq!(h.counts, vec![3, 3, 4]);
        assert_eq!(h.total, 10);
        assert_eq!(auto_bin_count(1000), 11);
        let s = compute_scatter(&d, 0, &d, 1, true, 0.0, 9000.0);
        assert_eq!(s.points.len(), 10);
        assert!((s.slope - 2.0).abs() < 1e-12);
        assert!((s.intercept - 1.0).abs() < 1e-12);
    }

    #[test]
    fn leading_gap_does_not_add_a_step_to_fft() {
        let ts: Vec<f64> = (0..64).map(|i| f64::from(i) * 10.0).collect();
        let v: Vec<f64> = (0..64)
            .map(|i| if i < 5 { f64::NAN } else { 1000.0 })
            .collect();
        let d = LogData::new("x".into(), ts, vec![v], vec!["v".into()]);
        let r = compute_fft(&d, 0, 0, 64, FftWindow::Rect).unwrap();
        assert!(r.max_amp < 1e-6, "{}", r.max_amp);
    }
}
