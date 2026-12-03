
use std::fmt;

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Str(String),
    Num(f64),
    Ident(String),
    List(Vec<Value>),
    Tuple(Vec<Value>),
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
        self.i += 1;
        self.ws()?;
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
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Ident(s) if s == "true" => Some(true),
            Value::Ident(s) if s == "false" => Some(false),
            _ => None,
        }
    }
    pub fn reader(&self, ctx: impl Into<String>) -> Result<StructReader<'_>, String> {
        StructReader::new(self, ctx)
    }
    pub fn read_map<T>(&self, ctx: impl Into<String>, f: impl FnOnce(&mut StructReader<'_>) -> Result<T, String>) -> Result<T, String> {
        let mut r = StructReader::new(self, ctx)?;
        let out = f(&mut r)?;
        r.finish()?;
        Ok(out)
    }
}

pub struct StructReader<'a> {
    ctx: String,
    fields: &'a [(String, Value)],
    used: Vec<bool>,
}

impl<'a> StructReader<'a> {
    pub fn new(v: &'a Value, ctx: impl Into<String>) -> Result<Self, String> {
        let ctx = ctx.into();
        let Some(fields) = v.fields() else {
            return Err(format!("{ctx}: expected a struct"));
        };
        Ok(Self { ctx, fields, used: vec![false; fields.len()] })
    }

    pub fn ctx(&self) -> &str { &self.ctx }
    pub fn set_ctx(&mut self, ctx: impl Into<String>) { self.ctx = ctx.into(); }
    pub fn opt(&mut self, name: &str) -> Option<&'a Value> {
        let i = self.fields.iter().position(|(k, _)| k == name)?;
        self.used[i] = true;
        Some(&self.fields[i].1)
    }
    pub fn req(&mut self, name: &str) -> Result<&'a Value, String> {
        self.opt(name).ok_or_else(|| format!("{}: missing field '{name}'", self.ctx))
    }
    fn check_f64(&self, name: &str, v: &Value) -> Result<f64, String> {
        match v.as_f64() {
            Some(n) if n.is_finite() => Ok(n),
            Some(_) => Err(format!("{}.{name}: must be finite", self.ctx)),
            None => Err(format!("{}.{name}: expected a number", self.ctx)),
        }
    }
    fn check_whole(&self, name: &str, n: f64, max: f64) -> Result<u32, String> {
        if n.fract() != 0.0 || !(0.0..=max).contains(&n) {
            return Err(format!("{}.{name}: expected a whole number 0..={max}, got {n}", self.ctx));
        }
        Ok(n as u32)
    }
    pub fn req_f64(&mut self, name: &str) -> Result<f64, String> { let v = self.req(name)?; self.check_f64(name, v) }
    pub fn opt_f64(&mut self, name: &str) -> Result<Option<f64>, String> { self.opt(name).map(|v| self.check_f64(name, v)).transpose() }
    pub fn req_f32(&mut self, name: &str) -> Result<f32, String> { Ok(self.req_f64(name)? as f32) }
    pub fn opt_f32(&mut self, name: &str) -> Result<Option<f32>, String> { Ok(self.opt_f64(name)?.map(|n| n as f32)) }
    pub fn req_nonneg(&mut self, name: &str) -> Result<f32, String> {
        let n = self.req_f64(name)?;
        if n < 0.0 { return Err(format!("{}.{name}: must be >= 0, got {n}", self.ctx)); }
        Ok(n as f32)
    }
    pub fn req_pos(&mut self, name: &str) -> Result<f32, String> {
        let n = self.req_nonneg(name)?;
        if n <= 0.0 { return Err(format!("{}.{name}: must be > 0", self.ctx)); }
        Ok(n)
    }
    pub fn req_frac(&mut self, name: &str) -> Result<f32, String> {
        let n = self.req_nonneg(name)?;
        if n > 1.0 { return Err(format!("{}.{name}: must be within 0..=1, got {n}", self.ctx)); }
        Ok(n)
    }
    pub fn req_u8(&mut self, name: &str) -> Result<u8, String> { let n = self.req_f64(name)?; Ok(self.check_whole(name, n, 255.0)? as u8) }
    pub fn req_u32(&mut self, name: &str) -> Result<u32, String> { let n = self.req_f64(name)?; self.check_whole(name, n, u32::MAX as f64) }
    pub fn opt_u32(&mut self, name: &str) -> Result<Option<u32>, String> { self.opt_f64(name)?.map(|n| self.check_whole(name, n, u32::MAX as f64)).transpose() }
    pub fn req_usize(&mut self, name: &str) -> Result<usize, String> { Ok(self.req_u32(name)? as usize) }
    pub fn req_str(&mut self, name: &str) -> Result<String, String> { self.req(name)?.as_str().map(str::to_string).ok_or_else(|| format!("{}.{name}: expected a string", self.ctx)) }
    pub fn opt_str(&mut self, name: &str) -> Result<Option<String>, String> { self.opt(name).map(|v| v.as_str().map(str::to_string).ok_or_else(|| format!("{}.{name}: expected a string", self.ctx))).transpose() }
    pub fn req_bool(&mut self, name: &str) -> Result<bool, String> { self.req(name)?.as_bool().ok_or_else(|| format!("{}.{name}: expected a bool", self.ctx)) }
    pub fn req_ident(&mut self, name: &str) -> Result<&'a str, String> { self.req(name)?.as_ident().ok_or_else(|| format!("{}.{name}: expected an identifier", self.ctx)) }
    pub fn req_variant<T: Copy>(&mut self, name: &str, parse: fn(&str) -> Option<T>) -> Result<T, String> {
        let i = self.req_ident(name)?;
        parse(i).ok_or_else(|| format!("{}.{name}: unknown variant '{i}'", self.ctx))
    }
    pub fn req_list(&mut self, name: &str) -> Result<&'a [Value], String> { self.req(name)?.as_list().ok_or_else(|| format!("{}.{name}: expected a list", self.ctx)) }
    pub fn opt_list(&mut self, name: &str) -> Result<Option<&'a [Value]>, String> { self.opt(name).map(|v| v.as_list().ok_or_else(|| format!("{}.{name}: expected a list", self.ctx))).transpose() }
    pub fn req_variants<T: Copy>(&mut self, name: &str, parse: fn(&str) -> Option<T>) -> Result<Vec<T>, String> {
        let ctx = format!("{}.{name}", self.ctx);
        self.req_list(name)?.iter().map(|x| x.as_ident().ok_or_else(|| format!("{ctx}: expected an identifier")).and_then(|i| parse(i).ok_or_else(|| format!("{ctx}: unknown variant '{i}'")))).collect()
    }
    pub fn req_strings(&mut self, name: &str) -> Result<Vec<String>, String> {
        let ctx = format!("{}.{name}", self.ctx);
        self.req_list(name)?.iter().map(|x| x.as_str().map(str::to_string).ok_or_else(|| format!("{ctx}: expected strings"))).collect()
    }
    pub fn req_map(&mut self, name: &str) -> Result<StructReader<'a>, String> { let sub = format!("{}.{name}", self.ctx); StructReader::new(self.req(name)?, sub) }
    pub fn opt_map(&mut self, name: &str) -> Result<Option<StructReader<'a>>, String> { let sub = format!("{}.{name}", self.ctx); self.opt(name).map(|v| StructReader::new(v, sub)).transpose() }
    pub fn read_sub<T>(&mut self, name: &str, f: impl FnOnce(&mut StructReader<'a>) -> Result<T, String>) -> Result<T, String> {
        let mut sub = self.req_map(name)?;
        let out = f(&mut sub)?;
        sub.finish()?;
        Ok(out)
    }
    pub fn finish(self) -> Result<(), String> {
        for (i, (k, _)) in self.fields.iter().enumerate() {
            if !self.used[i] { return Err(format!("{}: unknown field '{k}'", self.ctx)); }
        }
        Ok(())
    }
}
