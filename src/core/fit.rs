//! 近似線（最小二乗法）。グラフの近似線と、演算列の fit・fitexp・fitlog・fitpow で使う。
//!
//! x は呼び出し側が決める（グラフ・演算列とも「範囲の始まりからの経過秒」。行番号のデータは行）。
//! 指数・対数・累乗は、対数をとって直線で近似する（Excel の近似曲線と同じ考え方）。

use super::numfmt::{fmt_f, fmt_g};
use crate::tr;

/// 多項式の次数の上限（これより高いと、データの端で線が暴れやすい）
pub const POLY_MAX: usize = 6;

/// 近似の種類
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FitKind {
    /// 多項式（1 次は直線）
    Poly(usize),
    /// y = a·e^(bx)（y が 0 以下の点は使わない）
    Exp,
    /// y = a + b·ln(x)（x が 0 以下の点は使わない）
    Log,
    /// y = a·x^b（x・y が 0 以下の点は使わない）
    Power,
}

impl FitKind {
    /// 演算列の式で使う関数の名前（fit は次数も書く）
    pub fn function(self) -> &'static str {
        match self {
            FitKind::Poly(_) => "fit",
            FitKind::Exp => "fitexp",
            FitKind::Log => "fitlog",
            FitKind::Power => "fitpow",
        }
    }

    /// 画面に出す名前
    pub fn label(self) -> String {
        match self {
            FitKind::Poly(1) => tr!("直線", "Linear").into(),
            FitKind::Poly(n) => tr!(format!("{n} 次の多項式"), format!("Polynomial ({n})")),
            FitKind::Exp => tr!("指数", "Exponential").into(),
            FitKind::Log => tr!("対数", "Logarithmic").into(),
            FitKind::Power => tr!("累乗", "Power").into(),
        }
    }
}

/// 近似の結果
#[derive(Debug, Clone, PartialEq)]
pub struct Fit {
    pub kind: FitKind,
    /// 多項式は t = (x - center) / scale の係数（低い次から。x のままだと桁が大きく崩れるため）。
    /// 指数・対数・累乗は [a, b]
    coef: Vec<f64>,
    center: f64,
    scale: f64,
    /// 決定係数（元の y で計算する）
    pub r2: f64,
    /// 使った点の数と、値なし・0 以下などで使わなかった点の数
    pub used: usize,
    pub skipped: usize,
}

impl Fit {
    /// x での近似の値（計算できない x は NaN）
    pub fn eval(&self, x: f64) -> f64 {
        let (a, b) = (self.coef[0], self.coef.get(1).copied().unwrap_or(0.0));
        match self.kind {
            FitKind::Poly(_) => {
                let t = (x - self.center) / self.scale;
                self.coef.iter().rev().fold(0.0, |acc, &c| acc * t + c)
            }
            FitKind::Exp => a * (b * x).exp(),
            FitKind::Log if x > 0.0 => a + b * x.ln(),
            FitKind::Power if x > 0.0 => a * x.powf(b),
            _ => f64::NAN,
        }
    }

    /// 多項式を x の係数（低い次から）に直す。式を見せるためだけに使う
    fn x_coefs(&self) -> Vec<f64> {
        let (m, s) = (self.center, self.scale);
        let mut out = vec![0.0; self.coef.len()];
        for (k, &c) in self.coef.iter().enumerate() {
            // c·((x - m)/s)^k を二項展開する
            let mut binom = 1.0;
            for (j, o) in out.iter_mut().enumerate().take(k + 1) {
                *o += c * binom * (-m / s).powi((k - j) as i32) / s.powi(j as i32);
                binom = binom * (k - j) as f64 / (j + 1) as f64;
            }
        }
        out
    }

    /// 式（例：y = 0.12x^2 - 3.4x + 61）
    pub fn equation(&self) -> String {
        let num = |v: f64| fmt_g(v, 4);
        // 2 つ目からの項は符号を間に出す
        let join = |terms: &[(f64, String)]| {
            let mut s = String::from("y =");
            for (i, (c, t)) in terms.iter().enumerate() {
                let body = format!("{}{t}", num(c.abs()));
                match (i, *c < 0.0) {
                    (0, true) => s += &format!(" -{body}"),
                    (0, false) => s += &format!(" {body}"),
                    (_, true) => s += &format!(" - {body}"),
                    (_, false) => s += &format!(" + {body}"),
                }
            }
            s
        };
        let (a, b) = (self.coef[0], self.coef.get(1).copied().unwrap_or(0.0));
        match self.kind {
            FitKind::Poly(_) => {
                let c = self.x_coefs();
                let terms: Vec<(f64, String)> = (0..c.len())
                    .rev()
                    .filter(|&k| c[k] != 0.0 || k == 0)
                    .map(|k| {
                        let t = match k {
                            0 => String::new(),
                            1 => "x".into(),
                            _ => format!("x^{k}"),
                        };
                        (c[k], t)
                    })
                    .collect();
                join(&terms)
            }
            FitKind::Exp => format!("y = {} * exp({}x)", num(a), num(b)),
            FitKind::Log => join(&[(a, String::new()), (b, "ln(x)".into())]),
            FitKind::Power => format!("y = {} * x^{}", num(a), num(b)),
        }
    }

    /// 決定係数の文言（計算できないときは -）
    pub fn r2_text(&self) -> String {
        if self.r2.is_finite() {
            fmt_f(self.r2, 4)
        } else {
            "-".into()
        }
    }
}

/// xs・ys の組を kind で近似する。点が足りない・計算できないときは None
pub fn fit(xs: &[f64], ys: &[f64], kind: FitKind) -> Option<Fit> {
    let finite: Vec<(f64, f64)> = xs
        .iter()
        .zip(ys)
        .filter(|(x, y)| x.is_finite() && y.is_finite())
        .map(|(&x, &y)| (x, y))
        .collect();
    let usable = |&(x, y): &(f64, f64)| match kind {
        FitKind::Poly(_) => true,
        FitKind::Exp => y > 0.0,
        FitKind::Log => x > 0.0,
        FitKind::Power => x > 0.0 && y > 0.0,
    };
    let pts: Vec<(f64, f64)> = finite.iter().copied().filter(usable).collect();
    let skipped = xs.len() - pts.len();
    let mut out = match kind {
        FitKind::Poly(n) => {
            let n = n.clamp(1, POLY_MAX);
            let (coef, center, scale) = poly(&pts, n)?;
            Fit {
                kind: FitKind::Poly(n),
                coef,
                center,
                scale,
                r2: f64::NAN,
                used: pts.len(),
                skipped,
            }
        }
        _ => {
            // 対数をとった組を直線で近似し、元の形の a・b に戻す
            let tr: Vec<(f64, f64)> = pts
                .iter()
                .map(|&(x, y)| match kind {
                    FitKind::Exp => (x, y.ln()),
                    FitKind::Log => (x.ln(), y),
                    _ => (x.ln(), y.ln()),
                })
                .collect();
            let (c, m, s) = poly(&tr, 1)?;
            let (b, alpha) = (c[1] / s, c[0] - c[1] * m / s);
            let a = if kind == FitKind::Log {
                alpha
            } else {
                alpha.exp()
            };
            Fit {
                kind,
                coef: vec![a, b],
                center: 0.0,
                scale: 1.0,
                r2: f64::NAN,
                used: pts.len(),
                skipped,
            }
        }
    };
    // 決定係数は元の y で計算する
    let mean = pts.iter().map(|p| p.1).sum::<f64>() / pts.len() as f64;
    let (mut res, mut tot) = (0.0, 0.0);
    for &(x, y) in &pts {
        res += (y - out.eval(x)).powi(2);
        tot += (y - mean).powi(2);
    }
    out.r2 = if tot > 0.0 {
        1.0 - res / tot
    } else if res == 0.0 {
        1.0
    } else {
        f64::NAN
    };
    out.coef.iter().all(|c| c.is_finite()).then_some(out)
}

/// n 次の多項式の係数（t = (x - center) / scale で、低い次から）と center・scale
fn poly(pts: &[(f64, f64)], n: usize) -> Option<(Vec<f64>, f64, f64)> {
    if pts.len() <= n {
        return None;
    }
    let center = pts.iter().map(|p| p.0).sum::<f64>() / pts.len() as f64;
    let scale = pts.iter().map(|p| (p.0 - center).abs()).fold(0.0, f64::max);
    if scale <= 0.0 {
        return None;
    }
    // 正規方程式 A·c = b（A は t の 0〜2n 乗の和、b は y·t^i の和）
    let m = n + 1;
    let mut pow_sum = vec![0.0; 2 * n + 1];
    let mut b = vec![0.0; m];
    for &(x, y) in pts {
        let t = (x - center) / scale;
        let mut p = 1.0;
        for (k, s) in pow_sum.iter_mut().enumerate() {
            *s += p;
            if k < m {
                b[k] += y * p;
            }
            p *= t;
        }
    }
    let mut a: Vec<Vec<f64>> = (0..m)
        .map(|i| (0..m).map(|j| pow_sum[i + j]).collect())
        .collect();
    // 部分ピボット付きのガウスの消去法
    for col in 0..m {
        let pivot = (col..m).max_by(|&i, &j| a[i][col].abs().total_cmp(&a[j][col].abs()))?;
        if a[pivot][col].abs() < 1e-12 * pts.len() as f64 {
            return None;
        }
        a.swap(col, pivot);
        b.swap(col, pivot);
        for row in col + 1..m {
            let f = a[row][col] / a[col][col];
            for k in col..m {
                a[row][k] -= f * a[col][k];
            }
            b[row] -= f * b[col];
        }
    }
    let mut c = vec![0.0; m];
    for row in (0..m).rev() {
        let s: f64 = (row + 1..m).map(|k| a[row][k] * c[k]).sum();
        c[row] = (b[row] - s) / a[row][row];
    }
    Some((c, center, scale))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn xs(n: usize) -> Vec<f64> {
        (0..n).map(|i| i as f64 * 0.5).collect()
    }

    #[test]
    fn polynomial_recovers_its_coefficients() {
        let x = xs(200);
        let y: Vec<f64> = x.iter().map(|&x| 0.12 * x * x - 3.4 * x + 61.0).collect();
        let f = fit(&x, &y, FitKind::Poly(2)).unwrap();
        let c = f.x_coefs();
        assert!(
            (c[0] - 61.0).abs() < 1e-6 && (c[1] + 3.4).abs() < 1e-8 && (c[2] - 0.12).abs() < 1e-9
        );
        assert!((f.r2 - 1.0).abs() < 1e-12);
        assert_eq!(f.equation(), "y = 0.12x^2 - 3.4x + 61");
        assert!((f.eval(10.0) - (12.0 - 34.0 + 61.0)).abs() < 1e-9);
        // 時刻が大きくても（1 日ぶんの秒）崩れない
        let x: Vec<f64> = (0..1000).map(|i| 86_000.0 + f64::from(i)).collect();
        let y: Vec<f64> = x.iter().map(|&x| 2.0 * x - 5.0).collect();
        let f = fit(&x, &y, FitKind::Poly(6)).unwrap();
        assert!(
            (f.eval(86_500.0) - 172_995.0).abs() < 1e-4,
            "{}",
            f.eval(86_500.0)
        );
    }

    #[test]
    fn line_matches_regression_and_skips_missing_values() {
        let x = vec![0.0, 1.0, 2.0, 3.0, 4.0];
        let y = vec![1.0, 3.2, f64::NAN, 6.8, 9.1];
        let f = fit(&x, &y, FitKind::Poly(1)).unwrap();
        let pts: Vec<(f64, f64)> = vec![(0.0, 1.0), (1.0, 3.2), (3.0, 6.8), (4.0, 9.1)];
        let (s, b, r2) = super::super::analysis::regression(&pts).unwrap();
        assert!((f.eval(2.0) - (s * 2.0 + b)).abs() < 1e-9);
        assert!((f.r2 - r2).abs() < 1e-9);
        assert_eq!((f.used, f.skipped), (4, 1));
        assert!(fit(&[1.0], &[2.0], FitKind::Poly(1)).is_none());
        assert!(fit(&[1.0, 1.0, 1.0], &[2.0, 3.0, 4.0], FitKind::Poly(1)).is_none());
    }

    #[test]
    fn exponential_log_and_power_fits() {
        let x = xs(100);
        let exp: Vec<f64> = x.iter().map(|&x| 2.0 * (0.3 * x).exp()).collect();
        let f = fit(&x, &exp, FitKind::Exp).unwrap();
        assert!((f.eval(5.0) - 2.0 * 1.5f64.exp()).abs() < 1e-6);
        assert_eq!(f.equation(), "y = 2 * exp(0.3x)");
        // 対数・累乗は x = 0 の点を使わない
        let log: Vec<f64> = x.iter().map(|&x| 4.0 - 1.5 * x.ln()).collect();
        let f = fit(&x, &log, FitKind::Log).unwrap();
        assert_eq!(f.skipped, 1);
        assert_eq!(f.equation(), "y = 4 - 1.5ln(x)");
        assert!(f.eval(0.0).is_nan());
        let pow: Vec<f64> = x.iter().map(|&x| 3.0 * x.powf(1.7)).collect();
        let f = fit(&x, &pow, FitKind::Power).unwrap();
        assert!((f.eval(8.0) - 3.0 * 8f64.powf(1.7)).abs() < 1e-6);
        assert!((f.r2 - 1.0).abs() < 1e-9);
        // 全部が 0 以下だと指数は計算できない
        assert!(fit(&x, &vec![-1.0; 100], FitKind::Exp).is_none());
    }
}
