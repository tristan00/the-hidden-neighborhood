pub fn u16_le(b: &[u8], i: usize) -> Result<u16, String> {
    b.get(i..i + 2).map(|s| u16::from_le_bytes([s[0], s[1]])).ok_or_else(|| "truncated binary".into())
}

pub fn u32_le(b: &[u8], i: usize) -> Result<u32, String> {
    b.get(i..i + 4).map(|s| u32::from_le_bytes(s.try_into().unwrap())).ok_or_else(|| "truncated binary".into())
}

pub fn i32_le(b: &[u8], i: usize) -> Result<i32, String> {
    b.get(i..i + 4).map(|s| i32::from_le_bytes(s.try_into().unwrap())).ok_or_else(|| "truncated binary".into())
}

pub fn u64_le(b: &[u8], i: usize) -> Result<u64, String> {
    b.get(i..i + 8).map(|s| u64::from_le_bytes(s.try_into().unwrap())).ok_or_else(|| "truncated binary".into())
}

pub fn f64_le(b: &[u8], i: usize) -> Result<f64, String> {
    b.get(i..i + 8).map(|s| f64::from_le_bytes(s.try_into().unwrap())).ok_or_else(|| "truncated binary".into())
}

pub fn unix_ymd(secs: f64) -> String {
    let days = (secs / 86400.0).floor() as i64;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + (m <= 2) as i64;
    format!("{y:04}-{m:02}-{d:02}")
}

pub fn xml_element<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let start = text.find(&format!("<{name}"))?;
    let tail = &text[start..];
    let body = &tail[tail.find('>')? + 1..];
    Some(&body[..body.find(&format!("</{name}>"))?])
}
