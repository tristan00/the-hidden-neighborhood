//! CSV as GTFS writes it (RFC 4180: comma-separated, fields optionally in double quotes with ""
//! for a quote, a UTF-8 byte order mark allowed before the header).

use anyhow::{Context, Result};
use std::collections::BTreeMap;

/// the fields of one line with a custom delimiter
pub fn split_delim(line: &str, delim: char) -> Vec<String> {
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
            (c, false) if c == delim => out.push(std::mem::take(&mut cur)),
            (c, _) => cur.push(c),
        }
    }
    out.push(cur);
    out
}

/// the fields of one line
pub fn split(line: &str) -> Vec<String> {
    split_delim(line, ',')
}

/// a table: its header's column positions, and its rows
pub struct Table<'a> {
    cols: BTreeMap<String, usize>,
    lines: std::iter::Skip<std::str::Lines<'a>>,
    delim: char,
}

impl<'a> Table<'a> {
    pub fn new(text: &'a str) -> Result<Table<'a>> {
        Self::with_delim(text, ',')
    }
    pub fn with_delim(text: &'a str, delim: char) -> Result<Table<'a>> {
        let head = text.lines().next().context("empty table")?;
        let cols = split_delim(head.trim_start_matches('\u{feff}'), delim).into_iter().enumerate().map(|(i, c)| (c.trim().to_string(), i)).collect();
        Ok(Table { cols, lines: text.lines().skip(1), delim })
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
                return Some(split_delim(l.trim_end_matches('\r'), self.delim));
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
    fn semicolon_table_reads_columns() {
        let t = Table::with_delim("\u{feff}OMRÅDE;HUSSTØR;INDHOLD\r\nBrønderslev;1 person;6419\r\n", ';').unwrap();
        let (k, v) = (t.need("HUSSTØR").unwrap(), t.need("INDHOLD").unwrap());
        let rows: Vec<_> = t.collect();
        assert_eq!(rows.len(), 1);
        assert_eq!(at(&rows[0], k), "1 person");
        assert_eq!(at(&rows[0], v), "6419");
    }
}
