# Species data and ecological basis

Data lives in `assets/data/species.ron`; `sim::species::SpeciesDb::load(text)` parses and validates it
(`SpeciesDb::eligible(region_code)` returns the playable mammals and crew-only birds for a region).
Values are rounded urban-adult figures from the references below, not game-balance numbers.

Conventions: senses are 0–5 ordinal scores (relative, urban setting); speeds are m/s (birds' `fly` is
cruising flight); `squeeze_cm` is the smallest gap the body passes; `carry_kg` is what it can move with
mouth, paws or bill. Birds are never playable; mammals are. Active hours are game hours, taken from
observed activity patterns (nocturnal / crepuscular / diurnal).

Regions: `na_east`, `na_west`, `uk_ireland`, `europe_central`, `au_east`, `au_south`, `nz`. A species is
listed in a region only where it really lives, including long-established introductions (flagged below).
Every region has at least two playable species (validated at load).

## Playable ground mammals

| Species | Regions | Ecological basis |
|---|---|---|
| Raccoon | na_east, na_west, europe_central | Nocturnal omnivore; highly dexterous forepaws (a large share of the sensory cortex serves touch) let it open latches and lids; climbs, swims, dens in tree hollows, attics, chimneys. Introduced to Germany in the 1930s and now established around Kassel and Berlin. |
| Red fox | na_east, na_west, uk_ireland, europe_central, au_east, au_south | Crepuscular/nocturnal generalist; exceptional low-frequency hearing used to locate rodents under cover; caches surplus food; digs earths and uses sheds and under-deck spaces in towns. Introduced to Australia in the 1800s. |
| Brown rat | all seven | Nocturnal commensal; extremely strong smell and touch (whiskers) but poor sight; passes ~2–2.5 cm gaps; burrows, climbs, swims through drains. Worldwide human commensal. |
| Virginia opossum | na_east, na_west | Nocturnal, slow (~2 m/s) marsupial; prehensile tail carries nest material; feigns death ("thanatosis") when threatened; uses others' burrows, decks and attics. Introduced to the Pacific coast in the early 1900s. |
| Common brushtail possum | au_east, au_south, nz | Nocturnal arboreal marsupial; herbivore-leaning (leaves, fruit, blossom) with scavenging; dens in tree hollows and roof voids; protected in Australia, an invasive pest in New Zealand (introduced 1850s). |
| Stone marten | europe_central | Nocturnal mustelid; lithe climber and roof-jumper; urban populations den in attics and engine bays and are known for chewing car cables and insulation; omnivorous (fruit, small prey, eggs). Not native to Britain, so not listed for `uk_ireland`. |
| Eastern grey squirrel | na_east, na_west, uk_ireland | Diurnal tree squirrel; scatter-hoards nuts and deceives watching observers; builds dreys; raids bird feeders and gnaws into roof spaces. Introduced to Britain/Ireland (1870s+) and the Pacific North-west. |
| Striped skunk | na_east, na_west | Nocturnal omnivore; digs for grubs, reuses burrows and dens under decks and sheds; warns with a stomp and raised tail before spraying; poor sight, good smell and hearing. |
| European hedgehog | uk_ireland, europe_central, nz | Nocturnal insectivore; curls into a ball for defence; travels about 1–2 km a night through ~13 cm fence gaps ("hedgehog highways"); nests in hedges, leaf piles and compost. Introduced to New Zealand in the 1860s. |
| Eurasian badger | uk_ireland, europe_central | Nocturnal, powerful digger living in setts; urban badgers use gardens and sheds' undersides; earthworms are staple food; known for tipping bins and digging under fences. Legally protected in Britain. |
| Common ringtail possum | au_east, au_south | Nocturnal arboreal marsupial; folivore that eats its own caecotrophs; builds dreys in dense shrubs and uses roof voids; prehensile tail carries nest material. |

## Crew-only birds

| Species | Regions | Ecological basis |
|---|---|---|
| Rock pigeon | all seven | Diurnal granivore/scavenger; superb vision and homing ability (basis of the long-distance relay trick); nests on ledges, roof voids and bridges. |
| American crow | na_east, na_west | Diurnal omnivore; recognises individual human faces and remembers threats; drops nuts on roads for cars to crack; mobs predators. |
| Carrion crow | uk_ireland, europe_central | As the American crow: face recognition, nut-dropping, mobbing; wary of people. |
| Herring gull | na_east, uk_ireland, europe_central | Opportunistic coastal/urban scavenger; snatches food from people and watches what they eat; drops shellfish to crack them; roof nesting in towns. |
| Ring-billed gull | na_east, na_west | Inland urban gull that forages at car parks, landfills and fast-food lots; same snatching behaviour. |
| Silver gull | au_east, au_south, nz | Small Australasian gull; urban scavenger at picnic and fish-and-chip spots. |
| Eurasian magpie | uk_ireland, europe_central | Corvid with face recognition and food caching; takes eggs and scraps; folklore says it hoards shiny objects, but experiments found it avoids them, so `carry_shiny_objects` is only a flavour trick. |
| Black-billed magpie | na_west | Western North American corvid; same caching and social intelligence. |
| Australian magpie | au_east, au_south, nz | Highly vocal, recognises individual faces; males swoop as warning at nests in spring (warning only, nobody is hurt in this game); mimics local sounds. Introduced to New Zealand 1860s. |
| Australian white ibis | au_east, au_south | Urban "bin chicken": opportunistic scavenger using long bill to probe bins and bags; city colonies became established in the 1980s onward. |
| Common myna | au_east, au_south, nz | Introduced Asian starling relative; mimics sounds, aggressive cavity competitor, forages for scraps; listed among the worst invasive birds globally (IUCN GISD). |
| Sulphur-crested cockatoo | au_east, au_south | Documented bin-lid opening spreading socially through Sydney suburbs (Klump et al., Science 2021); chews timber; flocks. |
| House sparrow | all seven | Cavity/eave nester closely tied to people; seed and scrap eater; flees dogs and cats. |
| European starling | all seven | Forages lawns for grubs; mimics sounds; roosts in murmurations; introduced to North America, Australia and New Zealand in the 19th century. |

## References

- Animal Diversity Web, University of Michigan Museum of Zoology (species accounts for raccoon, Virginia opossum, striped skunk, grey squirrel, brown rat, red fox, European hedgehog).
- Mammal Society, *Britain's Mammals* and species factsheets (fox, badger, hedgehog, grey squirrel).
- People's Trust for Endangered Species / British Hedgehog Preservation Society: hedgehog range (1–2 km nightly) and 13 cm gap guidance.
- The Australian Museum species pages; Landcare Research NZ (brushtail possum as introduced pest); Victorian Dept. of Environment fauna profiles (ringtail, brushtail possums).
- BTO BirdFacts (UK), Cornell Lab *All About Birds* (North America), BirdLife Australia fact sheets.
- IUCN Global Invasive Species Database (common myna, red fox, European starling).
- Klump et al., "Innovation and geographic spread of a complex foraging culture in an urban parrot", *Science* 2021 (cockatoo bin opening).
- Marzluff et al., "Lasting recognition of threatening people by wild American crows", *Animal Behaviour* 2010 (crow face recognition).
- Birkhead, *The Magpies* (1991); Shephard et al., *Animal Cognition* 2015 (magpies and shiny objects).
- ADAC (German motoring club) annual reports on marten damage to cars; stone marten urban-ecology literature.
- All numeric values are rounded estimates from the sources above and may be tuned for play.

Tricks are things the species plausibly does and are only unlocks, never stat boosts; each trick id in the data
names the observed behaviour above.

Each playable mammal's trick ids are defined in `assets/data/tricks.ron` (sim `tricks`), which records what the
trick unlocks, which abilities and diet the species must really have, and how it is learned. Validation rejects a
trick the species could not plausibly do (no climbing skunk, no latch-opening fox), a trick without a definition,
and any field that is not an interaction unlock. `read_bin_day` is shared by the four bin-raiding scavengers;
it is learned by eating at bins or by watching gulls, crows, pigeons or ibis.
