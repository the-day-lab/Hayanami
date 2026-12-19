//! 演算列の式（列どうしの計算）。
//!
//! 列は `[列名]` で指定する。使えるのは数値、+ - * / ^、かっこ、
//! 関数 abs・sqrt・log10・ln・exp・diff（1 秒あたりの変化量。行番号のデータは 1 行あたり）・
//! integ（時間積分）・cumsum（累積和）・lpf・hpf・bpf（1 次のローパス・ハイパス・バンドパス）・
//! movrms（移動実効値）・min・max・clamp・
//! fit（多項式の近似）・fitexp・fitlog・fitpow（指数・対数・累乗の近似）。
//! 比較 > < >= <= == !=（成り立てば 1、成り立たなければ 0）・and（&&）・or（||）・not・
//! if(条件, 成り立つとき, 成り立たないとき)

use super::data::LogData;
use super::fit::{FitKind, POLY_MAX, fit};
use crate::tr;

/// 式の入れ子の上限（深すぎる入力でスタックがあふれないようにする）
const MAX_DEPTH: usize = 64;

struct Parser<'a> {
    text: &'a str,
    pos: usize,
    depth: usize,
    data: &'a LogData,
}

/// 式の途中の値。定数は行数ぶんに広げずに持つ
enum Value {
    Constant(f64),
    Rows(Vec<f64>),
}

impl Value {
    fn map(self, f: impl Fn(f64) -> f64) -> Value {
        match self {
            Value::Constant(a) => Value::Constant(f(a)),
            Value::Rows(mut a) => {
                for v in &mut a {
                    *v = f(*v);
                }
                Value::Rows(a)
            }
        }
    }

    fn zip(self, other: Value, f: impl Fn(f64, f64) -> f64) -> Value {
        match (self, other) {
            (a, Value::Constant(b)) => a.map(|a| f(a, b)),
            (Value::Constant(a), b) => b.map(|b| f(a, b)),
            (Value::Rows(mut a), Value::Rows(b)) => {
                for (a, b) in a.iter_mut().zip(b) {
                    *a = f(*a, b);
                }
                Value::Rows(a)
            }
        }
    }

    fn into_rows(self, n: usize) -> Vec<f64> {
        match self {
            Value::Constant(v) => vec![v; n],
            Value::Rows(v) => v,
        }
    }
}

impl<'a> Parser<'a> {
    fn rest(&self) -> &'a str {
        &self.text[self.pos..]
    }

    /// 空白を飛ばして、次の文字が c なら読み進める
    fn eat(&mut self, c: char) -> bool {
        self.pos = self.text.len() - self.rest().trim_start().len();
        let hit = self.rest().starts_with(c);
        if hit {
            self.pos += c.len_utf8();
        }
        hit
    }

    /// 空白を飛ばして、次が語 word（後ろに英数字が続かない）なら読み進める
    fn eat_word(&mut self, word: &str) -> bool {
        self.pos = self.text.len() - self.rest().trim_start().len();
        let hit = self
            .rest()
            .strip_prefix(word)
            .is_some_and(|r| !r.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_'));
        if hit {
            self.pos += word.len();
        }
        hit
    }

    /// 式全体（いちばん弱い結び付きの or から）
    fn expr(&mut self) -> Result<Value, String> {
        let mut v = self.and()?;
        while self.eat_word("or") || self.eat_str("||") {
            v = v.zip(self.and()?, |a, b| logic(a, b, |a, b| a || b));
        }
        Ok(v)
    }

    fn and(&mut self) -> Result<Value, String> {
        let mut v = self.compare()?;
        while self.eat_word("and") || self.eat_str("&&") {
            v = v.zip(self.compare()?, |a, b| logic(a, b, |a, b| a && b));
        }
        Ok(v)
    }

    /// 比較（> < >= <= == !=）。成り立てば 1、成り立たなければ 0、どちらかが値なしなら値なし
    fn compare(&mut self) -> Result<Value, String> {
        let v = self.sum()?;
        // 2 文字の演算子を先に見る
        let op: Option<fn(f64, f64) -> bool> = if self.eat_str(">=") {
            Some(|a, b| a >= b)
        } else if self.eat_str("<=") {
            Some(|a, b| a <= b)
        } else if self.eat_str("==") {
            Some(|a, b| a == b)
        } else if self.eat_str("!=") {
            Some(|a, b| a != b)
        } else if self.eat('>') {
            Some(|a, b| a > b)
        } else if self.eat('<') {
            Some(|a, b| a < b)
        } else {
            None
        };
        let Some(op) = op else {
            return Ok(v);
        };
        let w = self.sum()?;
        Ok(v.zip(w, move |a, b| {
            if a.is_nan() || b.is_nan() {
                f64::NAN
            } else {
                f64::from(u8::from(op(a, b)))
            }
        }))
    }

    /// 空白を飛ばして、次が文字列 t なら読み進める
    fn eat_str(&mut self, t: &str) -> bool {
        self.pos = self.text.len() - self.rest().trim_start().len();
        let hit = self.rest().starts_with(t);
        if hit {
            self.pos += t.len();
        }
        hit
    }

    fn sum(&mut self) -> Result<Value, String> {
        let mut v = self.product()?;
        loop {
            if self.eat('+') {
                v = v.zip(self.product()?, |a, b| a + b);
            } else if self.eat('-') {
                v = v.zip(self.product()?, |a, b| a - b);
            } else {
                return Ok(v);
            }
        }
    }

    fn product(&mut self) -> Result<Value, String> {
        let mut v = self.factor()?;
        loop {
            if self.eat('*') {
                v = v.zip(self.factor()?, |a, b| a * b);
            } else if self.eat('/') {
                v = v.zip(self.factor()?, |a, b| a / b);
            } else {
                return Ok(v);
            }
        }
    }

    fn factor(&mut self) -> Result<Value, String> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(tr!(
                "式の入れ子が深すぎます。",
                "The expression is nested too deeply."
            )
            .into());
        }
        let v = self.factor_inner();
        self.depth -= 1;
        v
    }

    fn factor_inner(&mut self) -> Result<Value, String> {
        if self.eat('-') {
            return Ok(self.factor()?.map(|a| -a));
        }
        if self.eat('+') {
            return self.factor();
        }
        self.power()
    }

    /// べき乗（右から結び付く。-2^2 は -(2^2)、2^-1 も書ける）
    fn power(&mut self) -> Result<Value, String> {
        let base = self.primary()?;
        if self.eat('^') {
            let exponent = self.factor()?;
            return Ok(base.zip(exponent, f64::powf));
        }
        Ok(base)
    }

    fn primary(&mut self) -> Result<Value, String> {
        if self.eat('(') {
            let v = self.expr()?;
            return self.close(v);
        }
        if self.eat('[') {
            return self.column();
        }
        let rest = self.rest();
        let word: usize = rest
            .find(|c: char| !c.is_ascii_alphanumeric())
            .unwrap_or(rest.len());
        let name = &rest[..word];
        if name.starts_with(|c: char| c.is_ascii_alphabetic()) {
            let Some(arity) = arity(name) else {
                return Err(tr!(
                    format!("知らない名前です: {name}（列は [列名] で指定します）"),
                    format!("Unknown name: {name} (write columns as [name])")
                ));
            };
            self.pos += word;
            if !self.eat('(') {
                return Err(tr!(
                    format!("{name} のあとには ( が必要です。"),
                    format!("( is required after {name}.")
                ));
            }
            let mut args = vec![self.expr()?];
            while self.eat(',') {
                args.push(self.expr()?);
            }
            if !self.eat(')') {
                return Err(tr!("かっこが閉じていません。", "A parenthesis is not closed.").into());
            }
            // 近似の関数は、後ろに範囲（始まり, 終わり）を足してもよい
            let ranged = name.starts_with("fit") && args.len() == arity + 2;
            if args.len() != arity && !ranged {
                return Err(if name.starts_with("fit") {
                    tr!(
                        format!(
                            "{name} には値を {arity} つ（範囲付きなら {} つ）渡します。",
                            arity + 2
                        ),
                        format!(
                            "{name} takes {arity} value(s) ({} with a range).",
                            arity + 2
                        )
                    )
                } else {
                    tr!(
                        format!("{name} には値を {arity} つ渡します。"),
                        format!("{name} takes {arity} value(s).")
                    )
                });
            }
            return self.call(name, args);
        }
        self.number()
    }

    /// 関数を計算する（引数の数は確かめてある）
    fn call(&self, name: &str, mut args: Vec<Value>) -> Result<Value, String> {
        if name.starts_with("fit") {
            return self.fit_call(name, args);
        }
        let last = args.pop().unwrap_or(Value::Constant(f64::NAN));
        let nan_or = |a: f64, b: f64, f: fn(f64, f64) -> f64| {
            if a.is_nan() || b.is_nan() {
                f64::NAN
            } else {
                f(a, b)
            }
        };
        Ok(match name {
            "abs" => last.map(f64::abs),
            "sqrt" => last.map(f64::sqrt),
            "log10" => last.map(f64::log10),
            "ln" => last.map(f64::ln),
            "exp" => last.map(f64::exp),
            "diff" => self.diff(last),
            "integ" => self.integ(last),
            "cumsum" => self.cumsum(last),
            "not" => last.map(|a| {
                if a.is_nan() {
                    f64::NAN
                } else {
                    f64::from(u8::from(a == 0.0))
                }
            }),
            "if" => {
                let yes = args.pop().unwrap_or(Value::Constant(f64::NAN));
                let cond = args.pop().unwrap_or(Value::Constant(f64::NAN));
                self.choose(cond, yes, last)
            }
            "min" => args
                .pop()
                .unwrap_or(Value::Constant(f64::NAN))
                .zip(last, |a, b| nan_or(a, b, f64::min)),
            "max" => args
                .pop()
                .unwrap_or(Value::Constant(f64::NAN))
                .zip(last, |a, b| nan_or(a, b, f64::max)),
            "clamp" => {
                let lo = args.pop().unwrap_or(Value::Constant(f64::NAN));
                let x = args.pop().unwrap_or(Value::Constant(f64::NAN));
                x.zip(lo, |a, b| nan_or(a, b, f64::max))
                    .zip(last, |a, b| nan_or(a, b, f64::min))
            }
            "lpf" | "hpf" => {
                let fc = positive(name, 2, last)?;
                let x = args.pop().unwrap_or(Value::Constant(f64::NAN));
                if name == "lpf" {
                    self.lpf(x, fc)
                } else {
                    self.hpf(x, fc)
                }
            }
            "bpf" => {
                let hi = positive(name, 3, last)?;
                let lo = positive(name, 2, args.pop().unwrap_or(Value::Constant(f64::NAN)))?;
                if lo >= hi {
                    return Err(tr!(
                        "bpf は bpf(x, 低い方の Hz, 高い方の Hz) と書きます（低い方 < 高い方）。",
                        "Write bpf as bpf(x, low Hz, high Hz) with low < high."
                    )
                    .into());
                }
                let x = args.pop().unwrap_or(Value::Constant(f64::NAN));
                let band = self.hpf(x, lo);
                self.lpf(band, hi)
            }
            "movrms" => {
                let w = positive(name, 2, last)?;
                self.movrms(args.pop().unwrap_or(Value::Constant(f64::NAN)), w)
            }
            _ => last,
        })
    }

    /// if(条件, 成り立つとき, 成り立たないとき)。条件が値なしの行は値なし
    fn choose(&self, cond: Value, yes: Value, no: Value) -> Value {
        let pick = |c: f64, y: f64, n: f64| {
            if c.is_nan() {
                f64::NAN
            } else if c != 0.0 {
                y
            } else {
                n
            }
        };
        if let (Value::Constant(c), Value::Constant(y), Value::Constant(n)) = (&cond, &yes, &no) {
            return Value::Constant(pick(*c, *y, *n));
        }
        let n = self.data.count();
        let (c, y, no) = (cond.into_rows(n), yes.into_rows(n), no.into_rows(n));
        Value::Rows(
            c.iter()
                .zip(&y)
                .zip(&no)
                .map(|((&c, &y), &n)| pick(c, y, n))
                .collect(),
        )
    }

    fn close(&mut self, v: Value) -> Result<Value, String> {
        if self.eat(')') {
            Ok(v)
        } else {
            Err(tr!("かっこが閉じていません。", "A parenthesis is not closed.").into())
        }
    }

    /// `[` の後ろの列名。列名に ] があってもよいように、実在する名前のうち一番長いものを採る
    fn column(&mut self) -> Result<Value, String> {
        let rest = self.rest();
        let Some((i, name)) = column_at(rest, &self.data.names) else {
            let name = rest.split(']').next().unwrap_or(rest);
            return Err(tr!(
                format!("列が見つかりません: [{name}]"),
                format!("No such column: [{name}]")
            ));
        };
        self.pos += name.len() + 1;
        Ok(Value::Rows(self.data.cols[i].clone()))
    }

    fn number(&mut self) -> Result<Value, String> {
        let rest = self.rest();
        let bytes = rest.as_bytes();
        let mut end = 0;
        while end < bytes.len() {
            let c = bytes[end];
            // 指数の符号（1e-3）も数値の一部
            let sign = matches!(c, b'+' | b'-') && end > 0 && matches!(bytes[end - 1], b'e' | b'E');
            if !(c.is_ascii_digit() || matches!(c, b'.' | b'e' | b'E') || sign) {
                break;
            }
            end += 1;
        }
        let Ok(v) = rest[..end].parse::<f64>() else {
            let near: String = rest.chars().take(10).collect();
            return Err(if near.is_empty() {
                tr!(
                    "式が途中で終わっています。",
                    "The expression ends too early."
                )
                .into()
            } else {
                tr!(
                    format!("読み取れません: {near}"),
                    format!("Cannot read: {near}")
                )
            });
        };
        self.pos += end;
        Ok(Value::Constant(v))
    }

    /// 時間で積分する（台形。時間は秒、行番号のデータは 1 行 1 秒）。最初の値のある行が 0。
    /// 値のない行は値なしにし、前後の値のある行の間はつないで足す
    fn integ(&self, v: Value) -> Value {
        let v = v.into_rows(self.data.count());
        let mut acc = 0.0;
        let mut prev: Option<(f64, f64)> = None;
        Value::Rows(
            v.iter()
                .zip(&self.data.ts)
                .map(|(&v, &t)| {
                    if !v.is_finite() {
                        return f64::NAN;
                    }
                    if let Some((pv, pt)) = prev {
                        acc += (v + pv) / 2.0 * (t - pt) / 1000.0;
                    }
                    prev = Some((v, t));
                    acc
                })
                .collect(),
        )
    }

    /// fit(x, 次数[, 始まり, 終わり])・fitexp/fitlog/fitpow(x[, 始まり, 終わり])
    fn fit_call(&self, name: &str, args: Vec<Value>) -> Result<Value, String> {
        let mut args = args.into_iter();
        let x = args.next().unwrap_or(Value::Constant(f64::NAN));
        // 関数の名前は FitKind::function と同じもの（近似線の窓が作る式と合わせる）
        let named = [FitKind::Exp, FitKind::Log, FitKind::Power]
            .into_iter()
            .find(|k| k.function() == name);
        let kind = match named {
            Some(k) => k,
            None => match args.next() {
                Some(Value::Constant(n))
                    if n.fract() == 0.0 && (1.0..=POLY_MAX as f64).contains(&n) =>
                {
                    FitKind::Poly(n as usize)
                }
                _ => {
                    return Err(tr!(
                        format!("fit の 2 つ目（次数）は 1〜{POLY_MAX} の整数で書きます。"),
                        format!(
                            "The second value of fit (degree) must be a whole number from 1 to {POLY_MAX}."
                        )
                    ));
                }
            },
        };
        let range = match (args.next(), args.next()) {
            (None, _) => None,
            (Some(Value::Constant(a)), Some(Value::Constant(b)))
                if a.is_finite() && b.is_finite() && a < b =>
            {
                Some((a, b))
            }
            _ => {
                return Err(tr!(
                    format!(
                        "{name} の範囲は「始まり, 終わり」（最初の行からの秒）を、始まり < 終わりの数値で書きます。"
                    ),
                    format!(
                        "The range of {name} is \"start, end\" in seconds from the first row, with start < end."
                    )
                ));
            }
        };
        self.fit(x, kind, range)
    }

    /// 近似線の値。x は最初の行からの経過秒（行番号のデータは行）。
    /// 範囲（x の始まりと終わり）があれば、その中の行だけで近似し、外の行は値なしにする
    fn fit(&self, v: Value, kind: FitKind, range: Option<(f64, f64)>) -> Result<Value, String> {
        let mut ys = v.into_rows(self.data.count());
        let t0 = self.data.ts.first().copied().unwrap_or(0.0);
        let xs: Vec<f64> = self.data.ts.iter().map(|t| (t - t0) / 1000.0).collect();
        let inside = |x: f64| range.is_none_or(|(a, b)| (a..=b).contains(&x));
        for (y, &x) in ys.iter_mut().zip(&xs) {
            if !inside(x) {
                *y = f64::NAN;
            }
        }
        let f = fit(&xs, &ys, kind).ok_or_else(|| {
            tr!(
                "近似できません（値のある点が足りないか、指数・対数・累乗で使える正の値がありません）。",
                "Cannot fit (too few points with values, or no positive values for exp/log/power)."
            )
            .to_string()
        })?;
        Ok(Value::Rows(
            xs.iter()
                .map(|&x| if inside(x) { f.eval(x) } else { f64::NAN })
                .collect(),
        ))
    }

    /// 上の行からの合計（値のない行は値なしにし、合計には足さない）
    fn cumsum(&self, v: Value) -> Value {
        let mut acc = 0.0;
        let rows = v.into_rows(self.data.count());
        Value::Rows(
            rows.iter()
                .map(|&v| {
                    if !v.is_finite() {
                        return f64::NAN;
                    }
                    acc += v;
                    acc
                })
                .collect(),
        )
    }

    /// 1 次のローパス（遮断周波数 fc Hz。間隔は時刻から取る。行番号のデータは 1 行 1 秒）
    fn lpf(&self, v: Value, fc: f64) -> Value {
        let rc = 1.0 / (2.0 * std::f64::consts::PI * fc);
        let rows = v.into_rows(self.data.count());
        let mut state: Option<(f64, f64)> = None;
        Value::Rows(
            rows.iter()
                .zip(&self.data.ts)
                .map(|(&x, &t)| {
                    if !x.is_finite() {
                        return f64::NAN;
                    }
                    let y = match state {
                        Some((y, pt)) => {
                            let dt = ((t - pt) / 1000.0).max(0.0);
                            y + dt / (rc + dt) * (x - y)
                        }
                        None => x,
                    };
                    state = Some((y, t));
                    y
                })
                .collect(),
        )
    }

    /// 1 次のハイパス（元の値からローパスを引く）。最初の値のある行は 0
    fn hpf(&self, v: Value, fc: f64) -> Value {
        let rows = v.into_rows(self.data.count());
        let Value::Rows(low) = self.lpf(Value::Rows(rows.clone()), fc) else {
            unreachable!()
        };
        Value::Rows(rows.iter().zip(&low).map(|(x, l)| x - l).collect())
    }

    /// 直前 w 秒（その行を含む。行番号のデータは行）の実効値。値のない行は値なしにし、窓の計算にも入れない
    fn movrms(&self, v: Value, w: f64) -> Value {
        let rows = v.into_rows(self.data.count());
        let ts = &self.data.ts;
        let width = w * 1000.0;
        let (mut start, mut sum, mut n) = (0usize, 0.0, 0usize);
        let mut out = Vec::with_capacity(rows.len());
        for (i, (&x, &t)) in rows.iter().zip(ts).enumerate() {
            if x.is_finite() {
                sum += x * x;
                n += 1;
            }
            // 窓から外れた古い行を引く
            while start < i && ts[start] <= t - width {
                if rows[start].is_finite() {
                    sum -= rows[start] * rows[start];
                    n -= 1;
                }
                start += 1;
            }
            out.push(if x.is_finite() && n > 0 {
                (sum.max(0.0) / n as f64).sqrt()
            } else {
                f64::NAN
            });
        }
        Value::Rows(out)
    }

    /// 前の値がある行との変化量を、時間（秒）で割る。行番号のデータは 1 行が 1 秒ぶんなので行あたりになる
    fn diff(&self, v: Value) -> Value {
        let v = v.into_rows(self.data.count());
        let ts = &self.data.ts;
        let mut prev: Option<(f64, f64)> = None;
        Value::Rows(
            v.iter()
                .zip(ts)
                .map(|(&v, &t)| {
                    if !v.is_finite() {
                        return f64::NAN;
                    }
                    let d = prev.map_or(f64::NAN, |(pv, pt)| (v - pv) * 1000.0 / (t - pt));
                    prev = Some((v, t));
                    d
                })
                .collect(),
        )
    }
}

/// 関数の名前と、渡す値の数
fn arity(name: &str) -> Option<usize> {
    Some(match name {
        "abs" | "sqrt" | "log10" | "ln" | "exp" | "diff" | "integ" | "cumsum" | "not"
        | "fitexp" | "fitlog" | "fitpow" => 1,
        "min" | "max" | "lpf" | "hpf" | "movrms" | "fit" => 2,
        "clamp" | "if" | "bpf" => 3,
        _ => return None,
    })
}

/// 関数 name の at 番目の値が、0 より大きい数値の定数ならその値
fn positive(name: &str, at: usize, v: Value) -> Result<f64, String> {
    match v {
        Value::Constant(x) if x > 0.0 && x.is_finite() => Ok(x),
        _ => Err(tr!(
            format!("{name} の {at} つ目は 0 より大きい数値で書きます。"),
            format!("The value #{at} of {name} must be a number greater than 0.")
        )),
    }
}

/// and・or の値（0 でなければ真）。どちらかが値なしなら値なし
fn logic(a: f64, b: f64, f: fn(bool, bool) -> bool) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else {
        f64::from(u8::from(f(a != 0.0, b != 0.0)))
    }
}

/// `[` のすぐ後ろの文字列 rest が、どの列名と `]` で始まるか（名前に `]` を含む列もあるので、いちばん長い名前）
fn column_at<'n>(rest: &str, names: &'n [String]) -> Option<(usize, &'n str)> {
    names
        .iter()
        .enumerate()
        .filter(|(_, n)| {
            rest.strip_prefix(n.as_str())
                .is_some_and(|r| r.starts_with(']'))
        })
        .max_by_key(|(_, n)| n.len())
        .map(|(i, n)| (i, n.as_str()))
}

/// 式の中の列 [old] を [new] に書き換える。列名は計算のときと同じく names から長い順に読むので、
/// 別の列名の一部（[temp [old]] の中の [old] など）は書き換えない
pub fn rename_column(expr: &str, names: &[String], old: &str, new: &str) -> String {
    let mut out = String::with_capacity(expr.len());
    let mut rest = expr;
    while let Some(open) = rest.find('[') {
        out.push_str(&rest[..=open]);
        rest = &rest[open + 1..];
        if let Some((_, name)) = column_at(rest, names) {
            out.push_str(if name == old { new } else { name });
            rest = &rest[name.len()..];
        }
    }
    out.push_str(rest);
    out
}

/// 式を data の全部の行で計算する。数にならない行（0 で割るなど）は値なし（NaN）
pub fn evaluate(data: &LogData, expr: &str) -> Result<Vec<f64>, String> {
    let mut p = Parser {
        text: expr,
        pos: 0,
        depth: 0,
        data,
    };
    let v = p.expr()?;
    let rest = p.rest().trim();
    if !rest.is_empty() {
        let near: String = rest.chars().take(10).collect();
        return Err(tr!(
            format!("読み取れません: {near}"),
            format!("Cannot read: {near}")
        ));
    }
    let mut out = v.into_rows(data.count());
    for v in &mut out {
        if !v.is_finite() {
            *v = f64::NAN;
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data() -> LogData {
        LogData::new(
            "a".into(),
            vec![0.0, 500.0, 1000.0],
            vec![vec![1.0, 2.0, 4.0], vec![2.0, 0.0, f64::NAN]],
            vec!["v".into(), "temp [C]".into()],
        )
    }

    fn eval(s: &str) -> Vec<f64> {
        evaluate(&data(), s).unwrap()
    }

    #[test]
    fn comparisons_and_conditions() {
        // v = 1, 2, 4
        assert_eq!(eval("[v] > 1"), vec![0.0, 1.0, 1.0]);
        assert_eq!(eval("[v] >= 2 and [v] < 4"), vec![0.0, 1.0, 0.0]);
        assert_eq!(eval("[v] == 1 or [v] == 4"), vec![1.0, 0.0, 1.0]);
        assert_eq!(eval("[v] != 2 && [v] <= 2"), vec![1.0, 0.0, 0.0]);
        assert_eq!(eval("not([v] > 1)"), vec![1.0, 0.0, 0.0]);
        assert_eq!(eval("if([v] > 1, [v] * 10, 0)"), vec![0.0, 20.0, 40.0]);
        // 比較は足し算より弱く結び付く
        assert_eq!(eval("[v] + 1 > 2"), vec![0.0, 1.0, 1.0]);
        // 値なしの行は値なし（temp [C] の 3 行目）
        let t = eval("if([temp [C]] > 1, 1, 2)");
        assert_eq!(&t[..2], &[1.0, 2.0]);
        assert!(t[2].is_nan());
        assert!(evaluate(&data(), "[v] > ").is_err());
        assert!(evaluate(&data(), "if([v] > 1, 2)").is_err());
    }

    #[test]
    fn rename_only_whole_columns() {
        let names: Vec<String> = ["C", "temp [C]", "v"].map(String::from).into();
        assert_eq!(
            rename_column("[temp [C]] * 2 + [C] - [C]", &names, "C", "D"),
            "[temp [C]] * 2 + [D] - [D]"
        );
        // 知らない列はそのまま
        assert_eq!(rename_column("[x] + [v", &names, "v", "w"), "[x] + [v");
    }

    #[test]
    fn fit_functions() {
        // x は 0, 0.5, 1 秒。直線は y = 3x + 0.8333…、2 次は 3 点をそのまま通る
        let line = eval("fit([v], 1)");
        for (a, b) in line.iter().zip([5.0 / 6.0, 14.0 / 6.0, 23.0 / 6.0]) {
            assert!((a - b).abs() < 1e-9, "{line:?}");
        }
        let quad = eval("fit([v], 2)");
        for (a, b) in quad.iter().zip([1.0, 2.0, 4.0]) {
            assert!((a - b).abs() < 1e-9, "{quad:?}");
        }
        let e = eval("fitexp([v])");
        assert!((e[2] / e[1] - e[1] / e[0]).abs() < 1e-9);
        // 対数・累乗は最初の行（x = 0）が値なし
        assert!(eval("fitlog([v])")[0].is_nan());
        assert!(eval("fitpow([v])")[1].is_finite());
        // 範囲付き：0〜0.5 秒の 2 点だけで直線を引き、範囲の外は値なし
        let part = eval("fit([v], 1, 0, 0.5)");
        assert!((part[0] - 1.0).abs() < 1e-9 && (part[1] - 2.0).abs() < 1e-9);
        assert!(part[2].is_nan());
        assert!(eval("fitexp([v], 0.5, 1)")[0].is_nan());
        for bad in [
            "fit([v], 7)",
            "fit([v], 1.5)",
            "fit([v], [v])",
            "fit([v])",
            "fit([v], 1, 0)",
            "fit([v], 1, 1, 0)",
            "fit([v], 1, 0, [v])",
            "fitexp([v], 1)",
        ] {
            assert!(evaluate(&data(), bad).is_err(), "{bad}");
        }
        // 値が 1 つしかない列は近似できない
        assert!(evaluate(&data(), "fit([temp [C]], 2)").is_err());
    }

    #[test]
    fn arithmetic_and_functions() {
        assert_eq!(eval("[v]*10 + 1"), [11.0, 21.0, 41.0]);
        assert_eq!(eval("-(2 - [v]) * 1.5e1"), [-15.0, 0.0, 30.0]);
        assert_eq!(eval("abs(-[v]) + sqrt(4)"), [3.0, 4.0, 6.0]);
        assert_eq!(eval("2"), [2.0, 2.0, 2.0]);
        // 列名の中の [ ] も読める。0 で割った行と、値のない行は値なし
        let v = eval("[v] / [temp [C]]");
        assert_eq!(v[0], 0.5);
        assert!(v[1].is_nan() && v[2].is_nan());
        // 1 秒あたりの変化量（間隔は 0.5 秒）
        let d = eval("diff([v])");
        assert!(d[0].is_nan());
        assert_eq!(&d[1..], [2.0, 4.0]);
    }

    #[test]
    fn power_and_functions_with_several_values() {
        assert_eq!(eval("[v]^2"), [1.0, 4.0, 16.0]);
        assert_eq!(eval("-2^2"), [-4.0; 3]);
        assert_eq!(eval("2^3^2"), [512.0; 3]);
        assert_eq!(eval("2^-1"), [0.5; 3]);
        assert_eq!(eval("sqrt([v]^2 + 3^2)")[2], 5.0);
        assert_eq!(eval("min([v], 2)"), [1.0, 2.0, 2.0]);
        assert_eq!(eval("max([v], 2)"), [2.0, 2.0, 4.0]);
        assert_eq!(eval("clamp([v], 1.5, 3)"), [1.5, 2.0, 3.0]);
        // 値のない行は値なしのまま
        assert!(eval("max([temp [C]], 1)")[2].is_nan());
    }

    #[test]
    fn integral_sum_and_low_pass() {
        // 0.5 秒ごとに 1, 2, 4：台形で 0, 0.75, 2.25
        assert_eq!(eval("integ([v])"), [0.0, 0.75, 2.25]);
        assert_eq!(eval("cumsum([v])"), [1.0, 3.0, 7.0]);
        // 値のない行は合計に足さない
        let c = eval("cumsum([temp [C]])");
        assert_eq!(&c[..2], [2.0, 2.0]);
        assert!(c[2].is_nan());
        // ローパス：最初は同じ値、あとは元の値へ近づく（越えない）
        let y = eval("lpf([v], 0.5)");
        assert_eq!(y[0], 1.0);
        assert!(y[1] > 1.0 && y[1] < 2.0 && y[2] > y[1] && y[2] < 4.0);
        // 遮断周波数がとても高ければ、ほぼ元の値
        let y = eval("lpf([v], 1e6)");
        assert!((y[2] - 4.0).abs() < 1e-3);
        // ハイパス = 元の値 − ローパス（最初は 0）
        let (h, l) = (eval("hpf([v], 0.5)"), eval("lpf([v], 0.5)"));
        assert_eq!(h[0], 0.0);
        for ((h, l), x) in h.iter().zip(&l).zip([1.0, 2.0, 4.0]) {
            assert!((h + l - x).abs() < 1e-12);
        }
        assert_eq!(eval("bpf([v], 0.1, 10)")[0], 0.0);
    }

    #[test]
    fn moving_rms() {
        // 0.5 秒ごとに 1, 2, 4。窓 0.6 秒なら自分と 1 つ前、窓 0.1 秒なら自分だけ
        let r = eval("movrms([v], 0.6)");
        assert_eq!(r[0], 1.0);
        assert!((r[1] - (2.5f64).sqrt()).abs() < 1e-12);
        assert!((r[2] - (10.0f64).sqrt()).abs() < 1e-12);
        assert_eq!(eval("movrms([v], 0.1)"), [1.0, 2.0, 4.0]);
        // 値のない行は値なし
        assert!(eval("movrms([temp [C]], 10)")[2].is_nan());
    }

    #[test]
    fn mistakes_are_reported() {
        for bad in [
            "",
            "[x]",
            "v",
            "([v]",
            "[v] [v]",
            "1 +",
            "foo(1)",
            "diff 1",
            "min(1)",
            "abs(1, 2)",
            "lpf([v], [v])",
            "lpf([v], 0)",
            "hpf([v], -1)",
            "bpf([v], 10, 1)",
            "bpf([v], 1)",
            "movrms([v], 0)",
            "clamp(1, 2",
            "2^",
        ] {
            assert!(evaluate(&data(), bad).is_err(), "{bad}");
        }
        let deep = "(".repeat(10_000);
        assert!(evaluate(&data(), &deep).is_err());
    }
}
