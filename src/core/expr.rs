//! 演算列の式（列どうしの計算）。
//!
//! 列は `[列名]` で指定する。使えるのは数値、+ - * /、かっこ、
//! 関数 abs・sqrt・log10・ln・exp・diff（1 秒あたりの変化量。行番号のデータは 1 行あたり）

use super::data::LogData;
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
        if self.eat('(') {
            let v = self.sum()?;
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
            let f: fn(f64) -> f64 = match name {
                "abs" => f64::abs,
                "sqrt" => f64::sqrt,
                "log10" => f64::log10,
                "ln" => f64::ln,
                "exp" => f64::exp,
                "diff" => |v| v,
                _ => {
                    return Err(tr!(
                        format!("知らない名前です: {name}（列は [列名] で指定します）"),
                        format!("Unknown name: {name} (write columns as [name])")
                    ));
                }
            };
            self.pos += word;
            if !self.eat('(') {
                return Err(tr!(
                    format!("{name} のあとには ( が必要です。"),
                    format!("( is required after {name}.")
                ));
            }
            let v = self.sum()?;
            let v = self.close(v)?;
            return Ok(if name == "diff" {
                self.diff(v)
            } else {
                v.map(f)
            });
        }
        self.number()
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
        let found = self
            .data
            .names
            .iter()
            .enumerate()
            .filter(|(_, n)| {
                rest.strip_prefix(n.as_str())
                    .is_some_and(|r| r.starts_with(']'))
            })
            .max_by_key(|(_, n)| n.len());
        let Some((i, name)) = found else {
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

/// 式を data の全部の行で計算する。数にならない行（0 で割るなど）は値なし（NaN）
pub fn evaluate(data: &LogData, expr: &str) -> Result<Vec<f64>, String> {
    let mut p = Parser {
        text: expr,
        pos: 0,
        depth: 0,
        data,
    };
    let v = p.sum()?;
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
    fn mistakes_are_reported() {
        for bad in ["", "[x]", "v", "([v]", "[v] [v]", "1 +", "foo(1)", "diff 1"] {
            assert!(evaluate(&data(), bad).is_err(), "{bad}");
        }
        let deep = "(".repeat(10_000);
        assert!(evaluate(&data(), &deep).is_err());
    }
}
