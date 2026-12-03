use area::Category;
use serde_json::Value;
use std::collections::BTreeMap;

const NSI_URL: &str = "https://cdn.jsdelivr.net/npm/name-suggestion-index@latest/dist/json/nsi.min.json";
const PREFIX_MIN_CHARS: usize = 6;
const CHAIN_CLASSES: &str = "wd:Q507619 wd:Q18534542";

#[derive(Clone, Debug)]
struct Entry {
    brand: String,
    qid: String,
    category: Category,
    include: Vec<String>,
    exclude: Vec<String>,
}

pub fn norm(s: &str) -> String {
    let mut out = String::new();
    for c in s.to_lowercase().chars() {
        let c = match c {
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' => 'a',
            'ç' | 'ć' | 'č' => 'c',
            'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ė' | 'ę' => 'e',
            'ì' | 'í' | 'î' | 'ï' | 'ī' => 'i',
            'ñ' | 'ń' => 'n',
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' => 'o',
            'ù' | 'ú' | 'û' | 'ü' | 'ū' => 'u',
            'ý' | 'ÿ' => 'y',
            'ß' => {
                out.push_str("ss");
                continue;
            }
            '&' | '+' => {
                out.push_str("and");
                continue;
            }
            c => c,
        };
        if c.is_alphanumeric() {
            out.push(c);
        }
    }
    out
}

fn regions_of(country: &str) -> Vec<&'static str> {
    let c = country.to_lowercase();
    let mut r = vec!["001"];
    let northern_europe = ["gb", "ie", "dk", "se", "no", "fi", "is", "ee", "lv", "lt"];
    let western_europe = ["fr", "de", "nl", "be", "ch", "at", "lu", "li", "mc"];
    let southern_europe = ["it", "es", "pt", "gr", "mt", "si", "hr", "ba", "rs", "me", "mk", "al", "ad", "sm", "va", "cy"];
    let eastern_europe = ["pl", "cz", "sk", "hu", "ro", "bg", "ua", "md", "by", "ru"];
    let not_eu = ["gb", "ch", "no", "is", "li", "mc", "ba", "rs", "me", "mk", "al", "ad", "sm", "va", "ua", "md", "by", "ru"];
    let europe = [&northern_europe[..], &western_europe[..], &southern_europe[..], &eastern_europe[..]].concat();
    if europe.contains(&c.as_str()) {
        r.push("150");
        if !not_eu.contains(&c.as_str()) {
            r.push("eu");
        }
    }
    if northern_europe.contains(&c.as_str()) {
        r.push("154");
    }
    if western_europe.contains(&c.as_str()) {
        r.push("155");
    }
    if southern_europe.contains(&c.as_str()) {
        r.push("039");
    }
    if eastern_europe.contains(&c.as_str()) {
        r.push("151");
    }
    match c.as_str() {
        "us" | "ca" => r.extend(["019", "021", "003"]),
        "mx" => r.extend(["019", "419", "013", "003"]),
        "au" | "nz" => r.extend(["009", "053"]),
        "jp" | "kr" | "cn" | "tw" | "hk" => r.extend(["142", "030"]),
        _ => {}
    }
    r
}

fn located(e: &Entry, country: &str, regions: &[&str]) -> bool {
    let c = country.to_lowercase();
    let hit = |code: &str| {
        let code = code.trim_end_matches(".geojson").to_lowercase();
        code == c || code.starts_with(&format!("{c}-")) || regions.contains(&code.as_str())
    };
    !e.exclude.iter().any(|x| x.trim_end_matches(".geojson").eq_ignore_ascii_case(&c)) && e.include.iter().any(|x| hit(x))
}

fn codes(set: Option<&Value>) -> Vec<String> {
    set.and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect()
}

fn load(http: &crate::net::HttpClient) -> Result<BTreeMap<String, Vec<Entry>>, String> {
    let raw = http.get_retry(NSI_URL, 300, 3)?;
    let j: Value = serde_json::from_slice(&raw).map_err(|e| format!("NSI: {e}"))?;
    let Some(groups) = j.get("nsi").and_then(Value::as_object) else { return Err("NSI: no 'nsi' object".into()) };
    let mut idx: BTreeMap<String, Vec<Entry>> = BTreeMap::new();
    for (key, group) in groups {
        let mut parts = key.split('/');
        let (Some("brands"), Some(k), Some(v)) = (parts.next(), parts.next(), parts.next()) else { continue };
        let category = Category::from_tag(k, v);
        for it in group.get("items").and_then(Value::as_array).into_iter().flatten() {
            let Some(tags) = it.get("tags") else { continue };
            let Some(qid) = tags.get("brand:wikidata").and_then(Value::as_str) else { continue };
            let brand = tags.get("brand").or(tags.get("name")).and_then(Value::as_str).unwrap_or("");
            if brand.is_empty() { continue; }
            let ls = it.get("locationSet");
            let include = codes(ls.and_then(|l| l.get("include")));
            let exclude = codes(ls.and_then(|l| l.get("exclude")));
            let mut names: Vec<String> = vec![brand.to_string()];
            for n in [tags.get("name"), it.get("displayName")].into_iter().flatten().filter_map(Value::as_str) {
                names.push(n.to_string());
            }
            names.extend(it.get("matchNames").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_string));
            let mut seen: Vec<String> = Vec::new();
            for n in names {
                let key = norm(&n);
                if key.chars().count() < 3 || seen.contains(&key) { continue; }
                idx.entry(key.clone()).or_default().push(Entry { brand: brand.to_string(), qid: qid.to_string(), category, include: include.clone(), exclude: exclude.clone() });
                seen.push(key);
            }
        }
    }
    Ok(idx)
}

fn general(c: Category) -> bool {
    matches!(c, Category::Supermarket | Category::Convenience | Category::Department)
}

fn fits(business: Category, brand: Category, whole_name: bool) -> bool {
    if !whole_name {
        return business == brand && business != Category::Other;
    }
    business == brand
        || (business.serves_food() && brand.serves_food())
        || (general(business) && general(brand))
        || (whole_name && (business == Category::Other || brand == Category::Other))
}

fn candidates(name: &str) -> Vec<(String, bool)> {
    let mut out = vec![(norm(name), true)];
    let mut cut = name.len();
    for sep in [" - ", " – ", " — ", " | ", " @ ", " at ", " (", "(", ","] {
        if let Some(i) = name.find(sep) {
            cut = cut.min(i);
        }
    }
    if cut < name.len() {
        out.push((norm(&name[..cut]), true));
    }
    let words: Vec<&str> = name[..cut].split_whitespace().collect();
    for k in (1..words.len()).rev() {
        let n = norm(&words[..k].join(" "));
        if n.chars().count() >= PREFIX_MIN_CHARS {
            out.push((n, false));
        }
    }
    out
}

pub fn add_brands(http: &crate::net::HttpClient, a: &mut area::Area) -> Result<usize, String> {
    let open = |b: &area::Business| b.brand_wikidata.is_empty() && !(b.brand.trim().is_empty() && b.name.trim().is_empty());
    if !a.businesses.iter().any(open) {
        return Ok(0);
    }
    let idx = load(http)?;
    let country = a.place.country.clone().unwrap_or_default();
    let regions = regions_of(&country);
    let mut n = 0;
    for b in a.businesses.iter_mut().filter(|b| open(b)) {
        let mut tries = if b.brand.trim().is_empty() { Vec::new() } else { vec![(norm(&b.brand), true)] };
        tries.extend(candidates(&b.name));
        let found = tries.into_iter().find_map(|(key, whole)| {
            idx.get(&key)?.iter().find(|e| located(e, &country, &regions) && fits(b.category, e.category, whole)).cloned()
        });
        if let Some(e) = found {
            if b.brand.trim().is_empty() {
                b.brand = e.brand;
            }
            b.brand_wikidata = e.qid;
            n += 1;
        }
    }
    n += wikidata_names(http, a).unwrap_or(0);
    Ok(n)
}

fn sparql_string(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

fn wikidata_names(http: &crate::net::HttpClient, a: &mut area::Area) -> Result<usize, String> {
    let cc = a.place.country.clone().unwrap_or_default().to_uppercase();
    let name_of = |b: &area::Business| b.name.trim().to_string();
    let wanted: Vec<String> = {
        let mut v: Vec<String> = a
            .businesses
            .iter()
            .filter(|b| b.brand_wikidata.is_empty() && norm(&b.name).chars().count() >= PREFIX_MIN_CHARS)
            .map(name_of)
            .filter(|n| !n.contains(['\t', '\n']))
            .collect();
        v.sort();
        v.dedup();
        v
    };
    let mut found: BTreeMap<String, (String, String)> = BTreeMap::new();
    for chunk in wanted.chunks(40) {
        let values: Vec<String> = chunk.iter().map(|n| format!("\"{}\"@en", sparql_string(n))).collect();
        let q = format!(
            "SELECT ?l ?b ?bLabel ?cc WHERE {{ VALUES ?l {{ {} }} ?b rdfs:label|skos:altLabel ?l . ?b wdt:P31/wdt:P279* ?cls . VALUES ?cls {{ {CHAIN_CLASSES} }} OPTIONAL {{ ?b wdt:P17/wdt:P297 ?cc }} SERVICE wikibase:label {{ bd:serviceParam wikibase:language \"en\". }} }}",
            values.join(" ")
        );
        let text = crate::brand_colour::sparql(http, &q)?;
        let j: Value = serde_json::from_str(&text).map_err(|e| format!("Wikidata answer: {e}"))?;
        for r in j.get("results").and_then(|r| r.get("bindings")).and_then(Value::as_array).into_iter().flatten() {
            let val = |k: &str| r.get(k).and_then(|v| v.get("value")).and_then(Value::as_str).unwrap_or("").to_string();
            let qid = val("b").rsplit('/').next().unwrap_or("").to_string();
            let their = val("cc");
            if !their.is_empty() && !their.eq_ignore_ascii_case(&cc) { continue; }
            if qid.starts_with('Q') {
                let e = found.entry(val("l")).or_insert((qid.clone(), val("bLabel")));
                if qid[1..].parse::<u64>().unwrap_or(u64::MAX) < e.0[1..].parse::<u64>().unwrap_or(u64::MAX) {
                    *e = (qid, val("bLabel"));
                }
            }
        }
    }
    let mut n = 0;
    for b in a.businesses.iter_mut().filter(|b| b.brand_wikidata.is_empty()) {
        if let Some((q, l)) = found.get(&name_of(b)).filter(|(q, _)| q.starts_with('Q')) {
            b.brand_wikidata = q.clone();
            if b.brand.trim().is_empty() {
                b.brand = if l.is_empty() { b.name.clone() } else { l.clone() };
            }
            n += 1;
        }
    }
    Ok(n)
}

const BIG_STORE_SAME_M: f32 = 250.0;

pub fn merge_big_stores(a: &mut area::Area) -> usize {
    let mut fp: BTreeMap<String, (area::Vec2, f32)> = BTreeMap::new();
    let all = a.buildings.iter().chain(a.properties.iter().flat_map(|p| p.buildings.iter()));
    for b in all {
        fp.insert(b.id.clone(), (area::geom::centroid(&b.footprint), area::geom::signed_area(&b.footprint).abs()));
    }
    let big = |c: Category| matches!(c, Category::Supermarket | Category::Department | Category::Hardware | Category::Furniture);
    let key = |b: &area::Business| if b.brand_wikidata.is_empty() { norm(&b.brand) } else { b.brand_wikidata.clone() };
    let n = a.businesses.len();
    let mut drop = vec![false; n];
    for i in 0..n {
        let bi = &a.businesses[i];
        if drop[i] || !big(bi.category) || key(bi).is_empty() {
            continue;
        }
        let Some(&(ci, ai)) = fp.get(&bi.building) else { continue };
        for j in 0..n {
            let bj = &a.businesses[j];
            if i == j || drop[j] || key(bj) != key(bi) {
                continue;
            }
            let Some(&(cj, aj)) = fp.get(&bj.building) else { continue };
            if (ci.x - cj.x).hypot(ci.y - cj.y) <= BIG_STORE_SAME_M && (aj < ai || (aj == ai && j > i)) {
                drop[j] = true;
            }
        }
    }
    let gone = drop.iter().filter(|d| **d).count();
    let mut k = drop.iter();
    a.businesses.retain(|_| !*k.next().unwrap());
    gone
}
