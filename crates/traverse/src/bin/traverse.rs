//! `traverse reach AREA.json... [--seed N]` (feature `cli`): checks the body rules' reach on real maps. Each area is
//! gamified (mapgen) and every roster individual's reach flooded from the spawn (`reach::coverage`), with how it
//! uses fences (`reach::fence_use`).
//!
//! Hard checks (exit 1): every garden is reached by some individual, and every house's wall or roof. Reported:
//! each individual's ground, gardens, houses, and the share of fence runs it passes through; and whether the
//! smallest body (by squeeze width) reaches at least the gardens the largest does (a smaller body passes every hole
//! a larger one does).

use sim::species::SpeciesDb;
use traverse::{coverage, reach, roster, Traits, World3D};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) != Some("reach") {
        eprintln!("usage: traverse reach AREA.json... [--seed N]");
        std::process::exit(2);
    }
    let seed: u64 = args.iter().position(|a| a == "--seed").and_then(|i| args.get(i + 1)).and_then(|s| s.parse().ok()).unwrap_or(mapgen::DEFAULT_SEED);
    let db = SpeciesDb::load(include_str!("../../../../assets/data/species.ron")).expect("species.ron");
    let who = roster();
    let traits: Vec<Traits> = who.iter().map(|w| Traits::derive(db.get(&w.species).expect("roster species"), w).expect("traits")).collect();
    let mut failed = 0;
    for path in args.iter().filter(|a| a.ends_with(".json")) {
        let area = match std::fs::read_to_string(path).map_err(|e| e.to_string()).and_then(|t| area::Area::from_json(&t).map_err(|e| e.to_string())) {
            Ok(a) => a,
            Err(e) => {
                eprintln!("{path}: {e}");
                failed += 1;
                continue;
            }
        };
        let t = std::time::Instant::now();
        let map = match mapgen::gamify_area(&area, seed) {
            Ok(m) => m,
            Err(e) => {
                eprintln!("{path}: {e}");
                failed += 1;
                continue;
            }
        };
        let cov = coverage(&map, &traits);
        let world = World3D::build(&map);
        println!("{path} ({:.0} s)", t.elapsed().as_secs_f32());
        // A yard its building covers whole has no ground: it is not a garden anyone could reach on foot.
        let mut mm = map.clone();
        mm.build_index();
        let has_ground = |yi: usize| -> bool {
            let poly = &mm.areas[yi].polygon;
            let (lo, hi) = sim::map::bbox(poly);
            let mut y = lo.y.floor() + 0.25;
            while y < hi.y {
                let mut x = lo.x.floor() + 0.25;
                while x < hi.x {
                    let p = sim::map::Vec2::new(x, y);
                    if sim::map::point_in_polygon(p, poly) && !mm.is_blocked(p) {
                        return true;
                    }
                    x += 0.5;
                }
                y += 0.5;
            }
            false
        };
        let gardens: Vec<usize> = cov.gardens.iter().map(|g| g.0).filter(|&g| has_ground(g)).collect();
        let g_un: Vec<usize> = cov.unreached_gardens().into_iter().filter(|g| gardens.contains(g)).collect();
        let h_un = cov.unreached_houses();
        let tag = |ok: bool| if ok { "ok  " } else { "FAIL" };
        let ex = |v: &[usize], f: &dyn Fn(usize) -> sim::map::Vec2| v.iter().take(3).map(|&i| { let c = f(i); format!("({:.0}, {:.0})", c.x, c.y) }).collect::<Vec<_>>().join(" ");
        let centre = |poly: &[sim::map::Vec2]| { let n = poly.len().max(1) as f32; sim::map::Vec2::new(poly.iter().map(|p| p.x).sum::<f32>() / n, poly.iter().map(|p| p.y).sum::<f32>() / n) };
        println!("       yards their building covers whole (not gardens): {}", cov.gardens.len() - gardens.len());
        println!("  {} gardens reached by someone      {}/{}{}", tag(g_un.is_empty()), gardens.len() - g_un.len(), gardens.len(),
                 if g_un.is_empty() { String::new() } else { format!("; e.g. {}", ex(&g_un, &|i| centre(&map.areas[i].polygon))) });
        println!("  {} houses reached by someone       {}/{}{}", tag(h_un.is_empty()), cov.houses.len() - h_un.len(), cov.houses.len(),
                 if h_un.is_empty() { String::new() } else { format!("; e.g. {}", ex(&h_un, &|i| centre(&map.buildings[i].footprint))) });
        failed += (!g_un.is_empty()) as usize + (!h_un.is_empty()) as usize;
        for (k, w) in who.iter().enumerate() {
            let (ground, gardens, houses) = cov.per_individual[k];
            let fu = reach::fence_use(&world, &traits[k]);
            println!("       {:8} {:16} ground {:7} cells  gardens {:4}  houses {:4}  fence runs passed through {:4.0} % (gates {}, over only {})",
                     w.name, w.species, ground, gardens, houses, 100.0 * fu.through_share(), fu.gates, fu.over_only);
        }
        // A narrower body passes every hole a wider one does, so on the ground it reaches at least as much.
        let narrow = (0..traits.len()).min_by(|&a, &b| traits[a].squeeze_cm.total_cmp(&traits[b].squeeze_cm)).unwrap();
        let wide = (0..traits.len()).max_by(|&a, &b| traits[a].squeeze_cm.total_cmp(&traits[b].squeeze_cm)).unwrap();
        let through = |k: usize| reach::fence_use(&world, &traits[k]).through;
        let ok = through(narrow) >= through(wide);
        println!("  {} narrowest body ({}) passes as many fence runs as the widest ({}): {} vs {}", if ok { "ok  " } else { "off " }, who[narrow].name, who[wide].name, through(narrow), through(wide));
    }
    if failed > 0 {
        eprintln!("traverse: {failed} hard checks failed");
        std::process::exit(1);
    }
}
