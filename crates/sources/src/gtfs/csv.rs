//! CSV as GTFS writes it (RFC 4180: comma-separated, fields optionally in double quotes with ""
//! for a quote, a UTF-8 byte order mark allowed before the header).

use anyhow::{Context, Result};
use std::collections::BTreeMap;

/// the fields of one line
pub fn split(line: &str) -> Vec<String> {
    let mut out = vec![];
    let mut cur = String::new();
    let mut quoted = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match (c, quoted) {
            ('"', true) if chars.peek() == Some(&'"') => {
                cur.push('"');
                chars.next();
            }
            ('"', _) => quoted = !quoted,
            (',', false) => out.push(std::mem::take(&mut cur)),
            (c, _) => cur.push(c),
        }
    }
    out.push(cur);
    out
}

/// a table: its header's column positions, and its rows
pub struct Table<'a> {
    cols: BTreeMap<String, usize>,
    lines: std::iter::Skip<std::str::Lines<'a>>,
}

impl<'a> Table<'a> {
    pub fn new(text: &'a str) -> Result<Table<'a>> {
        let head = text.lines().next().context("empty table")?;
        let cols = split(head.trim_start_matches('\u{feff}')).into_iter().enumerate().map(|(i, c)| (c.trim().to_string(), i)).collect();
        Ok(Table { cols, lines: text.lines().skip(1) })
    }
    pub fn col(&self, name: &str) -> Option<usize> {
        self.cols.get(name).copied()
    }
    pub fn need(&self, name: &str) -> Result<usize> {
        self.col(name).with_context(|| format!("no column {name}"))
    }
}

impl Iterator for Table<'_> {
    type Item = Vec<String>;
    fn next(&mut self) -> Option<Vec<String>> {
        loop {
            let l = self.lines.next()?;
            if !l.trim().is_empty() {
                return Some(split(l.trim_end_matches('\r')));
            }
        }
    }
}

/// a row's field, trimmed ("" when the row is short)
pub fn at(r: &[String], i: usize) -> &str {
    r.get(i).map(|s| s.trim()).unwrap_or("")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoted_fields_and_bom() {
        assert_eq!(split(r#"a,"b, c","say ""hi""",,"#), vec!["a", "b, c", "say \"hi\"", "", ""]);
        let mut t = Table::new("\u{feff}stop_id,stop_name\r\n1,\"High St\"\r\n\r\n2,Elm\r\n").unwrap();
        assert_eq!(t.need("stop_name").unwrap(), 1);
        assert_eq!(t.next().unwrap(), vec!["1", "High St"]);
        assert_eq!(t.next().unwrap(), vec!["2", "Elm"]);
        assert!(t.next().is_none());
    }
}
