#!/usr/bin/env python3
"""Makes atlas.bin, the outlines TagCraft draws a map chart with when the Word file has none.

usage: python3 make.py DIR OUT, DIR holding three files of Natural Earth's geojson folder under these names:
  countries.geojson  ne_50m_admin_0_countries.geojson
  states.geojson     ne_10m_admin_1_states_provinces.geojson
  counties.geojson   ne_10m_admin_2_counties.geojson

Neighbours share their borders, so these are cut where three regions meet, thinned once, and named by
the regions on both sides. The file, deflated; numbers are varints, signed ones zigzag:
  letters with a mark and what they are without it: count, then for each two strings
  lines: count, then for each the number of points and the points, each from the one before, in
         thousandths of a degree, east and north
  regions: count, then for each its layer, the region it is part of (0 for none, else its number and
         one), its name, its names without marks, and its rings, each a list of lines (number * 2, and one more when turned)
A string is its length in bytes and its UTF-8; a list is its length and its members.
"""
import collections
import json
import math
import re
import sys
import unicodedata
import zlib

CONTINENT, COUNTRY, UNIT, REGION, STATE, COUNTY = range(6)
GRID = 1000

# Names people write that Natural Earth doesn't have, by its three letters.
ALSO = {
    "USA": ["USA", "U.S.A.", "US", "U.S.", "America", "United States"],
    "GBR": ["UK", "U.K.", "GB", "Great Britain", "Britain"],
    "RUS": ["Russian Federation"], "KOR": ["Republic of Korea", "Korea", "Korea, South", "Korea, Republic of"],
    "PRK": ["DPRK", "Korea, North", "Democratic People's Republic of Korea"], "CIV": ["Ivory Coast", "Cote d'Ivoire"],
    "CZE": ["Czech Republic", "Czechia"], "MMR": ["Burma", "Myanmar (Burma)"], "SWZ": ["Swaziland", "Eswatini"],
    "MKD": ["Macedonia", "North Macedonia"], "NLD": ["Holland", "The Netherlands"], "CPV": ["Cape Verde", "Cabo Verde"],
    "TLS": ["East Timor", "Timor-Leste"], "COD": ["DRC", "DR Congo", "Congo (DRC)", "Congo, Democratic Republic of the", "Democratic Republic of Congo", "Congo-Kinshasa"],
    "COG": ["Congo", "Republic of the Congo", "Congo-Brazzaville"], "TUR": ["Turkey", "Turkiye"], "ARE": ["UAE", "U.A.E."],
    "VAT": ["Vatican", "Vatican City", "Holy See"], "PSX": ["Palestine", "State of Palestine", "Palestinian Authority", "West Bank and Gaza"],
    "HKG": ["Hong Kong", "Hong Kong SAR"], "MAC": ["Macau", "Macao", "Macao SAR"], "SYR": ["Syrian Arab Republic"],
    "IRN": ["Iran, Islamic Republic of", "Iran (Islamic Republic of)"], "LAO": ["Laos", "Lao PDR", "Lao People's Democratic Republic"],
    "VNM": ["Viet Nam"], "BRN": ["Brunei", "Brunei Darussalam"], "TZA": ["Tanzania", "United Republic of Tanzania"],
    "FSM": ["Micronesia"], "MDA": ["Moldova", "Republic of Moldova"], "BOL": ["Bolivia", "Bolivia (Plurinational State of)"],
    "VEN": ["Venezuela", "Venezuela (Bolivarian Republic of)"], "BHS": ["Bahamas", "The Bahamas"], "GMB": ["Gambia", "The Gambia"],
    "SSD": ["South Sudan"], "CAF": ["Central African Republic"], "DOM": ["Dominican Republic"], "TWN": ["Taiwan"], "CHN": ["China", "PRC"],
    "BIH": ["Bosnia", "Bosnia and Herzegovina"], "SRB": ["Serbia"], "STP": ["Sao Tome and Principe"],
}
# Lands across the sea that maps show on their own, though Natural Earth has them in their country: where
# they are (west, south, east, north), their continent, and the ISO codes of their states.
APART = [
    ("FRA", (-56, 1, -50, 7), "South America", ["FR-GF"], ["French Guiana", "GF", "GUF", "Guyane", "Guyana Francesa", "Französisch-Guayana"]),
    ("FRA", (-62, 15.7, -60.9, 17), "North America", ["FR-GP"], ["Guadeloupe", "GP", "GLP"]),
    ("FRA", (-62, 14, -60, 15.6), "North America", ["FR-MQ"], ["Martinique", "MQ", "MTQ"]),
    ("FRA", (55, -22, 57, -20), "Africa", ["FR-RE"], ["Réunion", "RE", "REU", "La Réunion"]),
    ("FRA", (44, -14, 46, -12), "Africa", ["FR-YT"], ["Mayotte", "YT", "MYT"]),
    ("NLD", (-70, 11, -62, 19), "North America", ["NL-BQ1", "NL-BQ2", "NL-BQ3"], ["Caribbean Netherlands", "BQ", "BES", "Bonaire, Sint Eustatius and Saba", "Bonaire"]),
    ("NOR", (-10, 70.5, 36, 82), "Europe", ["NO-21"], ["Svalbard and Jan Mayen", "SJ", "SJM", "Svalbard"]),
]
# What people call the parts of these countries are its states; their groups have no outline in Office.
NO_GROUPS = {"USA", "CAN"}


def marks():
    """Letters with a mark, and what stands for them."""
    own = {"ß": "ss", "æ": "ae", "œ": "oe", "ø": "o", "ł": "l", "đ": "d", "ð": "d", "þ": "th", "ı": "i", "ħ": "h", "ŋ": "n", "ə": "e", "ʻ": "", "ʼ": "", "’": "", "‘": "", "'": "", "`": "", "ʾ": "", "ʿ": "", "ˈ": ""}
    for code in [*range(0xC0, 0x250), *range(0x370, 0x530), *range(0x1E00, 0x2000)]:
        c = chr(code)
        if c != c.lower():
            continue
        bare = "".join(k for k in unicodedata.normalize("NFD", c) if not unicodedata.combining(k))
        if bare != c and bare and c not in own:
            own[c] = bare
    own.update({chr(k): "" for k in range(0x300, 0x370)})
    return own


MARKS = marks()
WORDS = {"&": "and", "st": "saint", "ste": "sainte"}


def fold(name):
    """A name as it is compared; geo.rs `words` does the same."""
    flat = "".join(MARKS.get(c, c) for k in name.lower() for c in MARKS.get(k, k))
    parts = [p for p in re.split(r"[\s!-%'-/:-@\[-`{-~\u00A0-\u00BF\u2010-\u203F]+", flat.replace("&", " & ").replace(".", "")) if p]
    if len(parts) > 1 and parts[0] == "the":
        parts = parts[1:]
    return "".join(WORDS.get(p, p) for p in parts)


def rings_of(feature):
    g = feature["geometry"]
    for polygon in [g["coordinates"]] if g["type"] == "Polygon" else g["coordinates"]:
        for ring in polygon:
            out = []
            for p in ring:
                q = (round(p[0] * 1e5), round(p[1] * 1e5))
                if not out or out[-1] != q:
                    out.append(q)
            if len(out) > 1 and out[0] == out[-1]:
                out.pop()
            if len(out) > 2:
                yield out


def joined(edges):
    """Rings from the edges left when those that run both ways are taken out."""
    after = collections.defaultdict(list)
    left = set(edges)
    for a, b in edges:
        if (b, a) not in left:
            after[a].append(b)
    rings = []
    while after:
        start = next(iter(after))
        ring, at = [start], start
        while True:
            nexts = after[at]
            to = nexts.pop()
            if not nexts:
                del after[at]
            if to == start or to not in after:
                break
            ring.append(to)
            at = to
        if len(ring) > 2:
            rings.append(ring)
    return rings


def over_the_date_line(rings):
    """A region cut in two at 180 degrees made one again."""
    edge = 180 * 100000
    east = [r for r in rings if any(p[0] >= edge - 5 for p in r)]
    west = [r for r in rings if any(p[0] <= 5 - edge for p in r)]
    if not east or not west or min(p[1] for r in rings for p in r) < -6000000:
        return rings
    rest = [r for r in rings if r not in east and r not in west]
    touched = [[(edge if abs(p[0] - edge) <= 5 else p[0], p[1]) for p in r] for r in east]
    touched += [[(edge if abs(p[0] + edge) <= 5 else p[0] + 2 * edge, p[1]) for p in r] for r in west]
    edges = []
    stops = sorted({p[1] for r in touched for p in r if p[0] == edge})
    for r in touched:
        for a, b in zip(r, r[1:] + r[:1]):
            if a[0] == edge and b[0] == edge:
                between = [s for s in stops if min(a[1], b[1]) <= s <= max(a[1], b[1])]
                if a[1] > b[1]:
                    between.reverse()
                edges += [((edge, s), (edge, t)) for s, t in zip(between, between[1:])]
            else:
                edges.append((a, b))
    return rest + joined(edges)


def thin(line, far):
    """Douglas and Peucker's: the points that are `far` or more from the line without them."""
    keep = {0, len(line) - 1}
    wide = math.cos(math.radians(line[len(line) // 2][1] / 1e5)) or 1e-3
    far = far * 1e5
    todo = [(0, len(line) - 1)]
    while todo:
        a, b = todo.pop()
        if b - a < 2:
            continue
        (ax, ay), (bx, by) = line[a], line[b]
        dx, dy = (bx - ax) * wide, by - ay
        size = dx * dx + dy * dy
        most, at = -1.0, a
        for i in range(a + 1, b):
            x, y = (line[i][0] - ax) * wide, line[i][1] - ay
            t = min(1.0, max(0.0, (x * dx + y * dy) / size)) if size else 0.0
            d = (x - t * dx) ** 2 + (y - t * dy) ** 2
            if d > most:
                most, at = d, i
        if most > far * far:
            keep.add(at)
            todo += [(a, at), (at, b)]
    return [line[i] for i in sorted(keep)]


def extent(rings):
    xs, ys = [p[0] for r in rings for p in r], [p[1] for r in rings for p in r]
    return max(max(ys) - min(ys), (max(xs) - min(xs)) * math.cos(math.radians((max(ys) + min(ys)) / 2e5))) / 1e5


def size_of(ring):
    return abs(sum(a[0] * b[1] - b[0] * a[1] for a, b in zip(ring, ring[1:] + ring[:1]))) / 2e10


class Atlas:
    def __init__(self):
        self.lines, self.regions = [], []

    def layer(self, regions):
        """`regions`: layer, part of, names, rings, how far a point may be off. Gives their numbers."""
        beside = collections.defaultdict(set)
        for *_, rings, _ in regions:
            for r in rings:
                for a, b, c in zip(r[-1:] + r[:-1], r, r[1:] + r[:1]):
                    beside[b].add((min(a, c), max(a, c)))
        cuts = {p for p, n in beside.items() if len(n) > 1}
        made, far = {}, collections.defaultdict(lambda: 1e9)
        kept = []
        for layer, part, names, rings, off in regions:
            largest = max(rings, key=size_of)
            out = []
            for r in rings:
                if r is not largest and size_of(r) < (off * 3) ** 2:
                    continue
                at = [i for i, p in enumerate(r) if p in cuts]
                if not at:
                    i = min(range(len(r)), key=lambda i: r[i])
                    r = r[i:] + r[:i]
                    at = [0]
                r = r[at[0]:] + r[:at[0]]
                at = [i - at[0] for i in at] + [len(r)]
                r = r + r[:1]
                ring = []
                for a, b in zip(at, at[1:]):
                    line = tuple(r[a:b + 1])
                    back = line[::-1]
                    turned = back < line
                    key = back if turned else line
                    far[key] = min(far[key], off)
                    ring.append((key, turned))
                out.append(ring)
            kept.append((layer, part, names, out))
        for key, off in far.items():
            if key[0] == key[-1]:
                # A line that ends where it starts is thinned in two halves.
                k = max(range(len(key)), key=lambda i: (key[i][0] - key[0][0]) ** 2 + (key[i][1] - key[0][1]) ** 2)
                points = thin(key[:k + 1], off) + thin(key[k:], off)[1:]
                if len(points) < 4:
                    points = list(key)
            else:
                points = thin(key, off)
            grid = []
            for p in points:
                q = (round(p[0] * GRID / 1e5), round(p[1] * GRID / 1e5))
                if not grid or q != grid[-1]:
                    grid.append(q)
            made[key] = len(self.lines)
            self.lines.append(grid)
        numbers = []
        for layer, part, names, rings in kept:
            numbers.append(len(self.regions))
            self.regions.append((layer, part, names, [[made[k] * 2 + t for k, t in r] for r in rings]))
        return numbers

    def together(self, layer, part, names, members):
        """A region made of others: the lines only one of them has."""
        refs = [ref for m in members for ring in self.regions[m][3] for ref in ring]
        once = collections.Counter(r // 2 for r in refs)
        ends = lambda ref: (self.lines[ref // 2][0], self.lines[ref // 2][-1])[:: -1 if ref % 2 else 1]
        after = collections.defaultdict(list)
        for ref in refs:
            if once[ref // 2] == 1:
                after[ends(ref)[0]].append(ref)
        rings = []
        while after:
            start = next(iter(after))
            ring, at = [], start
            while at in after:
                ref = after[at].pop()
                if not after[at]:
                    del after[at]
                ring.append(ref)
                at = ends(ref)[1]
                if at == start:
                    break
            rings.append(ring)
        self.regions.append((layer, part, names, rings))

    def bytes(self):
        out = bytearray()

        def number(n):
            while n > 127:
                out.append(n & 127 | 128)
                n >>= 7
            out.append(n)

        def string(s):
            s = s.encode()
            number(len(s))
            out.extend(s)

        number(len(MARKS))
        for a, b in sorted(MARKS.items()):
            string(a)
            string(b)
        number(len(self.lines))
        for line in self.lines:
            number(len(line))
            x = y = 0
            for p in line:
                for d in (p[0] - x, p[1] - y):
                    number(d * 2 if d >= 0 else -d * 2 - 1)
                x, y = p
        number(len(self.regions))
        for layer, part, names, rings in self.regions:
            number(layer)
            number(0 if part is None else part + 1)
            string(names[0])
            number(len(names) - 1)
            for n in names[1:]:
                string(n)
            number(len(rings))
            for r in rings:
                number(len(r))
                for ref in r:
                    number(ref)
        return bytes(out)


def named(values):
    """The name of a region, and all its names folded, each once."""
    out = [next(v for v in values if v)]
    for v in values:
        for n in re.split(r"[|;]", v) if isinstance(v, str) else []:
            f = fold(n)
            if f and f != "99" and f not in out[1:]:
                out.append(f)
    return out


def main(folder, to):
    features = lambda f: json.load(open(f"{folder}/{f}.geojson", encoding="utf-8"))["features"]
    atlas = Atlas()
    low = lambda p: {k.lower(): v for k, v in p.items()}
    tongues = lambda p: [p[k] for k in sorted(p) if re.fullmatch(r"name_[a-z]{2,3}", k) and k != "name_len"]

    rows, codes, continents, own_land = [], [], collections.defaultdict(list), {}
    for f in features("countries"):
        p, rings = low(f["properties"]), over_the_date_line(list(rings_of(f)))
        own = ["name", "name_long", "admin", "geounit", "subunit", "brk_name", "formal_en", "name_ciawf", "name_sort", "abbrev", "iso_a2_eh", "iso_a3_eh", "adm0_a3"]
        names = named([p[k] for k in own] + ALSO.get(p["adm0_a3"], []) + tongues(p))
        for of, (w, s, e, n), continent, states, called in APART:
            away = [r for r in rings if of == p["adm0_a3"] and all(w <= q[0] / 1e5 <= e and s <= q[1] / 1e5 <= n for q in r)]
            # the north of Norway is no land across the sea
            away = [r for r in away if of != "NOR" or min(q[1] for q in r) > 7400000 or max(q[0] for q in r) < 0]
            if of == p["adm0_a3"]:
                assert away, called
                rings = [r for r in rings if r not in away]
                codes.append((states[0], continent))
                rows.append((COUNTRY, None, named(called), away, min(0.02, extent(away) / 60)))
                own_land.update({s: states[0] for s in states})
        codes.append((p["adm0_a3"], p["continent"]))
        rows.append((COUNTRY, None, names, rings, min(0.02, extent(rings) / 60)))
    numbers = atlas.layer(rows)
    country = {}
    for (code, continent), n in zip(codes, numbers):
        country[code] = n
        continents[continent].append(n)
    for name, members in continents.items():
        if not name.startswith("Seven"):
            n = len(atlas.regions)
            atlas.together(CONTINENT, None, named([name]), members)
            for m in members:
                atlas.regions[m] = (COUNTRY, n, *atlas.regions[m][2:])

    def parts(file, layer, home, names, over):
        found = [(low(f["properties"]), over_the_date_line(list(rings_of(f)))) for f in features(file)]
        found = [(p, r, home(p)) for p, r in found if r]
        whole = collections.defaultdict(list)
        for _, r, h in found:
            whole[h] += r
        wide = {h: extent(r) for h, r in whole.items()}
        rows = [(layer, h, names(p), r, max(0.0005, min(0.02, wide[h] / over, extent(r) / 40))) for p, r, h in found]
        return [(p, h, n) for (p, _, h), n in zip(found, atlas.layer(rows))]

    own = ["name", "name_alt", "woe_name", "gn_name", "gns_name", "name_local", "iso_3166_2", "postal"]
    states = parts("states", STATE, lambda p: country.get(own_land.get(p["iso_3166_2"], p["adm0_a3"])), lambda p: named([p.get(k) for k in own] + [(p.get("name_alt") or "").replace(",", "|")] + tongues(p)), 1500)
    groups = collections.defaultdict(set)
    for p, h, n in states:
        if h is not None and p["adm0_a3"] not in NO_GROUPS:
            for layer, k in ((REGION, "region"), (UNIT, "geonunit")):
                if p.get(k):
                    groups[h, layer, p[k]].add(n)
    kinds = collections.Counter((h, k) for h, k, _ in groups)
    made = set()
    for (h, layer, name), members in groups.items():
        if kinds[h, layer] > 1 and (h, layer, fold(name)) not in made:
            made.add((h, layer, fold(name)))
            atlas.together(layer, h, named([name, re.sub(r"\s*\(.*", "", name), re.sub(r"\s+Region$", "", name)]), sorted(members))
    us = {p["postal"]: n for p, h, n in states if p["adm0_a3"] == "USA"}
    parts("counties", COUNTY, lambda p: us.get(p["region"]), lambda p: named([p["name"], p["name_alt"], p["name_en"], p["code_local"]]), 1000)

    raw = atlas.bytes()
    packer = zlib.compressobj(9, zlib.DEFLATED, -15)
    packed = packer.compress(raw) + packer.flush()
    open(to, "wb").write(packed)
    print(len(atlas.regions), "regions,", len(atlas.lines), "lines,", sum(map(len, atlas.lines)), "points,", len(raw), "bytes,", len(packed), "packed")
    print("states without a country:", sorted({p["adm0_a3"] for p, h, _ in states if h is None}))


main(*sys.argv[1:])
