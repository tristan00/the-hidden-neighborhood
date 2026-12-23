use super::*;

pub fn species_label(raw: &str) -> String {
    let key = sim::skills::canonical_species(raw);
    key.split('_')
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut chars = w.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn species_icon_name(species: &str) -> &'static str {
    match sim::skills::canonical_species(species).as_str() {
        "red_fox" => "species_red_fox",
        "raccoon" => "species_raccoon",
        "eurasian_badger" => "species_badger",
        "european_hedgehog" => "species_hedgehog",
        "red_squirrel" => "species_red_squirrel",
        "grey_squirrel" | "fox_squirrel" => "species_squirrel",
        "stone_marten" => "species_marten",
        "brown_rat" => "species_rat",
        "striped_skunk" => "species_skunk",
        "virginia_opossum" => "species_opossum",
        "brushtail_possum" | "ringtail_possum" => "species_possum",
        _ => "species_red_fox",
    }
}

pub fn species_profile(species: &str) -> (&'static str, &'static str) {
    match sim::skills::canonical_species(species).as_str() {
        "red_fox" => (
            "Swift runner · leaps low fences & walls",
            "Digs quiet earths; hunts scraps & voles",
        ),
        "raccoon" => (
            "Clever climber · scales trunks & pipes",
            "Dens in hollows, attics & sheds near food",
        ),
        "eurasian_badger" => (
            "Powerful burrower · carves deep setts",
            "Steady nocturnal forager in hedges & soil",
        ),
        "european_hedgehog" => (
            "Low armoured forager · curls in danger",
            "Shelters under hedges & brush after dusk",
        ),
        "grey_squirrel" => (
            "Agile canopy climber · crosses wires",
            "Builds leafy dreys high in street trees",
        ),
        "red_squirrel" => (
            "Light park climber · leaps crown to crown",
            "Slips into tight eaves and high dreys",
        ),
        "fox_squirrel" => (
            "Sturdy tree climber · roams yards & roofs",
            "Forages seeds & fruit from canopy to ground",
        ),
        "stone_marten" => (
            "Sinuous climber · fits 5 cm roof gaps",
            "Scales brick walls & gables to nest high",
        ),
        "brown_rat" => (
            "Tireless burrower · fits 2 cm cracks",
            "Swims drains & nests along foundations",
        ),
        "striped_skunk" => (
            "Steady ground forager · warns with musk",
            "Digs shallow burrows under decks & sheds",
        ),
        "virginia_opossum" => (
            "Quiet climber · feigns death when cornered",
            "Shelters under decks, brush & tree hollows",
        ),
        "brushtail_possum" => (
            "Sure-footed climber · roams roofs & trees",
            "Dens in eaves, chimneys & hollow trunks",
        ),
        "ringtail_possum" => (
            "Slender canopy dweller · bounds limbs",
            "Weaves ball dreys in dense garden shrubs",
        ),
        _ => (
            "Wild mammal of urban alleys & gardens",
            "Forages along cover, yards & sheltered dens",
        ),
    }
}

pub fn species_meta_line(species: &str) -> String {
    let key = sim::skills::canonical_species(species);
    let tr = sim::mind::traits::table().kind.get(&key);
    let weight = tr.map(|k| format!("{:.1} kg", k.mass_kg)).unwrap_or_else(|| "Wild".into());
    let tags = species_tags(&key);
    format!("{weight} · {tags}")
}

pub(super) fn is_excluded_species(canonical: &str) -> bool {
    matches!(
        canonical,
        "person"
            | "human"
            | "cat"
            | "dog"
            | "domestic_cat"
            | "domestic_dog"
            | "feral_pigeon"
            | "house_sparrow"
            | "carrion_crow"
            | "owl"
            | "bat"
            | "crow"
            | "pigeon"
            | "sparrow"
    ) || canonical.contains("bird")
        || canonical.contains("owl")
        || canonical.contains("bat")
        || sim::mind::traits::table().kind.get(canonical).is_some_and(|k| k.can_fly)
}

pub(super) fn push_wild(out: &mut Vec<String>, raw: &str) {
    let key = sim::skills::canonical_species(raw);
    if !key.is_empty() && !is_excluded_species(&key) && !out.contains(&key) {
        out.push(key);
    }
}

fn flagship_priority(species: &str, lat: f64, lon: f64) -> usize {
    let in_americas = lon < -30.0;
    let in_oceania = lat < -10.0 && lon > 110.0;
    let order: &[&str] = if in_americas {
        &["raccoon", "red_fox", "grey_squirrel", "virginia_opossum", "striped_skunk", "fox_squirrel", "brown_rat"]
    } else if in_oceania {
        &["brushtail_possum", "ringtail_possum", "red_fox", "brown_rat"]
    } else {
        &["red_fox", "eurasian_badger", "european_hedgehog", "red_squirrel", "grey_squirrel", "stone_marten", "brown_rat"]
    };
    order.iter().position(|&s| s == species).unwrap_or(order.len())
}

pub fn local_wildlife(lat: f64, lon: f64, dir: Option<&Path>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for name in map::wildlife::biogeographic_species(lat, lon) {
        push_wild(&mut out, &name);
    }
    if let Some(d) = dir {
        if let Some(l) = std::fs::read_to_string(d.join("game.json"))
            .ok()
            .and_then(|s| serde_json::from_str::<map::game::GameLayer>(&s).ok())
        {
            for s in l.species.iter().filter(|s| s.present) {
                push_wild(&mut out, &s.species);
            }
        }
    }
    if out.is_empty() {
        out.push("red_fox".into());
    }
    out.sort_by_key(|s| flagship_priority(s, lat, lon));
    out
}

pub fn species_tags(species: &str) -> String {
    let key = sim::skills::canonical_species(species);
    let role = match key.as_str() {
        "raccoon" | "grey_squirrel" | "red_squirrel" | "fox_squirrel" | "stone_marten" | "brushtail_possum" | "ringtail_possum" | "virginia_opossum" => "Climber",
        "eurasian_badger" | "brown_rat" | "red_fox" => "Burrower",
        "european_hedgehog" | "striped_skunk" => "Forager",
        _ => "Wild",
    };
    let active = sim::mind::traits::table()
        .kind
        .get(&key)
        .map(|k| crate::ui::title_case(&k.common.active))
        .unwrap_or_else(|| "Nocturnal".into());
    format!("{role} · {active}")
}

pub fn default_name(species: &str, female: bool, seed: usize) -> &'static str {
    let key = sim::skills::canonical_species(species);
    let pool: &[&str] = match (key.as_str(), female) {
        ("red_fox", true) => &["Vixen", "Sienna", "Briar", "Hazel", "Ember", "Rusty"],
        ("red_fox", false) => &["Reynard", "Copper", "Sorrel", "Jasper", "Fennel", "Bramble"],
        ("raccoon", true) => &["Bandit", "Clover", "Misty", "Maple", "Juniper", "Pepper"],
        ("raccoon", false) => &["Rascal", "Smokey", "Rocco", "Gizmo", "Pebble", "Milo"],
        ("eurasian_badger", true) => &["Bramble", "Thistle", "Slate", "Willow", "Moss", "Brock"],
        ("eurasian_badger", false) => &["Flint", "Bram", "Granite", "Alder", "Toby", "Brock"],
        ("grey_squirrel" | "red_squirrel" | "fox_squirrel", true) => &["Acorn", "Pip", "Nutmeg", "Hazel", "Twig", "Kestrel"],
        ("grey_squirrel" | "red_squirrel" | "fox_squirrel", false) => &["Chestnut", "Scamper", "Chip", "Oakley", "Rusty", "Pecan"],
        ("striped_skunk", true) => &["Petunia", "Marigold", "Dahlia", "Sable", "Velvet", "Wren"],
        ("striped_skunk", false) => &["Domino", "Oreo", "Onyx", "Soot", "Pebble", "Bramble"],
        ("virginia_opossum" | "brushtail_possum" | "ringtail_possum", true) => &["Poppy", "Fern", "Pearl", "Mabel", "Clover", "Bramble"],
        ("virginia_opossum" | "brushtail_possum" | "ringtail_possum", false) => &["Barnaby", "Otis", "Pippin", "Moss", "Sprout", "Finch"],
        ("stone_marten", true) => &["Sable", "Lark", "Mina", "Kestrel", "Vesper", "Briar"],
        ("stone_marten", false) => &["Marten", "Ash", "Slate", "Talon", "Cinder", "Rowan"],
        ("european_hedgehog", true) => &["Bramble", "Nettle", "Pip", "Clover", "Thistle", "Daisy"],
        ("european_hedgehog", false) => &["Prickles", "Bram", "Hedge", "Sprout", "Truffle", "Alder"],
        ("brown_rat", true) => &["Pip", "Saffron", "Cinder", "Nibble", "Wisp", "Minnie"],
        ("brown_rat", false) => &["Scuttle", "Whiskers", "Remy", "Rusk", "Toby", "Bramble"],
        (_, true) => &["Clover", "Briar", "Hazel", "Fern"],
        (_, false) => &["Bramble", "Rowan", "Ash", "Pip"],
    };
    pool[seed % pool.len()]
}

