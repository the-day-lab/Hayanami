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

/// 3 列以上を、先頭の列（X）の時刻にそろえた表
#[derive(Debug, Clone, Default)]
pub struct MultiResult {
    /// 列ごとの値（どれも同じ長さ。対応する値がない行は NaN）
    pub cols: Vec<Vec<f64>>,
    /// 列ごとの最小・最大（値がなければ 0, 0）
    pub ranges: Vec<(f64, f64)>,
    pub labels: Vec<String>,
    /// 2 列の組ごとの相関係数（求められない組は None）
    pub r: Vec<Vec<Option<f64>>>,
}

/// vars は（データ, 列）。先頭の時刻 [range_min, range_max] の行を対象に、
/// 同じデータなら同じ行、別のデータなら最も近い時刻の行の値をそろえる。
/// 先頭の値が欠損の行は除く
pub fn compute_multi(vars: &[(&LogData, usize)], range_min: f64, range_max: f64) -> MultiResult {
    let mut out = MultiResult {
        cols: vec![Vec::new(); vars.len()],
        labels: vars.iter().map(|&(d, c)| d.names[c].clone()).collect(),
        ..Default::default()
    };
    let Some(&(first, first_col)) = vars.first() else {
        return out;
    };
    for (i, &t) in first.ts.iter().enumerate() {
        if t < range_min || t > range_max || !first.cols[first_col][i].is_finite() {
            continue;
        }
        for (k, &(d, c)) in vars.iter().enumerate() {
            let v = if std::ptr::eq(d, first) {
                d.cols[c][i]
            } else if d.is_row_axis() == first.is_row_axis() {
                d.find_nearest(t).map_or(f64::NAN, |j| d.cols[c][j])
            } else {
                // 日時のデータと行番号のデータは横軸で対応づけられない
                f64::NAN
            };
            out.cols[k].push(if v.is_finite() { v } else { f64::NAN });
        }
    }
    out.ranges = out
        .cols
        .iter()
        .map(|col| {
            col.iter()
                .filter(|v| v.is_finite())
                .fold(None, |m: Option<(f64, f64)>, &v| {
                    Some(m.map_or((v, v), |(a, b)| (a.min(v), b.max(v))))
                })
                .unwrap_or((0.0, 0.0))
        })
        .collect();
    let n = vars.len();
    out.r = vec![vec![None; n]; n];
    for i in 0..n {
        for j in i + 1..n {
            let pairs: Vec<(f64, f64)> = out.cols[i]
                .iter()
                .zip(&out.cols[j])
                .filter(|(a, b)| a.is_finite() && b.is_finite())
                .map(|(&a, &b)| (a, b))
                .collect();
            let r = regression(&pairs).map(|(slope, _, r2)| r2.sqrt().copysign(slope));
            (out.r[i][j], out.r[j][i]) = (r, r);
        }
    }
    out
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
    /// 下限・上限を指定したときに、その外にあった件数
    pub outside: u64,
}

/// 区分の切り方
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BinSpec {
    /// 下限から上限までを、この個数に等分する
    Count(usize),
    /// この幅ごとに区切る
    Width(f64),
}

/// 度数分布の区分を作れない理由
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinError {
    /// 上限が下限以下
    Reversed,
    /// 幅が細かすぎて、区分が HG_BINS_MAX を超える
    TooMany,
}

/// 区分の（下限, 上限, 個数）。(min, max) はデータの値の範囲で、lo・hi は指定があるときだけ。
/// 幅で区切るときの下限は、指定がなければ幅のきりのいい値にそろえ、上限は幅の倍数に広げる
pub fn histogram_bins(
    spec: BinSpec,
    (min, max): (f64, f64),
    lo: Option<f64>,
    hi: Option<f64>,
) -> Result<(f64, f64, usize), BinError> {
    // 0.3 / 0.1 が 2.999… になるような誤差で、区分の数がずれないようにする
    const EPS: f64 = 1e-9;
    let manual = lo.is_some() || hi.is_some();
    match spec {
        BinSpec::Count(n) => {
            let (a, b) = (lo.unwrap_or(min), hi.unwrap_or(max));
            if manual && b <= a {
                return Err(BinError::Reversed);
            }
            Ok((a, b, n.clamp(1, HG_BINS_MAX as usize)))
        }
        BinSpec::Width(w) => {
            let a = lo.unwrap_or_else(|| (min / w + EPS).floor() * w);
            let b = hi.unwrap_or(max);
            if b < a || (hi.is_some() && b <= a) {
                return Err(BinError::Reversed);
            }
            let n = ((b - a) / w - EPS).ceil().max(1.0);
            if n > HG_BINS_MAX as f64 {
                return Err(BinError::TooMany);
            }
            Ok((a, a + n * w, n as usize))
        }
    }
}

/// 度数分布を集計する。range が None ならデータ全域（キャッシュ済みの値を使う）。
/// lo・hi は区分の下限・上限（None はデータに合わせる）
pub fn compute_histogram(
    d: &LogData,
    col: usize,
    spec: BinSpec,
    lo: Option<f64>,
    hi: Option<f64>,
    range: Option<(f64, f64)>,
) -> Result<HistogramResult, BinError> {
    let values = &d.cols[col];
    let in_range = |i: usize| range.is_none_or(|(a, b)| d.ts[i] >= a && d.ts[i] <= b);
    let in_time = || (0..d.count()).filter(|&i| in_range(i)).map(|i| values[i]);
    let data_range = match range {
        None => d.raw_min_max(col),
        Some(_) => compute_raw_min_max(in_time()),
    };
    let (v_min, v_max, bins) = histogram_bins(spec, data_range, lo, hi)?;
    let mut counts = vec![0u64; bins];
    let width = match spec {
        BinSpec::Width(w) => w,
        BinSpec::Count(_) if v_max > v_min => (v_max - v_min) / bins as f64,
        BinSpec::Count(_) => 1.0 / bins as f64,
    };
    let manual = lo.is_some() || hi.is_some();
    let counted = |v: f64| v.is_finite() && (!manual || (v >= v_min && v <= v_max));
    let (mut total, mut outside) = (0, 0);
    for v in in_time().filter(|v| v.is_finite()) {
        if !counted(v) {
            outside += 1;
            continue;
        }
        let b = (((v - v_min) / width + 1e-9) as i64).clamp(0, bins as i64 - 1) as usize;
        counts[b] += 1;
        total += 1;
    }
    // 平均と標準偏差は、数えた値だけで求める
    let (mean, std_dev) = if manual {
        compute_mean_std(in_time().filter(|&v| counted(v)))
    } else if range.is_some() {
        compute_mean_std(in_time())
    } else {
        d.mean_std(col)
    };
    Ok(HistogramResult {
        max_count: counts.iter().copied().max().unwrap_or(0),
        counts,
        v_min,
        v_max,
        total,
        mean,
        std_dev,
        label: d.names[col].clone(),
        outside,
    })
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
    Hamming,
    /// 三角窓
    Triangular,
    Blackman,
    BlackmanHarris,
    FlatTop,
}

impl FftWindow {
    /// 選択肢に並べる順
    pub const ALL: [FftWindow; 7] = [
        FftWindow::Rect,
        FftWindow::Hanning,
        FftWindow::Hamming,
        FftWindow::Triangular,
        FftWindow::Blackman,
        FftWindow::BlackmanHarris,
        FftWindow::FlatTop,
    ];

    /// 区間の i 番目（0〜n-1）にかける重み。nm1 は n - 1
    fn weight(self, i: f64, nm1: f64) -> f64 {
        let t = 2.0 * std::f64::consts::PI * i / nm1;
        match self {
            FftWindow::Rect => 1.0,
            FftWindow::Hanning => 0.5 - 0.5 * t.cos(),
            FftWindow::Hamming => 0.54 - 0.46 * t.cos(),
            FftWindow::Triangular => 1.0 - (2.0 * i / nm1 - 1.0).abs(),
            FftWindow::Blackman => 0.42 - 0.5 * t.cos() + 0.08 * (2.0 * t).cos(),
            FftWindow::BlackmanHarris => {
                0.35875 - 0.48829 * t.cos() + 0.14128 * (2.0 * t).cos() - 0.01168 * (3.0 * t).cos()
            }
            FftWindow::FlatTop => {
                1.0 - 1.93 * t.cos() + 1.29 * (2.0 * t).cos() - 0.388 * (3.0 * t).cos()
                    + 0.032 * (4.0 * t).cos()
            }
        }
    }

    /// 窓で小さくなった振幅を元に戻す倍率（窓の平均の逆数）
    fn amp_scale(self) -> f64 {
        match self {
            FftWindow::Rect | FftWindow::FlatTop => 1.0,
            FftWindow::Hanning | FftWindow::Triangular => 2.0,
            FftWindow::Hamming => 1.0 / 0.54,
            FftWindow::Blackman => 1.0 / 0.42,
            FftWindow::BlackmanHarris => 1.0 / 0.35875,
        }
    }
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
    let nm1 = (n - 1) as f64;
    let mut re: Vec<f64> = interp
        .iter()
        .enumerate()
        .map(|(i, &v)| (v - mean) * window.weight(i as f64, nm1))
        .collect();
    let mut im = vec![0.0; n];
    fft_inplace(&mut re, &mut im);
    let out_n = n / 2;
    let mut freq = Vec::with_capacity(out_n);
    let mut amp = Vec::with_capacity(out_n);
    let mut max_amp = 0.0f64;
    for i in 0..out_n {
        freq.push(i as f64 * fs / n as f64);
        let mag = (re[i] * re[i] + im[i] * im[i]).sqrt() * 2.0 / n as f64 * window.amp_scale();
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

/// スペクトログラム（時間ごとの周波数の強さ）の結果
#[derive(Debug, Clone, Default)]
pub struct SpectrogramResult {
    /// 各区切りの中央の時刻（ts と同じ単位）
    pub times: Vec<f64>,
    /// 1 区切りの周波数の数と、上端の周波数（ナイキスト周波数）
    pub bins: usize,
    pub max_freq: f64,
    /// 強さ（dB。振幅 1 が 0 dB）。区切りごとに bins 個（低い周波数から）
    pub db: Vec<f32>,
    pub db_max: f32,
    pub fs: f64,
    /// 1 区切りの点の数と、区切りをずらす点の数
    pub nfft: usize,
    pub hop: usize,
    pub label: String,
    pub per_row: bool,
}

/// 区切りの数の上限（画面の幅より細かくしても見分けられない）
const SPECTROGRAM_FRAMES: usize = 800;

/// 行 [start, end) の区間を短く区切り、区切りごとに FFT してスペクトログラムを作る。
/// 区切りの長さは区間の点の数から決める（周波数と時間の細かさの釣り合いをとる）。
/// 欠損は直前値で埋め、区切りごとに（窓の重みを付けた）平均を引いてから窓関数をかける
pub fn compute_spectrogram(
    d: &LogData,
    col: usize,
    start: usize,
    end: usize,
    window: FftWindow,
) -> Result<SpectrogramResult, String> {
    let count = end.saturating_sub(start);
    if count < 64 {
        return Err(tr!(
            format!(
                "スペクトログラムにはデータが少なすぎます（対象区間内で{count}件。64件以上必要）"
            ),
            format!("Too little data for a spectrogram ({count} points in the range, 64 needed)")
        ));
    }
    let duration = (d.ts[end - 1] - d.ts[start]) / 1000.0;
    if duration <= 0.0 {
        return Err(tr!("タイムスタンプの範囲が不正です", "Invalid timestamp range").to_string());
    }
    let fs = (count - 1) as f64 / duration;
    // 区切りの長さ：点の数の平方根くらい（32〜2048 の 2 のべき乗）
    let mut nfft = 32usize;
    while nfft * 2 <= 2048 && (nfft * 2) * (nfft * 2) <= count * 4 {
        nfft *= 2;
    }
    let hop = (nfft / 4)
        .max((count - nfft).div_ceil(SPECTROGRAM_FRAMES))
        .max(1);
    let frames = (count - nfft) / hop + 1;
    // 欠損を埋めた値
    let section = &d.cols[col][start..end];
    let mut last = section
        .iter()
        .copied()
        .find(|v| v.is_finite())
        .unwrap_or(0.0);
    let filled: Vec<f64> = section
        .iter()
        .map(|&v| {
            if v.is_finite() {
                last = v;
            }
            last
        })
        .collect();
    let bins = nfft / 2;
    let nm1 = (nfft - 1) as f64;
    let weights: Vec<f64> = (0..nfft).map(|i| window.weight(i as f64, nm1)).collect();
    let scale = 2.0 / nfft as f64 * window.amp_scale();
    let weight_sum: f64 = weights.iter().sum();
    let mut db = Vec::with_capacity(frames * bins);
    let mut times = Vec::with_capacity(frames);
    let mut db_max = f32::NEG_INFINITY;
    let (mut re, mut im) = (vec![0.0; nfft], vec![0.0; nfft]);
    for f in 0..frames {
        let s = f * hop;
        let part = &filled[s..s + nfft];
        // 窓の重みを付けた平均を引く。ただの平均だと窓をかけた後に 0Hz の成分が残り、
        // 0Hz 付近に縞が出る
        let mean = part.iter().zip(&weights).map(|(v, w)| v * w).sum::<f64>() / weight_sum;
        for i in 0..nfft {
            re[i] = (part[i] - mean) * weights[i];
            im[i] = 0.0;
        }
        fft_inplace(&mut re, &mut im);
        for i in 0..bins {
            let mag = (re[i] * re[i] + im[i] * im[i]).sqrt() * scale;
            let v = (20.0 * mag.max(1e-30).log10()) as f32;
            db_max = db_max.max(v);
            db.push(v);
        }
        times.push((d.ts[start + s] + d.ts[start + s + nfft - 1]) / 2.0);
    }
    Ok(SpectrogramResult {
        times,
        bins,
        max_freq: fs / 2.0,
        db,
        db_max,
        fs,
        nfft,
        hop,
        label: d.names[col].clone(),
        per_row: d.is_row_axis(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spectrogram_follows_a_rising_tone() {
        // 1kHz サンプリングで 8 秒。前半は 50Hz、後半は 200Hz
        let n = 8000;
        let ts: Vec<f64> = (0..n).map(f64::from).collect();
        let v: Vec<f64> = (0..n)
            .map(|i| {
                let f = if i < n / 2 { 50.0 } else { 200.0 };
                (2.0 * std::f64::consts::PI * f * f64::from(i) / 1000.0).sin()
            })
            .collect();
        let d = LogData::new("x".into(), ts, vec![v], vec!["v".into()]);
        let r = compute_spectrogram(&d, 0, 0, n as usize, FftWindow::Hanning).unwrap();
        assert!((r.max_freq - 500.0).abs() < 1.0, "{}", r.max_freq);
        assert!(r.times.len() > 10 && r.times.len() <= SPECTROGRAM_FRAMES);
        assert_eq!(r.db.len(), r.times.len() * r.bins);
        // 最初と最後の区切りで、いちばん強い周波数
        let peak = |f: usize| {
            let row = &r.db[f * r.bins..(f + 1) * r.bins];
            let i = (0..r.bins)
                .max_by(|&a, &b| row[a].total_cmp(&row[b]))
                .unwrap();
            i as f64 * r.max_freq / r.bins as f64
        };
        assert!((peak(0) - 50.0).abs() < 10.0, "{}", peak(0));
        assert!((peak(r.times.len() - 1) - 200.0).abs() < 10.0);
        // 振幅 1 の正弦波は 0 dB 近く
        assert!((-3.0..=1.0).contains(&r.db_max), "{}", r.db_max);
        assert!(compute_spectrogram(&d, 0, 0, 10, FftWindow::Rect).is_err());
    }

    #[test]
    fn spectrogram_has_no_stripe_near_zero_hz() {
        // 5Hz から 200Hz へ上がる波（1kHz で 10 秒）。周波数が 120Hz を超えた 6 秒目からは、0Hz 付近に何も出ない
        // （直す前は、どの時刻にも -20dB ほどの縞が出ていた）
        let n = 10_000;
        let ts: Vec<f64> = (0..n).map(f64::from).collect();
        let v: Vec<f64> = (0..n)
            .map(|i| {
                let t = f64::from(i) / 1000.0;
                (2.0 * std::f64::consts::PI * (5.0 * t + 9.75 * t * t)).sin()
            })
            .collect();
        let d = LogData::new("x".into(), ts, vec![v], vec!["v".into()]);
        let r = compute_spectrogram(&d, 0, 0, n as usize, FftWindow::Hanning).unwrap();
        let worst = (0..r.times.len())
            .filter(|&f| r.times[f] > 6000.0)
            .map(|f| r.db[f * r.bins].max(r.db[f * r.bins + 1]))
            .fold(f32::NEG_INFINITY, f32::max);
        assert!(worst < r.db_max - 60.0, "{worst} / {}", r.db_max);
    }

    #[test]
    fn every_window_keeps_the_peak_amplitude_near_one() {
        // 100Hz サンプリングで、ちょうど 10 周期ぶん（区間にぴったり入る）の振幅 1 の正弦波
        let n = 256;
        let ts: Vec<f64> = (0..n).map(|i| i as f64 * 10.0).collect();
        let v: Vec<f64> = (0..n)
            .map(|i| (2.0 * std::f64::consts::PI * 10.0 * i as f64 / n as f64).sin())
            .collect();
        let d = LogData::new("x".into(), ts, vec![v], vec!["v".into()]);
        for w in FftWindow::ALL {
            let r = compute_fft(&d, 0, 0, n, w).unwrap();
            assert!((0.9..=1.1).contains(&r.max_amp), "{w:?}: {}", r.max_amp);
        }
    }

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
        let h = compute_histogram(&d, 0, BinSpec::Count(3), None, None, None).unwrap();
        assert_eq!(h.counts, vec![3, 3, 4]);
        assert_eq!(h.total, 10);
        // 下限・上限を指定すると、外の値は数えない
        let h = compute_histogram(&d, 0, BinSpec::Count(2), Some(2.0), Some(6.0), None).unwrap();
        assert_eq!((h.counts, h.total, h.outside), (vec![2, 3], 5, 5));
        assert_eq!(h.mean, 4.0);
        // 幅で区切ると、下限は幅の倍数にそろい、上限は幅の倍数に広がる
        let h = compute_histogram(&d, 0, BinSpec::Width(4.0), None, None, None).unwrap();
        assert_eq!((h.v_min, h.v_max, h.counts), (0.0, 12.0, vec![4, 4, 2]));
        assert_eq!(
            histogram_bins(BinSpec::Width(0.1), (0.0, 0.3), None, None),
            Ok((0.0, 3.0 * 0.1, 3))
        );
        assert_eq!(
            histogram_bins(BinSpec::Width(0.001), (0.0, 9.0), None, None),
            Err(BinError::TooMany)
        );
        assert_eq!(
            histogram_bins(BinSpec::Count(5), (0.0, 9.0), Some(10.0), None),
            Err(BinError::Reversed)
        );
        assert_eq!(auto_bin_count(1000), 11);
        let s = compute_scatter(&d, 0, &d, 1, true, 0.0, 9000.0);
        assert_eq!(s.points.len(), 10);
        assert!((s.slope - 2.0).abs() < 1e-12);
        assert!((s.intercept - 1.0).abs() < 1e-12);
    }

    #[test]
    fn multi_columns_follow_the_time_of_the_first() {
        let ts: Vec<f64> = (0..4).map(|i| f64::from(i) * 1000.0).collect();
        let d = LogData::new(
            "x".into(),
            ts,
            vec![vec![0.0, 1.0, f64::NAN, 3.0], vec![3.0, 2.0, 1.0, f64::NAN]],
            vec!["a".into(), "b".into()],
        );
        let e = LogData::new(
            "y".into(),
            vec![10.0, 3010.0],
            vec![vec![5.0, 7.0]],
            vec!["c".into()],
        );
        let r = compute_multi(&[(&d, 0), (&d, 1), (&e, 0)], 0.0, 3000.0);
        assert_eq!(r.cols[0], vec![0.0, 1.0, 3.0]);
        assert_eq!(r.cols[2], vec![5.0, 5.0, 7.0]);
        assert!(r.cols[1][2].is_nan());
        assert_eq!(r.ranges, vec![(0.0, 3.0), (2.0, 3.0), (5.0, 7.0)]);
        assert_eq!(r.r[0][1], Some(-1.0));
        assert_eq!(r.r[1][0], r.r[0][1]);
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
