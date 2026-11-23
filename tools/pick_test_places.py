"""Pick random residential test places for map-source coverage checks.

Each region has a broad list of residential streets (suburbs and inner neighbourhoods of many cities, picked
for spread, not for known data). A seeded random draw takes N per region, so the set is reproducible and not
cherry-picked toward places with good data.

Usage: python tools/pick_test_places.py [SEED] [N_PER_REGION]   draw a new set: region<TAB>query
       python tools/pick_test_places.py --fixed                 the set in use: name<TAB>lat<TAB>lon
"""
import random
import sys

CANDIDATES = {
    "us": [
        "Ridgeview Drive, Plano, Texas", "Indianola Avenue, Columbus, Ohio", "East Medlock Drive, Phoenix, Arizona",
        "Kildaire Farm Road, Cary, North Carolina", "Krameria Street, Denver, Colorado", "NE 85th Street, Seattle, Washington",
        "Cherokee Road, Louisville, Kentucky", "Lyndale Avenue South, Minneapolis, Minnesota", "Glenwood Avenue, Atlanta, Georgia",
        "Bayshore Drive, Tampa, Florida", "West Rosedale Avenue, Fort Worth, Texas", "Fairmount Avenue, Saint Paul, Minnesota",
        "Elm Street, Westfield, New Jersey", "Woodland Avenue, Kansas City, Missouri", "Laurel Avenue, Omaha, Nebraska",
        "South Lincoln Street, Salt Lake City, Utah", "Northeast Klickitat Street, Portland, Oregon", "Maple Avenue, Evanston, Illinois",
        "Belmont Avenue, Albuquerque, New Mexico", "Hampton Road, Richmond, Virginia", "Oak Park Avenue, Berwyn, Illinois",
        "Brookside Drive, Ann Arbor, Michigan", "Cedar Lane, Boise, Idaho", "Pine Street, Burlington, Vermont",
    ],
    "canada": [
        "Rathburn Road West, Mississauga, Ontario", "Gilley Avenue, Burnaby, British Columbia", "Kensington Road NW, Calgary, Alberta",
        "Boulevard Lévesque Est, Laval, Quebec", "Quinpool Road, Halifax, Nova Scotia", "Whyte Avenue, Edmonton, Alberta",
        "Corydon Avenue, Winnipeg, Manitoba", "Glebe Avenue, Ottawa, Ontario", "Main Street East, Hamilton, Ontario",
        "Lakeshore Road, Kelowna, British Columbia", "Rue Fleury Est, Montreal, Quebec", "Broadway Avenue, Saskatoon, Saskatchewan",
        "Oak Bay Avenue, Victoria, British Columbia", "Avenue Road, Toronto, Ontario", "Wonderland Road North, London, Ontario",
    ],
    "australia": [
        "Pacific Highway, Hornsby, New South Wales", "Whitehorse Road, Box Hill, Victoria", "Creek Road, Carina, Queensland",
        "Scarborough Beach Road, Scarborough, Western Australia", "Magill Road, Norwood, South Australia",
        "Northbourne Avenue, Lyneham, Australian Capital Territory", "Sandy Bay Road, Sandy Bay, Tasmania",
        "Parramatta Road, Ashfield, New South Wales", "Burke Road, Camberwell, Victoria", "Logan Road, Mount Gravatt, Queensland",
        "Military Road, Mosman, New South Wales", "Glen Huntly Road, Elsternwick, Victoria", "Stirling Highway, Claremont, Western Australia",
    ],
    "western_europe": [
        "Kendrick Road, Reading, England", "Rue de la Mirette, Nantes, France", "Biltstraat, Utrecht, Netherlands",
        "Dürener Straße, Köln, Germany", "Kortrijksesteenweg, Gent, Belgium", "Calle de Arturo Soria, Madrid, Spain",
        "Griffith Avenue, Dublin, Ireland", "Gloucester Road, Bristol, England", "Avenue Jean Jaurès, Toulouse, France",
        "Amsterdamsestraatweg, Utrecht, Netherlands", "Grindelallee, Hamburg, Germany", "Chaussée de Waterloo, Uccle, Belgium",
        "Rua de Cedofeita, Porto, Portugal", "Wilhelmshöher Allee, Kassel, Germany", "Avenue de la République, Lille, France",
        "Lothian Road, Edinburgh, Scotland", "Badhuisweg, Den Haag, Netherlands", "Leopoldstraße, München, Germany",
        "Carrer de Sants, Barcelona, Spain", "Rue de Neudorf, Luxembourg",
    ],
}


# The draw used for the source-coverage checks (seed 687113357, 4 per region; Albuquerque had no geocoder hit and
# was replaced by a draw with seed 687113358), plus two California addresses from the camera audit. Coordinates:
# Nominatim, first hit. (name, region, lat, lon, query)
TEST_PLACES = [
    ("denver", "us", 39.719090, -104.915643, "Krameria Street, Denver, Colorado"),
    ("saltlake", "us", 40.738814, -111.863906, "South Lincoln Street, Salt Lake City, Utah"),
    ("plano", "us", 33.105727, -96.775019, "Ridgeview Drive, Plano, Texas"),
    ("stpaul", "us", 44.937038, -93.186676, "Fairmount Avenue, Saint Paul, Minnesota"),
    ("hacienda", "us", 37.269222, -121.959948, "575 W Hacienda Ave, Campbell, CA 95008"),
    ("chateau", "us", 37.671922, -121.755560, "1307 Chateau Common, Livermore, CA 94550"),
    ("laval", "canada", 45.573100, -73.673129, "Boulevard Lévesque Est, Laval, Quebec"),
    ("mississauga", "canada", 43.598063, -79.643051, "Rathburn Road West, Mississauga, Ontario"),
    ("toronto", "canada", 43.689313, -79.402550, "Avenue Road, Toronto, Ontario"),
    ("londonon", "canada", 42.982793, -81.292006, "Wonderland Road North, London, Ontario"),
    ("ashfield", "australia", -33.882917, 151.133031, "Parramatta Road, Ashfield, New South Wales"),
    ("mtgravatt", "australia", -27.534726, 153.076179, "Logan Road, Mount Gravatt, Queensland"),
    ("mosman", "australia", -33.824482, 151.239734, "Military Road, Mosman, New South Wales"),
    ("norwood", "australia", -34.914940, 138.637506, "Magill Road, Norwood, South Australia"),
    ("kassel", "western_europe", 51.315404, 9.423282, "Wilhelmshöher Allee, Kassel, Germany"),
    ("reading", "western_europe", 51.447448, -0.963666, "Kendrick Road, Reading, England"),
    ("denhaag", "western_europe", 52.104264, 4.297461, "Badhuisweg, Den Haag, Netherlands"),
    ("lille", "western_europe", 50.654257, 3.085150, "Avenue de la République, Lille, France"),
]


def main():
    if "--fixed" in sys.argv:
        for name, _, lat, lon, _ in TEST_PLACES:
            print(f"{name}	{lat}	{lon}")
        return
    seed = int(sys.argv[1]) if len(sys.argv) > 1 else random.SystemRandom().randrange(1 << 30)
    n = int(sys.argv[2]) if len(sys.argv) > 2 else 4
    rng = random.Random(seed)
    print(f"# seed {seed}, {n} per region")
    for region, cands in CANDIDATES.items():
        for q in rng.sample(cands, min(n, len(cands))):
            print(f"{region}\t{q}")


if __name__ == "__main__":
    main()
