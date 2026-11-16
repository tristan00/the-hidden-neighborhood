//! Scores every eye-level screenshot under docs/screens/real and checks the checker itself.
use shotcheck::*;
use std::path::PathBuf;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/screens")
}

#[test]
fn london_hackney_night_foreground_passes() {
    for f in ["night", "tells-night"] {
        let s = score_file(&root().join(format!("real/london-hackney-{f}.png"))).unwrap();
        assert!(s.passes(), "{f}: {s:?}");
    }
}

#[test]
fn sparse_foreground_fails() {
    // A black foreground with a lit top (what the old hackney night shot looked like).
    let (w, h) = (20, 10);
    let v = luma_img(w, h, |x, y| if y < 6 { 100.0 + (x % 3) as f64 * 20.0 } else { 2.0 });
    let s = score_luma(&v, w, h).unwrap();
    assert!(s.dark_share > MAX_DARK_SHARE && !s.passes());
}

#[test]
fn threshold_is_documented_25_percent_below_luma_12() {
    assert_eq!(MAX_DARK_SHARE, 0.25);
    assert_eq!(DARK_LUMA, 12.0);
    assert_eq!(BOTTOM_FRACTION, 0.4);
}

#[test]
fn well_filled_foreground_passes() {
    let s = score_file(&root().join("real/melbourne-fitzroy-night.png")).unwrap();
    assert!(s.passes(), "{s:?}");
}

fn luma_img(w: usize, h: usize, f: impl Fn(usize, usize) -> f64) -> Vec<f64> {
    (0..w * h).map(|i| f(i % w, i / w)).collect()
}

#[test]
fn only_bottom_40_percent_counts() {
    // top 60% black, bottom 40% textured -> passes
    let (w, h) = (20, 10);
    let v = luma_img(w, h, |x, y| if y < 6 { 0.0 } else { 100.0 + ((x * 7) % 5) as f64 * 10.0 });
    assert!(score_luma(&v, w, h).unwrap().passes());
    // inverse -> fails
    let v = luma_img(w, h, |x, y| if y >= 6 { 0.0 } else { 100.0 + (x % 3) as f64 * 20.0 });
    let s = score_luma(&v, w, h).unwrap();
    assert_eq!(s.dark_share, 1.0);
    assert!(!s.passes());
}

#[test]
fn boundary_25_percent_dark() {
    let (w, h) = (20, 10); // bottom region = rows 6..10, 80 px
    let tex = |x: usize, y: usize| 100.0 + ((x * 31 + y * 17) % 7) as f64 * 15.0;
    // exactly 25% dark (columns 0..5) passes; 30% fails
    let v = luma_img(w, h, |x, y| if x < 5 { 11.9 } else { tex(x, y) });
    let s = score_luma(&v, w, h).unwrap();
    assert_eq!(s.dark_share, 0.25);
    assert!(s.passes());
    let v = luma_img(w, h, |x, y| if x < 6 { 11.9 } else { tex(x, y) });
    assert!(!score_luma(&v, w, h).unwrap().passes());
    // luma exactly 12 is not dark
    let v = luma_img(w, h, |_, _| 12.0);
    assert_eq!(score_luma(&v, w, h).unwrap().dark_share, 0.0);
}

#[test]
fn uniform_bright_fill_fails_on_variance() {
    let v = luma_img(20, 10, |_, _| 200.0);
    let s = score_luma(&v, 20, 10).unwrap();
    assert_eq!(s.local_variance, 0.0);
    assert!(!s.passes());
}

#[test]
fn malformed_and_degenerate_input_is_an_error_not_a_pass() {
    assert!(score_png(&[]).is_err());
    assert!(score_png(b"not a png at all").is_err());
    let good = std::fs::read(root().join("real/london-hackney-night.png")).unwrap();
    assert!(score_png(&good[..good.len() / 2]).is_err(), "truncated");
    assert!(score_luma(&[], 0, 0).is_err());
    assert!(score_luma(&[0.0; 5], 2, 2).is_err());
    assert!(score_luma(&[0.0; 4], 2, 2).is_err(), "too small");
    assert!(score_luma(&[0.0; 3 * 3], 3, 3).is_err(), "bottom 40% of 3 rows is 2 rows");
    assert!(score_file(&root().join("nope.png")).is_err());
}
