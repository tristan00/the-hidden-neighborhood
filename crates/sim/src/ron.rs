//! Minimal parser for the RON subset used by `assets/data/*.ron`.
//!
//! Supported: `Name(field: value, ..)` and `(field: value, ..)` structs, `(a, b)` tuples,
//! `[..]` lists, `"strings"` (with `\" \\ \n` escapes), numbers, bare identifiers
//! (unit enum variants, `true`/`false`), `//` and `/* */` comments, trailing commas.
//! Sim has no dependencies and does no file IO, so callers pass the text in.

use std::fmt;

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Str(String),
    Num(f64),
    Ident(String),
    List(Vec<Value>),
    Tuple(Vec<Value>),
    /// Struct with optional type name; fields keep file order.
    Struct(Option<String>, Vec<(String, Value)>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RonError {
    pub line: usize,
    pub msg: String,
}

impl fmt::Display for RonError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: {}", self.line, self.msg)
    }
}

impl std::error::Error for RonError {}

pub fn parse(text: &str) -> Result<Value, RonError> {
    let mut p = Parser { s: text.as_bytes(), i: 0, line: 1 };
    p.ws()?;
    let v = p.value()?;
    p.ws()?;
    if p.i < p.s.len() {
        return Err(p.err("trailing characters after value"));
    }
    Ok(v)
}

struct Parser<'a> {
    s: &'a [u8],
    i: usize,
    line: usize,
}

impl Parser<'_> {
    fn err(&self, msg: &str) -> RonError {
        RonError { line: self.line, msg: msg.to_string() }
    }
    fn peek(&self) -> Option<u8> {
        self.s.get(self.i).copied()
    }
    fn bump(&mut self) -> Option<u8> {
        let c = self.peek()?;
        self.i += 1;
        if c == b'\n' {
            self.line += 1;
        }
        Some(c)
    }
    fn ws(&mut self) -> Result<(), RonError> {
        loop {
            match self.peek() {
                Some(c) if c.is_ascii_whitespace() => {
                    self.bump();
                }
                Some(b'/') if self.s.get(self.i + 1) == Some(&b'/') => {
                    while let Some(c) = self.peek() {
                        if c == b'\n' {
                            break;
                        }
                        self.bump();
                    }
                }
                Some(b'/') if self.s.get(self.i + 1) == Some(&b'*') => {
                    self.i += 2;
                    loop {
                        match self.bump() {
                            None => return Err(self.err("unterminated block comment")),
                            Some(b'*') if self.peek() == Some(b'/') => {
                                self.i += 1;
                                break;
                            }
                            _ => {}
                        }
                    }
                }
                _ => return Ok(()),
            }
        }
    }
    fn ident(&mut self) -> String {
        let st = self.i;
        while self.peek().is_some_and(|c| c.is_ascii_alphanumeric() || c == b'_') {
            self.i += 1;
        }
        String::from_utf8_lossy(&self.s[st..self.i]).into_owned()
    }
    fn value(&mut self) -> Result<Value, RonError> {
        match self.peek() {
            None => Err(self.err("unexpected end of input")),
            Some(b'"') => self.string(),
            Some(b'[') => {
                self.i += 1;
                let mut items = Vec::new();
                loop {
                    self.ws()?;
                    if self.peek() == Some(b']') {
                        self.i += 1;
                        return Ok(Value::List(items));
                    }
                    items.push(self.value()?);
                    self.ws()?;
                    match self.peek() {
                        Some(b',') => self.i += 1,
                        Some(b']') => {}
                        _ => return Err(self.err("expected ',' or ']' in list")),
                    }
                }
            }
            Some(b'(') => self.paren(None),
            Some(c) if c.is_ascii_digit() || c == b'-' || c == b'+' || c == b'.' => self.number(),
            Some(c) if c.is_ascii_alphabetic() || c == b'_' => {
                let name = self.ident();
                self.ws()?;
                if self.peek() == Some(b'(') {
                    self.paren(Some(name))
                } else {
                    Ok(Value::Ident(name))
                }
            }
            Some(c) => Err(self.err(&format!("unexpected character '{}'", c as char))),
        }
    }
    fn number(&mut self) -> Result<Value, RonError> {
        let st = self.i;
        while self
            .peek()
            .is_some_and(|c| c.is_ascii_digit() || matches!(c, b'-' | b'+' | b'.' | b'e' | b'E'))
        {
            self.i += 1;
        }
        let t = std::str::from_utf8(&self.s[st..self.i]).unwrap_or("");
        t.parse::<f64>().map(Value::Num).map_err(|_| self.err(&format!("bad number '{t}'")))
    }
    fn string(&mut self) -> Result<Value, RonError> {
        self.i += 1;
        let mut out = Vec::new();
        loop {
            match self.bump() {
                None => return Err(self.err("unterminated string")),
                Some(b'"') => break,
                Some(b'\\') => match self.bump() {
                    Some(b'n') => out.push(b'\n'),
                    Some(b'"') => out.push(b'"'),
                    Some(b'\\') => out.push(b'\\'),
                    _ => return Err(self.err("bad string escape")),
                },
                Some(c) => out.push(c),
            }
        }
        String::from_utf8(out).map(Value::Str).map_err(|_| self.err("invalid utf-8 in string"))
    }
    fn paren(&mut self, name: Option<String>) -> Result<Value, RonError> {
        self.i += 1; // '('
        self.ws()?;
        // Struct if the first token is `ident :`.
        let save = (self.i, self.line);
        let is_struct = if self.peek().is_some_and(|c| c.is_ascii_alphabetic() || c == b'_') {
            self.ident();
            self.ws()?;
            self.peek() == Some(b':')
        } else {
            false
        };
        self.i = save.0;
        self.line = save.1;
        if is_struct || (self.peek() == Some(b')') && name.is_some()) {
            let mut fields: Vec<(String, Value)> = Vec::new();
            loop {
                self.ws()?;
                if self.peek() == Some(b')') {
                    self.i += 1;
                    return Ok(Value::Struct(name, fields));
                }
                let key = self.ident();
                if key.is_empty() {
                    return Err(self.err("expected field name"));
                }
                if fields.iter().any(|(k, _)| *k == key) {
                    return Err(self.err(&format!("duplicate field '{key}'")));
                }
                self.ws()?;
                if self.bump() != Some(b':') {
                    return Err(self.err("expected ':' after field name"));
                }
                self.ws()?;
                let v = self.value()?;
                fields.push((key, v));
                self.ws()?;
                match self.peek() {
                    Some(b',') => self.i += 1,
                    Some(b')') => {}
                    _ => return Err(self.err("expected ',' or ')' in struct")),
                }
            }
        }
        let mut items = Vec::new();
        loop {
            self.ws()?;
            if self.peek() == Some(b')') {
                self.i += 1;
                return Ok(Value::Tuple(items));
            }
            items.push(self.value()?);
            self.ws()?;
            match self.peek() {
                Some(b',') => self.i += 1,
                Some(b')') => {}
                _ => return Err(self.err("expected ',' or ')' in tuple")),
            }
        }
    }
}

impl Value {
    pub fn field(&self, name: &str) -> Option<&Value> {
        match self {
            Value::Struct(_, f) => f.iter().find(|(k, _)| k == name).map(|(_, v)| v),
            _ => None,
        }
    }
    pub fn fields(&self) -> Option<&[(String, Value)]> {
        match self {
            Value::Struct(_, f) => Some(f),
            _ => None,
        }
    }
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::Str(s) => Some(s),
            _ => None,
        }
    }
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Value::Num(n) => Some(*n),
            _ => None,
        }
    }
    pub fn as_ident(&self) -> Option<&str> {
        match self {
            Value::Ident(s) => Some(s),
            _ => None,
        }
    }
    pub fn as_list(&self) -> Option<&[Value]> {
        match self {
            Value::List(l) => Some(l),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_nested_values_and_comments() {
        let v = parse("// c\nData(a: 1.5, b: [X, Y,], c: (n: \"s\\\"q\"), d: (1, 2), /* x */ e: -3)").unwrap();
        assert_eq!(v.field("a").unwrap().as_f64(), Some(1.5));
        assert_eq!(v.field("b").unwrap().as_list().unwrap().len(), 2);
        assert_eq!(v.field("c").unwrap().field("n").unwrap().as_str(), Some("s\"q"));
        assert_eq!(v.field("d"), Some(&Value::Tuple(vec![Value::Num(1.0), Value::Num(2.0)])));
        assert_eq!(v.field("e").unwrap().as_f64(), Some(-3.0));
    }

    #[test]
    fn reports_errors_with_line() {
        let e = parse("A(\n a: 1\n b: 2)").unwrap_err();
        assert_eq!(e.line, 3);
        assert!(parse("A(a: 1, a: 2)").is_err());
        assert!(parse("A(a: \"x)").is_err());
        assert!(parse("A() junk").is_err());
    }
}
