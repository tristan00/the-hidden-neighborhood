//! A value in a part table: a number, or an expression over the drawn object's own measures (its
//! height `h`, width `w`, depth `d`, and any number among its attributes): `"h - 0.2"`,
//! `"floor(w / 0.12)"`, `"max(d, 0.3)"`. Operators + - * / and parentheses; functions floor, min,
//! max.

use serde::{Deserialize, Deserializer};

#[derive(Clone, Debug, PartialEq)]
enum Expr {
    Num(f64),
    W,
    D,
    H,
    I,
    Var(Box<str>),
    Neg(Box<Expr>),
    Add(Box<Expr>, Box<Expr>),
    Sub(Box<Expr>, Box<Expr>),
    Mul(Box<Expr>, Box<Expr>),
    Div(Box<Expr>, Box<Expr>),
    Floor(Box<Expr>),
    Min(Box<Expr>, Box<Expr>),
    Max(Box<Expr>, Box<Expr>),
    Err(String),
}

impl Expr {
    #[inline]
    fn eval(&self, w: Option<f64>, d: Option<f64>, h: Option<f64>, i: Option<f64>, var: &dyn Fn(&str) -> Option<f64>) -> Result<f64, String> {
        match self {
            Expr::Num(x) => Ok(*x),
            Expr::W => w.or_else(|| var("w")).ok_or_else(|| "unknown measure w".into()),
            Expr::D => d.or_else(|| var("d")).ok_or_else(|| "unknown measure d".into()),
            Expr::H => h.or_else(|| var("h")).ok_or_else(|| "unknown measure h".into()),
            Expr::I => i.or_else(|| var("i")).ok_or_else(|| "unknown measure i".into()),
            Expr::Var(name) => var(name).ok_or_else(|| format!("unknown measure {name}")),
            Expr::Neg(a) => Ok(-a.eval(w, d, h, i, var)?),
            Expr::Add(a, b) => Ok(a.eval(w, d, h, i, var)? + b.eval(w, d, h, i, var)?),
            Expr::Sub(a, b) => Ok(a.eval(w, d, h, i, var)? - b.eval(w, d, h, i, var)?),
            Expr::Mul(a, b) => Ok(a.eval(w, d, h, i, var)? * b.eval(w, d, h, i, var)?),
            Expr::Div(a, b) => Ok(a.eval(w, d, h, i, var)? / b.eval(w, d, h, i, var)?),
            Expr::Floor(a) => Ok(a.eval(w, d, h, i, var)?.floor()),
            Expr::Min(a, b) => Ok(a.eval(w, d, h, i, var)?.min(b.eval(w, d, h, i, var)?)),
            Expr::Max(a, b) => Ok(a.eval(w, d, h, i, var)?.max(b.eval(w, d, h, i, var)?)),
            Expr::Err(e) => Err(e.clone()),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Inner {
    N(f64),
    Compiled(Expr),
}

#[derive(Clone, Debug, PartialEq)]
pub struct V(Inner);

#[derive(Deserialize)]
#[serde(untagged)]
enum RawV {
    N(f64),
    E(String),
}

impl<'de> Deserialize<'de> for V {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        match RawV::deserialize(deserializer)? {
            RawV::N(x) => Ok(V(Inner::N(x))),
            RawV::E(s) => Ok(V::parse(&s)),
        }
    }
}

impl Default for V {
    fn default() -> V {
        V(Inner::N(0.0))
    }
}

impl V {
    fn parse(s: &str) -> V {
        let mut p = Parser { s: s.as_bytes(), i: 0 };
        match p.sum() {
            Ok(expr) => {
                p.space();
                if p.i < p.s.len() {
                    V(Inner::Compiled(Expr::Err(format!("{s:?}: unexpected {:?}", &s[p.i..]))))
                } else if let Expr::Num(x) = expr {
                    V(Inner::N(x))
                } else {
                    V(Inner::Compiled(expr))
                }
            }
            Err(e) => V(Inner::Compiled(Expr::Err(e))),
        }
    }

    /// the value for an object whose measures `var` gives
    pub fn of(&self, var: &dyn Fn(&str) -> Option<f64>) -> Result<f64, String> {
        match &self.0 {
            Inner::N(x) => Ok(*x),
            Inner::Compiled(e) => e.eval(None, None, None, None, var),
        }
    }

    /// fast evaluation with pre-resolved `w`, `d`, `h`, and optional repeat index `i`
    #[inline]
    pub fn eval_fast(&self, w: f64, d: f64, h: f64, i: Option<f64>, var: &dyn Fn(&str) -> Option<f64>) -> Result<f64, String> {
        match &self.0 {
            Inner::N(x) => Ok(*x),
            Inner::Compiled(e) => e.eval(Some(w), Some(d), Some(h), i, var),
        }
    }
}

struct Parser<'a> {
    s: &'a [u8],
    i: usize,
}

impl Parser<'_> {
    fn space(&mut self) {
        while self.i < self.s.len() && self.s[self.i].is_ascii_whitespace() {
            self.i += 1;
        }
    }

    fn eat(&mut self, c: u8) -> bool {
        self.space();
        if self.s.get(self.i) == Some(&c) {
            self.i += 1;
            return true;
        }
        false
    }

    fn sum(&mut self) -> Result<Expr, String> {
        let mut v = self.product()?;
        loop {
            if self.eat(b'+') {
                let r = self.product()?;
                v = match (v, r) {
                    (Expr::Num(a), Expr::Num(b)) => Expr::Num(a + b),
                    (a, b) => Expr::Add(Box::new(a), Box::new(b)),
                };
            } else if self.eat(b'-') {
                let r = self.product()?;
                v = match (v, r) {
                    (Expr::Num(a), Expr::Num(b)) => Expr::Num(a - b),
                    (a, b) => Expr::Sub(Box::new(a), Box::new(b)),
                };
            } else {
                return Ok(v);
            }
        }
    }

    fn product(&mut self) -> Result<Expr, String> {
        let mut v = self.unary()?;
        loop {
            if self.eat(b'*') {
                let r = self.unary()?;
                v = match (v, r) {
                    (Expr::Num(a), Expr::Num(b)) => Expr::Num(a * b),
                    (a, b) => Expr::Mul(Box::new(a), Box::new(b)),
                };
            } else if self.eat(b'/') {
                let r = self.unary()?;
                v = match (v, r) {
                    (Expr::Num(a), Expr::Num(b)) => Expr::Num(a / b),
                    (a, b) => Expr::Div(Box::new(a), Box::new(b)),
                };
            } else {
                return Ok(v);
            }
        }
    }

    fn unary(&mut self) -> Result<Expr, String> {
        if self.eat(b'-') {
            return match self.unary()? {
                Expr::Num(x) => Ok(Expr::Num(-x)),
                e => Ok(Expr::Neg(Box::new(e))),
            };
        }
        if self.eat(b'(') {
            let v = self.sum()?;
            return if self.eat(b')') { Ok(v) } else { Err("missing )".into()) };
        }
        self.space();
        let start = self.i;
        let num = |c: u8| c.is_ascii_digit() || c == b'.';
        if self.s.get(self.i).is_some_and(|c| num(*c)) {
            while self.s.get(self.i).is_some_and(|c| num(*c) || *c == b'e') {
                self.i += 1;
            }
            let t = std::str::from_utf8(&self.s[start..self.i]).unwrap_or("");
            return t.parse().map(Expr::Num).map_err(|_| format!("bad number {t:?}"));
        }
        while self.s.get(self.i).is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_') {
            self.i += 1;
        }
        let name = std::str::from_utf8(&self.s[start..self.i]).unwrap_or("");
        if name.is_empty() {
            return Err(format!("expected a value at {:?}", String::from_utf8_lossy(&self.s[start..])));
        }
        if self.eat(b'(') {
            let a = self.sum()?;
            let b = if self.eat(b',') { Some(self.sum()?) } else { None };
            if !self.eat(b')') {
                return Err("missing )".into());
            }
            return match (name, b) {
                ("floor", None) => Ok(Expr::Floor(Box::new(a))),
                ("min", Some(b)) => Ok(Expr::Min(Box::new(a), Box::new(b))),
                ("max", Some(b)) => Ok(Expr::Max(Box::new(a), Box::new(b))),
                _ => Err(format!("unknown function {name}")),
            };
        }
        Ok(match name {
            "w" => Expr::W,
            "d" => Expr::D,
            "h" => Expr::H,
            "i" => Expr::I,
            _ => Expr::Var(name.into()),
        })
    }
}
