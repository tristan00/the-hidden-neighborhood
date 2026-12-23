use crate::den_map::{self, count};
use crate::sheet::{centre, inside, Rgb3, Sheet};
use crate::{pos, read_game, read_map};
use anyhow::Result;
use map::defs;
use map::game::{Den, GameLayer, Kingdom, Thing};
use map::schema::{Map, Pt};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::fmt::Write;
use std::path::Path;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    tints: Vec<Rgb3>,
    tint_share: f64,
    edge: Rgb3,
    edge_px: f64,
    centre_px: f64,
    thing_px: f64,
    food: Rgb3,
    water: Rgb3,
    food_kinds: Vec<String>,
    water_kinds: Vec<String>,
    pet_roles: Vec<String>,
}

#[derive(Debug, Default)]
pub struct Holding<'a> {
    pub centre: Option<Pt>,
    pub area: f64,
    pub dens: Vec<&'a Den>,
    pub animals: BTreeMap<String, usize>,
    pub food: BTreeMap<&'a str, usize>,
    pub water: BTreeMap<&'a str, usize>,
}

fn holding<'a>(ki: usize, k: &Kingdom, g: &'a GameLayer, owners: &[Option<usize>], d: &Def) -> Holding<'a> {
    use geo::Area;
    let dens: Vec<&Den> = g
        .dens
        .iter()
        .enumerate()
        .filter(|&(di, _)| owners.get(di).copied().flatten() == Some(ki))
        .map(|(_, x)| x)
        .collect();
    let things: Vec<&Thing> = g.things.iter().filter(|t| inside(&k.rings, t.p)).collect();
    let mut animals: BTreeMap<String, usize> = count(dens.iter().map(|x| x.species.as_str())).into_iter().map(|(s, n)| (s.to_string(), n)).collect();
    for h in g.homes.iter().filter(|h| inside(&k.rings, h.door)) {
        for r in h.residents.iter().filter(|r| d.pet_roles.contains(&r.role)) {
            *animals.entry(r.role.clone()).or_default() += 1;
        }
    }
    Holding {
        centre: centre(&k.rings),
        area: map::gx::poly_of(&k.rings).unsigned_area(),
        animals,
        food: count(things.iter().filter(|t| d.food_kinds.contains(&t.kind)).map(|t| t.kind.as_str())),
        water: count(things.iter().filter(|t| d.water_kinds.contains(&t.kind)).map(|t| t.kind.as_str())),
        dens,
    }
}

fn counts<K: std::fmt::Display>(c: &BTreeMap<K, usize>) -> String {
    if c.is_empty() {
        return "none".into();
    }
    c.iter().map(|(k, n)| format!("{k} {n}")).collect::<Vec<_>>().join(", ")
}

pub fn report(m: &Map, g: &GameLayer, hs: &[Holding]) -> String {
    let owners = map::kingdoms::den_owner_map(g);
    let vacant = owners.iter().filter(|o| o.is_none()).count();
    let mut s = String::new();
    let _ = writeln!(s, "{}: {} kingdoms, {} dens ({} vacant), {} things, {} homes", m.meta.label, g.kingdoms.len(), g.dens.len(), vacant, g.things.len(), g.homes.len());
    for (i, (k, h)) in g.kingdoms.iter().zip(hs).enumerate() {
        let at = h.centre.map(|c| format!("{:.0},{:.0}", c[0], c[1])).unwrap_or_else(|| "nowhere".into());
        let _ = writeln!(s, "  {} {} at {at}: {:.0} m2, {} animals ({})", i + 1, k.name, h.area, h.animals.values().sum::<usize>(), counts(&h.animals));
        let _ = writeln!(s, "    dens: {}", counts(&count(h.dens.iter().map(|x| x.kind.as_str()))));
        let _ = writeln!(s, "    food: {}", counts(&h.food));
        let _ = writeln!(s, "    water: {}", counts(&h.water));
    }
    s
}

fn mark_vacant(sh: &mut Sheet, at: crate::sheet::Px, r: f64, c: Rgb3) {
    let (ink, paper, out) = (sh.d.ink, sh.d.paper, sh.d.mark_outline_px);
    sh.dot(at, r + out, ink);
    sh.dot(at, r, c);
    sh.dot(at, (r * 0.55).max(1.5), paper);
}

fn sheet(m: &Map, g: &GameLayer, hs: &[Holding], owners: &[Option<usize>], d: &Def, dd: &den_map::Def) -> Result<Sheet> {
    let half = m.meta.half_size;
    let (mut sh, v) = Sheet::plan(m, [-half, -half, half, half], None)?;
    sh.fade();
    let tint = |i: usize| d.tints[i % d.tints.len().max(1)];
    for (i, k) in g.kingdoms.iter().enumerate() {
        sh.tint(&v.rings(&k.rings), tint(i), d.tint_share);
    }
    for k in &g.kingdoms {
        sh.outline(&v.rings(&k.rings), d.edge_px, d.edge);
    }
    let ink = sh.d.ink;
    for t in &g.things {
        let (f, w) = (d.food_kinds.contains(&t.kind), d.water_kinds.contains(&t.kind));
        if f || w {
            sh.dot(v.px(t.p), d.thing_px + sh.d.mark_outline_px / 2.0, if f && w { d.water } else { ink });
            sh.dot(v.px(t.p), d.thing_px, if f { d.food } else { d.water });
        }
    }
    for (di, den) in g.dens.iter().enumerate() {
        if owners.get(di).copied().flatten().is_some() {
            den_map::mark(&mut sh, dd, den, v.px(den.p))?;
        } else {
            mark_vacant(&mut sh, v.px(den.p), dd.mark_px, dd.colour(&den.species)?);
        }
    }
    let (scale, paper) = (sh.d.text_scale, sh.d.paper);
    for (i, h) in hs.iter().enumerate() {
        let Some(c) = h.centre else { continue };
        let at = v.px(c);
        let sq = |r: f64| vec![vec![(at.0 - r, at.1 - r), (at.0 + r, at.1 - r), (at.0 + r, at.1 + r), (at.0 - r, at.1 + r), (at.0 - r, at.1 - r)]];
        sh.fill(&sq(d.centre_px + sh.d.mark_outline_px), d.edge);
        sh.fill(&sq(d.centre_px), paper);
        let label = (i + 1).to_string();
        let (tw, th) = (sh.text_w(&label, scale), sh.text_h(scale));
        sh.text((at.0 - tw / 2.0, at.1 - th / 2.0), &label, scale, d.edge);
    }
    let vacant_n = owners.iter().filter(|o| o.is_none()).count();
    let mut at = sh.add_legend();
    sh.legend_text(&mut at, &format!("{} KINGDOMS {} ANIMALS", g.kingdoms.len(), hs.iter().map(|h| h.animals.values().sum::<usize>()).sum::<usize>()));
    for (i, (k, h)) in g.kingdoms.iter().zip(hs).enumerate() {
        let c = tint(i);
        let r = sh.text_h(scale) / 2.0;
        let name = fold_label(&k.name);
        let display = if name.is_empty() { format!("WARD {}", i + 1) } else { name };
        sh.legend_row(&mut at, &format!("{} {} - {} DENS", i + 1, display, h.dens.len()), |s, q| s.fill(&[vec![(q.0 - r, q.1 - r), (q.0 + r, q.1 - r), (q.0 + r, q.1 + r), (q.0 - r, q.1 + r), (q.0 - r, q.1 - r)]], c));
    }
    sh.legend_row(&mut at, &format!("VACANT {vacant_n}"), |s, q| mark_vacant(s, q, dd.mark_px, dd.legend_grey));
    den_map::legend_dens(&mut sh, &mut at, dd, &g.dens.iter().collect::<Vec<_>>())?;
    let (food, water, px) = (d.food, d.water, dd.mark_px / 2.0);
    sh.legend_row(&mut at, &format!("FOOD {}", hs.iter().map(|h| h.food.values().sum::<usize>()).sum::<usize>()), |s, q| s.dot(q, px, food));
    sh.legend_row(&mut at, &format!("WATER {}", hs.iter().map(|h| h.water.values().sum::<usize>()).sum::<usize>()), |s, q| s.dot(q, px, water));
    Ok(sh)
}

pub fn run(args: &[String]) -> Result<()> {
    let d: Def = defs::load("cli/kingdom_map")?;
    let dd = den_map::Def::load()?;
    let dir = Path::new(pos(args, 1, "map directory")?);
    let out = Path::new(pos(args, 2, "out.png")?);
    let (m, g) = (read_map(dir)?, read_game(dir)?);
    let owners = map::kingdoms::den_owner_map(&g);
    let hs: Vec<Holding> = g.kingdoms.iter().enumerate().map(|(ki, k)| holding(ki, k, &g, &owners, &d)).collect();
    print!("{}", report(&m, &g, &hs));
    sheet(&m, &g, &hs, &owners, &d, &dd)?.save(out)
}

fn fold_char(ch: char) -> Option<&'static str> {
    Some(match ch {
        'À' | 'Á' | 'Â' | 'Ã' | 'Ä' | 'Å' | 'à' | 'á' | 'â' | 'ã' | 'ä' | 'å'
        | 'Ā' | 'ā' | 'Ă' | 'ă' | 'Ą' | 'ą' | 'Ǎ' | 'ǎ'
        | 'Ạ' | 'ạ' | 'Ả' | 'ả' | 'Ấ' | 'ấ' | 'Ầ' | 'ầ' | 'Ẩ' | 'ẩ' | 'Ẫ' | 'ẫ' | 'Ậ' | 'ậ'
        | 'Ắ' | 'ắ' | 'Ằ' | 'ằ' | 'Ẳ' | 'ẳ' | 'Ẵ' | 'ẵ' | 'Ặ' | 'ặ' => "A",
        'Æ' | 'æ' | 'Ǣ' | 'ǣ' | 'Ǽ' | 'ǽ' => "AE",
        'Ç' | 'ç' | 'Ć' | 'ć' | 'Ĉ' | 'ĉ' | 'Ċ' | 'ċ' | 'Č' | 'č' => "C",
        'Ď' | 'ď' | 'Đ' | 'đ' | 'Ð' | 'ð' => "D",
        'È' | 'É' | 'Ê' | 'Ë' | 'è' | 'é' | 'ê' | 'ë'
        | 'Ē' | 'ē' | 'Ĕ' | 'ĕ' | 'Ė' | 'ė' | 'Ę' | 'ę' | 'Ě' | 'ě'
        | 'Ẹ' | 'ẹ' | 'Ẻ' | 'ẻ' | 'Ẽ' | 'ẽ' | 'Ế' | 'ế' | 'Ề' | 'ề' | 'Ể' | 'ể' | 'Ễ' | 'ễ' | 'Ệ' | 'ệ' => "E",
        'Ĝ' | 'ĝ' | 'Ğ' | 'ğ' | 'Ġ' | 'ġ' | 'Ģ' | 'ģ' | 'Ǧ' | 'ǧ' => "G",
        'Ĥ' | 'ĥ' | 'Ħ' | 'ħ' => "H",
        'Ì' | 'Í' | 'Î' | 'Ï' | 'ì' | 'í' | 'î' | 'ï'
        | 'Ĩ' | 'ĩ' | 'Ī' | 'ī' | 'Ĭ' | 'ĭ' | 'Į' | 'į' | 'İ' | 'ı' | 'Ǐ' | 'ǐ' | 'Ỉ' | 'ỉ' | 'Ị' | 'ị' => "I",
        'Ĳ' | 'ĳ' => "IJ",
        'Ĵ' | 'ĵ' => "J",
        'Ķ' | 'ķ' | 'Ǩ' | 'ǩ' => "K",
        'Ĺ' | 'ĺ' | 'Ļ' | 'ļ' | 'Ľ' | 'ľ' | 'Ŀ' | 'ŀ' | 'Ł' | 'ł' => "L",
        'Ñ' | 'ñ' | 'Ń' | 'ń' | 'Ņ' | 'ņ' | 'Ň' | 'ň' | 'Ŋ' | 'ŋ' => "N",
        'Ò' | 'Ó' | 'Ô' | 'Õ' | 'Ö' | 'Ø' | 'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø'
        | 'Ō' | 'ō' | 'Ŏ' | 'ŏ' | 'Ő' | 'ő' | 'Ơ' | 'ơ' | 'Ǒ' | 'ǒ'
        | 'Ọ' | 'ọ' | 'Ỏ' | 'ỏ' | 'Ố' | 'ố' | 'Ồ' | 'ồ' | 'Ổ' | 'ổ' | 'Ỗ' | 'ỗ' | 'Ộ' | 'ộ'
        | 'Ớ' | 'ớ' | 'Ờ' | 'ờ' | 'Ở' | 'ở' | 'Ỡ' | 'ỡ' | 'Ợ' | 'ợ' => "O",
        'Œ' | 'œ' => "OE",
        'Ŕ' | 'ŕ' | 'Ŗ' | 'ŗ' | 'Ř' | 'ř' => "R",
        'Ś' | 'ś' | 'Ŝ' | 'ŝ' | 'Ş' | 'ş' | 'Š' | 'š' | 'Ș' | 'ș' => "S",
        'ß' | 'ẞ' => "SS",
        'Ţ' | 'ţ' | 'Ť' | 'ť' | 'Ŧ' | 'ŧ' | 'Ț' | 'ț' => "T",
        'Þ' | 'þ' => "TH",
        'Ù' | 'Ú' | 'Û' | 'Ü' | 'ù' | 'ú' | 'û' | 'ü'
        | 'Ũ' | 'ũ' | 'Ū' | 'ū' | 'Ŭ' | 'ŭ' | 'Ů' | 'ů' | 'Ű' | 'ű' | 'Ų' | 'ų' | 'Ư' | 'ư' | 'Ǔ' | 'ǔ'
        | 'Ụ' | 'ụ' | 'Ủ' | 'ủ' | 'Ứ' | 'ứ' | 'Ừ' | 'ừ' | 'Ử' | 'ử' | 'Ữ' | 'ữ' | 'Ự' | 'ự' => "U",
        'Ŵ' | 'ŵ' | 'Ẁ' | 'ẁ' | 'Ẃ' | 'ẃ' | 'Ẅ' | 'ẅ' => "W",
        'Ý' | 'ý' | 'ÿ' | 'Ÿ' | 'Ŷ' | 'ŷ' | 'Ỳ' | 'ỳ' | 'Ỵ' | 'ỵ' | 'Ỷ' | 'ỷ' | 'Ỹ' | 'ỹ' => "Y",
        'Ź' | 'ź' | 'Ż' | 'ż' | 'Ž' | 'ž' => "Z",
        '‘' | '’' | '‚' | '‛' | '′' | '`' => "'",
        '–' | '—' | '−' | '‐' | '‑' => "-",
        _ => return None,
    })
}

pub fn fold_label(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut last_space = true;
    for ch in s.chars() {
        if ('\u{0300}'..='\u{036F}').contains(&ch) {
            continue;
        }
        if ('\u{AC00}'..='\u{D7A3}').contains(&ch) {
            const LEAD: [&str; 19] = ["G", "KK", "N", "D", "TT", "R", "M", "B", "PP", "S", "SS", "", "J", "JJ", "CH", "K", "T", "P", "H"];
            const VOWEL: [&str; 21] = ["A", "AE", "YA", "YAE", "EO", "E", "YEO", "YE", "O", "WA", "WAE", "OE", "YO", "U", "WEO", "WE", "WI", "YU", "EU", "UI", "I"];
            const TAIL: [&str; 28] = ["", "K", "K", "K", "N", "N", "N", "T", "L", "L", "L", "L", "L", "L", "L", "L", "M", "P", "P", "T", "T", "NG", "T", "T", "K", "T", "P", "T"];
            let idx = (ch as u32 - 0xAC00) as usize;
            out.push_str(LEAD[idx / 588]);
            out.push_str(VOWEL[(idx % 588) / 28]);
            out.push_str(TAIL[idx % 28]);
            last_space = false;
            continue;
        }
        if let Some(mapped) = fold_char(ch) {
            out.push_str(mapped);
            last_space = false;
            continue;
        }
        let up = ch.to_ascii_uppercase();
        if up.is_ascii_alphanumeric() || matches!(up, '-' | '.' | ',' | ':' | '/' | '(' | ')' | '\'' | '&' | '+') {
            out.push(up);
            last_space = false;
        } else if ch == '_' || ch.is_whitespace() {
            if !last_space {
                out.push(' ');
                last_space = true;
            }
        }
    }
    out.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fold_label_handles_european_diacritics_and_ligatures() {
        assert_eq!(fold_label("Avenue de la République"), "AVENUE DE LA REPUBLIQUE");
        assert_eq!(fold_label("Rue de l'Yser"), "RUE DE L'YSER");
        assert_eq!(fold_label("Rue de l’Étoile"), "RUE DE L'ETOILE");
        assert_eq!(fold_label("Hollefeldstraße"), "HOLLEFELDSTRASSE");
        assert_eq!(fold_label("Ålborgvej"), "ALBORGVEJ");
        assert_eq!(fold_label("Sjursøya"), "SJURSOYA");
        assert_eq!(fold_label("Jomfrubråtveien"), "JOMFRUBRATVEIEN");
        assert_eq!(fold_label("Calle de Ruiz Hernández"), "CALLE DE RUIZ HERNANDEZ");
        assert_eq!(fold_label("Avenida de Ramón y Cajal"), "AVENIDA DE RAMON Y CAJAL");
        assert_eq!(fold_label("Calle de la Chancillería"), "CALLE DE LA CHANCILLERIA");
        assert_eq!(fold_label("Łódź – Cœur d'Ægir & Þór"), "LODZ - COEUR D'AEGIR & THOR");
        assert_eq!(fold_label("Re\u{0301}publique"), "REPUBLIQUE");
        assert_eq!(fold_label("월영남18길"), "WEOLYEONGNAM18GIL");
    }

    #[test]
    fn folded_french_label_draws_every_non_space_glyph() {
        defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let mut sh = Sheet::blank(400, 40).expect("blank sheet");
        let label = fold_label("Avenue de la République");
        let scale = 2;
        sh.text((0.0, 4.0), &label, scale, sh.d.ink);
        let step = (5 + sh.d.glyph_gap) * scale;
        let paper = sh.d.paper;
        for (i, ch) in label.chars().enumerate() {
            let x0 = i as u32 * step;
            let has_ink = (x0..(x0 + 5 * scale)).any(|x| (4..4 + 7 * scale).any(|y| sh.img.get_pixel(x, y).0 != paper));
            assert_eq!(has_ink, ch != ' ', "char {ch:?} at index {i} ink mismatch");
        }
    }
}
