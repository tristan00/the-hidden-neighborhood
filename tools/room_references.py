import html
import json
import re
import time
import urllib.error
import urllib.parse
import urllib.request
from pathlib import Path

API = "https://commons.wikimedia.org/w/api.php"
AGENT = {"User-Agent": "room-reference-fetcher/0.1"}
OUT = Path(__file__).resolve().parent.parent / "reference" / "rooms"
PER_ROOM = 10
MIMES = {"image/jpeg", "image/png", "image/webp"}
ROOMS = {
    "living": ["Living_rooms"],
    "kitchen": ["Kitchens"],
    "dining": ["Dining_rooms"],
    "bedroom": ["Bedrooms"],
    "bathroom": ["Bathrooms"],
    "hall": ["Entrance_halls", "Foyers", "Corridors"],
    "utility": ["Laundry_rooms"],
    "garage": ["Garages"],
    "attic": ["Attics"],
    "basement": ["Basements", "Cellars"],
    "office": ["Home_offices"],
    "childs_room": ["Children's_rooms"],
    "pantry": ["Pantries"],
}
LICENCE = re.compile(r"(public domain|pd\b.*|cc0.*|cc[ -]by([ -]sa)?([ -]\d.*)?)$", re.I)
AVOID = re.compile(
    r"(mus[eé]|muuseum|skanzen|schloss|kasteel|castell|castle|ch[âa]teau|pala[cz]|palais|palác|hotel|hostel|motel"
    r"|resort|pension|pansiyon|showroom|ausstellung|exhibit|restaurant|canteen|klinik|hospital|th[eé][aâ]t|opera"
    r"|cinema|kino|univers|school|schule|gimn|church|kirche|abbey|abbaye|cathedr|monast|prison|bunker|station"
    r"|airport|embassy|parliament|capitol|library|biblio|laundromat|histor|heritage|century|memorial|manor|royal"
    r"|mansion|hacienda|dollhouse|miniatur|poster|advert|drawing|painting|engraving|illustration|sketch|diagram"
    r"|render|exterior|fa[cç]ade|design|screenshot|logo|banner|schiff|lighthouse|shopping|close.?up|close view"
    r"|opern|teat|bundes|kultur|cultur|sports|lobby|konzert|concert|philharm|congress|kongress|convention|rathaus"
    r"|campus|college|institut|ministr|stadium|metro|subway|terminal|clinic|kindergarten|dormitor|student|gymnas"
    r"|a[ck]adem|kloster|klooster|convent|temple|mosque|synagog|gemeinde|kaserne|barracks|fabrik|factory|archiv"
    r"|laborator|botani|playpad|play area|500px|unsplash|aircraft|embraer|monument|denkmal|urbex|abandon|ruin"
    r"|bathroom renovation|(?-i:[A-Z][\w'’]+[ -](Hall|House|Haus|Hof|Park)\b))"
    r"|\b(plan|model|3d|ship|boat|train|amtrak|navy|army|military|camp|office building|sales office|city hall"
    r"|town hall|centre|center|roman|people|portrait|selfie|woman|man|men|girl|boy|person|couple|mother|chef"
    r"|individual|hands?|cats?|dogs?|rabbits?|engine|steering|dashboard|mirror|tire|alternator|bolts|restoration"
    r"|junkyard|workshop|maintenance|towing|accident|bus|vintage|classic|cooking|chopping|chopped|baking|cookies"
    r"|simmering|desserts?|cake|cup|coffee|clock|oper|bank|mall|court|tower|plaza|arena|arts|fort|fresh|fruits?"
    r"|badkamer\w*|inn|suites?|luxo|hackathon|market|harbou?r|dam|ghost town|shed)\b",
    re.I,
)
PREFER = re.compile(
    r"\b((?-i:home|house)|apartments?|flat|residential|residence|domestic|condo|bungalow|wohnung|wohnhaus"
    r"|hausflur|appartement|my|our|mon|ma|mi|mein|meine|unser|casa|lived|rented|front door|tenement|kamienicy"
    r"|multi-family|detached|garagem|garage with|in (a |the )?garage)\b",
    re.I,
)
STRICT = {"Foyers", "Corridors", "Cellars", "Garages"}
RECENT = re.compile(r"\b(199|20\d)\d\b")
SKIP = {
    "File:\"แสงอุ่น\" Sir Terry Leahy ผู้บริหาร Tesco - Flickr - Abhisit Vejjajiva.jpg",
    "File:(Digimax V6 - Kenox V6) - panoramio.jpg",
    "File:-i---i- (53748634061).jpg",
    "File:20220619 Old spice.jpg",
    "File:2023-07-30 Vogtsbauernhof Ortenauhaus 006.jpg",
    "File:24 Pesula Jyväskylä.jpg",
    "File:26. juli kjellerlem.jpg",
    "File:58 vos.jpg",
    "File:A Bedroom with a wooden bed.jpg",
    "File:Aava tifora.jpg",
    "File:After the Restore cleared everything out. (25197161811).jpg",
    "File:Ahwahnee Dining Room.JPG",
    "File:Another Accidental Image - Flickr - Dennis S. Hurd.jpg",
    "File:Armatur Tara (Dornbracht).jpg",
    "File:Arnaga - SàM.jpg",
    "File:Attic bedroom.jpg",
    "File:Azpira.jpg",
    "File:BATHROOM.jpg",
    "File:Banio en reformas.jpeg",
    "File:Basement apartment.jpg",
    "File:Basement of Lawang Sewu 2011.JPG",
    "File:Bath Caddy, Bamboo .jpg",
    "File:Bathroom - Flickr - peganum (3).jpg",
    "File:Bathroom 0010000.png",
    "File:Bathroom 04-02-2021.jpg",
    "File:Bathroom Floor Tile.jpg",
    "File:Bathroom Number London Cheerberry.jpg",
    "File:Bathroom decoration (15988343532).jpg",
    "File:Bathroom in grocery store.jpg",
    "File:Behind the scenes of the kitchen - the very packed larder - Flickr - muffinn.jpg",
    "File:Bennogasse 24 Wien Stiegeneingang im Hof Lüftung und Feuchtehaushalt von Kellerräumen 2025-08-18.jpg",
    "File:Bennogasse 24 Wien Stiegeneingang im Hof Lüftung und Feuchtehaushalt von Kellerräumen nah 2025-08-18.jpg",
    "File:Best time past... (37374991564).jpg",
    "File:Blessings of Hope, Mayo.jpg",
    "File:Bloch-Arbeitszimmer.jpg",
    "File:COMEDOR.jpg",
    "File:Calle de París, agosto de 2014.JPG",
    "File:Casa Vicens Antoni Gaudì.jpg",
    "File:Cathering.jpg",
    "File:Chambre \"d'enfants\" de l'appartement témoin Perret au Havre.JPG",
    "File:Changelings Here.jpg",
    "File:Cliché 2.jpg",
    "File:Collapsed basement.jpg",
    "File:Computer room.jpg",
    "File:Container storage at a kitchen pantry with different types of food items in jars and bottles at home.jpg",
    "File:Corredor de acesso aos WCs da Casa mortuária de Santa Comba da VIlariça.jpg",
    "File:Corumbus Avenue (3962649554).jpg",
    "File:Creative kitchen space with chalkboard fridge and festive decorations inviting ideas and whimsy.jpg",
    "File:Cyber Kowloon Walled City - 08. Kowloon nymph rests in apartment - Warehouse Kawasaki, 2014-06-02 (by Ken OHYAMA) - doll blurred.jpg",
    "File:Dining Room (3040434748).jpg",
    "File:Dining hall 1.jpg",
    "File:Dining room inside Sally Borden Building (3036712589).jpg",
    "File:Dining room inside Sally Borden Building (3036730945).jpg",
    "File:EU-EE-Tallinn-LAS-Pae-Garage door.JPG",
    "File:Empty Wall in Living Room.jpg",
    "File:Empty dining room (4103506904).jpg",
    "File:Ensayo con Nahuel @ GAP Guillermo Alonso Prado 2013.jpg",
    "File:Eraser image.jpg",
    "File:Esporles. La Granja. Bugaderia.jpg",
    "File:Evia Interiores Comedor.jpg",
    "File:Exceed home group parallax kitchen.jpg",
    "File:Faon003.jpg",
    "File:Freds Auto Rehab (7974597938).jpg",
    "File:GOD oficina.jpg",
    "File:Garagem.JPG",
    "File:Garagem.jpg",
    "File:Garden Apartments Interior Oak Ridge 1949 (9465986998).jpg",
    "File:Gfp-hallway.jpg",
    "File:Gfp-lit-hallway.jpg",
    "File:Goethe Weimar 675.jpg",
    "File:Hallway insulation.jpg",
    "File:HauptstrLustorf.jpg",
    "File:In the basement (6) (26999930871).jpg",
    "File:Interior Casa de Dos Pisos.jpg",
    "File:International house in Yanoon.jpg",
    "File:Israel Batch 3 (179).JPG",
    "File:Israel Batch 3 (180).JPG",
    "File:Kaprálův Mlýn, 2022 (08).jpg",
    "File:Kellerladen in einer Gasse, Bern, Schweiz - panoramio.jpg",
    "File:Kitchen preparation with plastic covering before renovation work starts in a home setting.jpg",
    "File:Kjellerlemmen.jpg",
    "File:Leroy Merlin à Massy le 9 avril 2017 - 53.jpg",
    "File:Living room in the house of Pyotr Kalmykov at Sirotski Dom complex in Gorelovka, Georgia.jpg",
    "File:MCV 800 IAA 2016 (10) Travelarz.JPG",
    "File:Ma On Shan Waterfront Promenade Washroom 2010.jpg",
    "File:Ma maison du village.jpg",
    "File:Manufactured house 2.jpg",
    "File:Marienplatz Muenchen Untergeschoss Zugang S und U-Bahn.JPG",
    "File:Mechanic works in garage with car on lift.jpg",
    "File:Mon couloir.jpg",
    "File:Multi-family building (2).jpg",
    "File:N813256.jpg",
    "File:Obraz dětský pokoj.jpg",
    "File:Open door, Gross Mohrdorf (P1090111).jpg",
    "File:Ottawa marriott basement ductwork.jpg",
    "File:Pantry on its way out (25197189741).jpg",
    "File:Parque da Mina - Casa Senhorial 7 - 22.07.2021.jpg",
    "File:Part of our building's Laundry Room - Flickr - JFGryphon.jpg",
    "File:Patio de casa bara decorado.JPG",
    "File:Plas Newydd ( Anglesey ) - Eingangshalle 1.jpg",
    "File:Purpose Uganda.JPG",
    "File:RedCapitalRoomPic.jpg",
    "File:Residential garages; Czechów Lublin.jpg",
    "File:Rudolfinum entrance hall.jpg",
    "File:Schrott Müll Unordnung.jpg",
    "File:Spice rack with letter labels.jpg",
    "File:The Corridor (8479942665).jpg",
    "File:Tradicionalna srpska kuća sa kamenim podrumom, Dobri Potok.jpg",
    "File:Triola 1938 skrobarna a pradelna.jpg",
    "File:Uptown New Orleans home office early 1991 01.jpg",
    "File:Uyt-home.ru-kuhni-na-zakaz-spb.jpg",
    "File:Vacío (8245228188).jpg",
    "File:Waschkessel.JPG",
    "File:Well stocked pantry (13267809744).jpg",
    "File:Wiki WaschhausKl1.jpg",
    "File:Zaguán.jpg",
    "File:Łazienka.jpg",
    "File:В мазето 2.jpg",
    "File:غرفة طفل 02.jpg",
}


def fetch(url):
    for _ in range(5):
        time.sleep(1)
        try:
            with urllib.request.urlopen(urllib.request.Request(url, headers=AGENT)) as response:
                return response.headers.get_content_type(), response.read()
        except urllib.error.HTTPError as error:
            print(f"{error.code} {url[:100]}")
            time.sleep(min(60, int(error.headers.get("Retry-After") or 30)))
    raise SystemExit(f"gave up on {url}")


def api(**params):
    query = urllib.parse.urlencode({"action": "query", "format": "json", **params})
    return json.loads(fetch(f"{API}?{query}")[1]).get("query", {})


def text(meta, key):
    return html.unescape(re.sub(r"<[^>]+>", "", meta.get(key, {}).get("value", ""))).replace("\n", " ").strip()


def wanted(title, info, meta):
    words = " ".join([title, text(meta, "ImageDescription"), text(meta, "Categories")])
    return (
        info.get("mime") in MIMES
        and "/thumb/" in info.get("thumburl", "")
        and LICENCE.match(text(meta, "LicenseShortName"))
        and RECENT.search(text(meta, "DateTimeOriginal"))
        and not AVOID.search(words)
    )


def candidates(categories):
    seen = set(SKIP)
    for category in categories:
        members = api(list="categorymembers", cmtitle=f"Category:{category}", cmtype="file", cmlimit=500)
        titles = [m["title"] for m in members.get("categorymembers", []) if m["title"] not in seen]
        seen.update(titles)
        for start in range(0, len(titles), 50):
            pages = api(
                titles="|".join(titles[start : start + 50]),
                prop="imageinfo",
                iiprop="url|mime|extmetadata",
                iiurlwidth=1024,
            ).get("pages", {})
            for page in sorted(pages.values(), key=lambda p: p["title"]):
                info = page.get("imageinfo", [{}])[0]
                meta = info.get("extmetadata", {})
                preferred = bool(PREFER.search(f"{page['title']} {text(meta, 'ImageDescription')}"))
                if wanted(page["title"], info, meta) and (preferred or category not in STRICT):
                    yield not preferred, page["title"], info, meta


def download(url, path):
    kind, data = fetch(url)
    if kind in MIMES:
        path.write_bytes(data)
    return kind in MIMES


def main():
    sections = []
    for room, categories in ROOMS.items():
        folder = OUT / room
        folder.mkdir(parents=True, exist_ok=True)
        rows = {}
        for _, title, info, meta in sorted(candidates(categories), key=lambda c: c[0]):
            path = folder / re.sub(r"[^\w.-]+", "_", title.removeprefix("File:"))
            if path.exists() or download(info["thumburl"], path):
                author = text(meta, "Artist").replace("|", "/") or "unknown"
                rows[path] = f"| {path.name} | {info['descriptionurl']} | {author} | {text(meta, 'LicenseShortName')} |"
            if len(rows) == PER_ROOM:
                break
        for stale in set(folder.iterdir()) - set(rows):
            stale.unlink()
        print(f"{room}: {len(rows)}")
        sections += [f"## {room}\n", "| File | Commons page | Author | Licence |", "|---|---|---|---|", *rows.values(), ""]
    (OUT / "SOURCES.md").write_text("\n".join(["# Room reference photos (Wikimedia Commons)\n", *sections]), encoding="utf-8")


main()
