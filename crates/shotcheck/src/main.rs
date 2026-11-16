//! `shotcheck <png>...` — print foreground-emptiness scores; exit 1 if any fails or errors.
use std::path::Path;
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        eprintln!("usage: shotcheck <png>...");
        std::process::exit(2);
    }
    let mut bad = false;
    for a in &args {
        match shotcheck::score_file(Path::new(a)) {
            Ok(s) => {
                let ok = s.passes();
                bad |= !ok;
                println!(
                    "{} {a}: dark={:.1}% flat={:.1}% var={:.1}",
                    if ok { "PASS" } else { "FAIL" },
                    s.dark_share * 100.0,
                    s.flat_share * 100.0,
                    s.local_variance
                );
            }
            Err(e) => {
                bad = true;
                println!("ERROR {e}");
            }
        }
    }
    std::process::exit(bad as i32);
}
