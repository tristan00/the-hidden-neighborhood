//! A value in a part table: a number, or an expression over the drawn object's own measures (its
//! height `h`, width `w`, depth `d`, and any number among its attributes): `"h - 0.2"`,
//! `"floor(w / 0.12)"`, `"max(d, 0.3)"`. Operators + - * / and parentheses; functions floor, min,
//! max.

use serde::Deserialize;

#[derive(Deserialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
pub enum V {
    N(f64),
    E(String),
}

impl Default for V {
    fn default() -> V {
        V::N(0.0)
    }
}

impl V {
    /// the value for an object whose measures `var` gives
    pub fn of(&self, var: &dyn Fn(&str) -> Option<f64>) -> Result<f64, String> {
        match self {
            V::N(x) => Ok(*x),
            V::E(s) => {
                let mut p = Parser { s: s.as_bytes(), i: 0, var };
                let v = p.sum()?;
                p.space();
                if p.i < p.s.len() {
                    return Err(format!("{s:?}: unexpected {:?}", &s[p.i..]));
                }
                Ok(v)
            }
        }
    }
}

struct Parser<'a> {
    s: &'a [u8],
    i: usize,
    var: &'a dyn Fn(&str) -> Option<f64>,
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

    fn sum(&mut self) -> Result<f64, String> {
        let mut v = self.product()?;
        loop {
            if self.eat(b'+') {
                v += self.product()?;
            } else if self.eat(b'-') {
                v -= self.product()?;
            } else {
                return Ok(v);
            }
        }
    }

    fn product(&mut self) -> Result<f64, String> {
        let mut v = self.unary()?;
        loop {
            if self.eat(b'*') {
                v *= self.unary()?;
            } else if self.eat(b'/') {
                v /= self.unary()?;
            } else {
                return Ok(v);
            }
        }
    }

    fn unary(&mut self) -> Result<f64, String> {
        if self.eat(b'-') {
            return Ok(-self.unary()?);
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
            return t.parse().map_err(|_| format!("bad number {t:?}"));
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
                ("floor", None) => Ok(a.floor()),
                ("min", Some(b)) => Ok(a.min(b)),
                ("max", Some(b)) => Ok(a.max(b)),
                _ => Err(format!("unknown function {name}")),
            };
        }
        (self.var)(name).ok_or_else(|| format!("unknown measure {name}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expressions() {
        let var = |n: &str| match n {
            "h" => Some(6.0),
            "w" => Some(1.2),
            _ => None,
        };
        let e = |s: &str| V::E(s.into()).of(&var);
        assert_eq!(e("h - 0.5").unwrap(), 5.5);
        assert!((e("-w/2 + 0.1 * 2").unwrap() + 0.4).abs() < 1e-12);
        assert_eq!(e("floor(h / 0.18)").unwrap(), 33.0);
        assert_eq!(e("max(w, 2) * (h - 4)").unwrap(), 4.0);
        assert!(e("q + 1").is_err() && e("h +").is_err() && e("h )").is_err());
        assert_eq!(V::N(3.0).of(&var).unwrap(), 3.0);
    }
}
