//! TagCraft: the outlines a map chart is drawn with when its file has none (Office asks its map
//! service for them then): Natural Earth's countries, states and provinces, and the counties of the
//! United States, as `vendor/natural-earth/make.py` packs them. Only names tell which are meant.

use std::collections::HashMap;
use std::io::Read;
use std::sync::OnceLock;

use super::geo::{Place, Region};

static PACKED: &[u8] = include_bytes!("../../../../natural-earth/atlas.bin");

/// Degrees in one step of a line.
const STEP: f64 = 1e-3;
/// The layers, from the largest regions to the smallest: under a country come its lands (Scotland),
/// its regions (Lombardy) and its states or provinces.
const CONTINENT: u8 = 0;
const COUNTRY: u8 = 1;
const STATE: u8 = 4;
const COUNTY: u8 = 5;
/// The layers in the order they are taken when they know as many names.
const ORDER: [u8; 6] = [COUNTRY, STATE, 2, 3, COUNTY, CONTINENT];

struct Part {
    layer: u8,
    /// The region it is part of.
    of: Option<usize>,
    name: String,
    /// What it is called in many languages, without marks and spaces.
    names: Vec<String>,
    /// Lines, each its number twice, and one more when it runs the other way.
    rings: Vec<Vec<usize>>,
}

struct World {
    marks: HashMap<char, String>,
    lines: Vec<Vec<Place>>,
    parts: Vec<Part>,
    named: HashMap<String, Vec<usize>>,
}

struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn number(&mut self) -> Option<usize> {
        let (mut n, mut shift) = (0usize, 0);
        loop {
            let (b, rest) = self.0.split_first()?;
            self.0 = rest;
            n |= usize::from(b & 127) << shift;
            shift += 7;
            if b & 128 == 0 {
                return Some(n);
            }
            if shift > 28 {
                return None;
            }
        }
    }

    fn step(&mut self) -> Option<i64> {
        let n = self.number()? as i64;
        Some(if n % 2 == 0 { n / 2 } else { -(n + 1) / 2 })
    }

    fn string(&mut self) -> Option<String> {
        let n = self.number()?;
        let (s, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        String::from_utf8(s.to_vec()).ok()
    }

    fn list<T>(&mut self, mut one: impl FnMut(&mut Self) -> Option<T>) -> Option<Vec<T>> {
        (0..self.number()?).map(|_| one(self)).collect()
    }

    fn world(&mut self) -> Option<World> {
        let marks = self.list(|r| Some((r.string()?.chars().next()?, r.string()?)))?.into_iter().collect();
        let lines = self.list(|r| {
            let (mut x, mut y) = (0i64, 0i64);
            r.list(|r| {
                x += r.step()?;
                y += r.step()?;
                Some((x as f64 * STEP, y as f64 * STEP))
            })
        })?;
        let parts = self.list(|r| {
            let layer = r.number()? as u8;
            Some(Part { layer, of: r.number()?.checked_sub(1), name: r.string()?, names: r.list(Self::string)?, rings: r.list(|r| r.list(Self::number))? })
        })?;
        let mut named: HashMap<String, Vec<usize>> = HashMap::new();
        for (k, p) in parts.iter().enumerate() {
            p.names.iter().for_each(|n| named.entry(n.clone()).or_default().push(k));
        }
        Some(World { marks, lines, parts, named })
    }
}

fn world() -> Option<&'static World> {
    static WORLD: OnceLock<Option<World>> = OnceLock::new();
    WORLD
        .get_or_init(|| {
            let mut raw = Vec::new();
            flate2::read::DeflateDecoder::new(PACKED).read_to_end(&mut raw).ok()?;
            Reader(&raw).world()
        })
        .as_ref()
}

/// Words that say what kind of place a name is of.
const KINDS: &[&str] = &[
    "county",
    "parish",
    "borough",
    "state",
    "province",
    "region",
    "district",
    "department",
    "prefecture",
    "oblast",
    "krai",
    "canton",
    "governorate",
    "municipality",
    "territory",
    "republic",
    "land",
    "provincia",
    "departamento",
    "estado",
    "provincie",
    "voivodeship",
    "city",
];

impl World {
    /// The words of a name without their marks, as make.py `fold` has them.
    fn words(&self, name: &str) -> Vec<String> {
        let (mut words, mut word) = (Vec::new(), String::new());
        let mut end = |word: &mut String| {
            if !word.is_empty() {
                words.push(match std::mem::take(word).as_str() {
                    "st" => "saint".to_string(),
                    "ste" => "sainte".to_string(),
                    w => w.to_string(),
                });
            }
        };
        for c in name.chars().take(200).flat_map(char::to_lowercase) {
            match c {
                '&' => {
                    end(&mut word);
                    word.push_str("and");
                    end(&mut word);
                }
                '.' => {}
                _ if self.marks.contains_key(&c) => word.push_str(&self.marks[&c]),
                _ if c.is_whitespace() || c.is_ascii_punctuation() || ('\u{A0}'..='\u{BF}').contains(&c) || ('\u{2010}'..='\u{203F}').contains(&c) => end(&mut word),
                _ => word.push(c),
            }
        }
        end(&mut word);
        if words.len() > 1 && words[0] == "the" {
            words.remove(0);
        }
        words
    }

    /// The regions of a name, with and without the word for their kind.
    fn called(&self, name: &str) -> Vec<usize> {
        let words = self.words(name);
        let of = |w: &[String]| self.named.get(&w.concat()).cloned().unwrap_or_default();
        let whole = of(&words);
        if !whole.is_empty() || words.len() < 2 {
            return whole;
        }
        let kind = |w: &String| KINDS.contains(&w.as_str());
        if words.last().is_some_and(kind) {
            return of(&words[..words.len() - 1]);
        }
        if kind(&words[0]) {
            let rest = &words[1..];
            return of(if rest.len() > 1 && matches!(rest[0].as_str(), "of" | "de" | "di" | "do" | "van") { &rest[1..] } else { rest });
        }
        whole
    }

    /// The regions that `k` is part of, itself first.
    fn above(&self, k: usize) -> impl Iterator<Item = usize> + '_ {
        std::iter::successors(Some(k), |k| self.parts[*k].of).take(6)
    }

    /// What the names of a point may mean: its own, and those it is part of where they are known.
    fn meant(&self, names: &[&str]) -> Vec<usize> {
        let Some(own) = names.first() else { return Vec::new() };
        let mut all = self.called(own);
        let mut part_of: Vec<&str> = names[1..].to_vec();
        if all.is_empty()
            && let Some((first, rest)) = own.split_once(',')
        {
            all = self.called(first);
            part_of.extend(rest.split(','));
        }
        for outer in part_of {
            let outer = self.called(outer);
            let within: Vec<usize> = all.iter().copied().filter(|k| self.above(*k).any(|a| outer.contains(&a))).collect();
            if !within.is_empty() {
                all = within;
            }
        }
        all
    }

    fn rings(&self, k: usize) -> Vec<Vec<Place>> {
        let ring = |r: &Vec<usize>| {
            let mut out: Vec<Place> = Vec::new();
            for line in r {
                let Some(points) = self.lines.get(line / 2) else { continue };
                // Each line starts where the one before it ends.
                if line % 2 == 0 { out.extend(&points[..points.len().saturating_sub(1)]) } else { out.extend(points.iter().skip(1).rev()) }
            }
            out
        };
        self.parts[k].rings.iter().map(ring).filter(|r| r.len() > 2).collect()
    }
}

/// The regions to draw for points of these names, and which is whose. `view` is the part of the
/// world the file asks for, `home` the country whose names come first. `None` when fewer than half
/// of the names are known: towns and postal codes have no outlines here.
pub(super) fn regions(points: &[Vec<&str>], view: Option<&str>, home: Option<&str>) -> Option<(Vec<Region>, Vec<Option<usize>>)> {
    let w = world()?;
    let meant: Vec<Vec<usize>> = points.iter().map(|names| w.meant(names)).collect();
    let given = points.iter().filter(|n| n.first().is_some_and(|n| !n.trim().is_empty())).count();
    // Georgia among states is the state: the layer that knows the most names is the one meant.
    let mut known = [0usize; ORDER.len()];
    for m in &meant {
        (0..known.len()).filter(|l| m.iter().any(|k| usize::from(w.parts[*k].layer) == *l)).for_each(|l| known[l] += 1);
    }
    let best = ORDER.into_iter().rev().map(usize::from).max_by_key(|l| known[*l])?;
    if given == 0 || known[best] == 0 {
        return None;
    }
    // Of states with one name, the one in the country that most of the others are in.
    let mut votes: HashMap<usize, usize> = HashMap::new();
    for m in &meant {
        let mut outer: Vec<usize> = m.iter().filter(|k| usize::from(w.parts[**k].layer) == best).flat_map(|k| w.above(*k).skip(1)).collect();
        outer.sort_unstable();
        outer.dedup();
        outer.into_iter().for_each(|o| *votes.entry(o).or_default() += 1);
    }
    let at_home: Vec<usize> = home.map(|h| w.called(h)).unwrap_or_default();
    let liking = |k: usize| {
        let outer: Vec<usize> = w.above(k).skip(1).collect();
        let most = outer.iter().map(|o| votes.get(o).copied().unwrap_or(0)).sum::<usize>();
        (usize::from(w.parts[k].layer) == best, most, outer.iter().any(|o| at_home.contains(o)), std::cmp::Reverse(k))
    };
    let chosen: Vec<Option<usize>> = meant.iter().map(|m| m.iter().copied().max_by_key(|k| liking(*k))).collect();
    if chosen.iter().flatten().count() * 2 < given {
        return None;
    }

    let has = |k: usize| chosen.contains(&Some(k));
    let same = |f: fn(&World, usize) -> Option<usize>| {
        let mut all: Vec<Option<usize>> = chosen.iter().flatten().map(|k| f(w, *k)).collect();
        all.sort_unstable();
        all.dedup();
        all
    };
    let continents = same(|w, k| w.above(k).find(|a| w.parts[*a].layer == CONTINENT));
    // The states of the countries, and the counties of the states, that have a point.
    let homes = same(|w, k| w.parts[k].of);
    // States and counties stand alone unless the file says otherwise.
    let countries = matches!(view, Some("world" | "countryRegionList")) || best <= usize::from(COUNTRY);
    let all_of_them = view == Some("world") || (countries && continents.len() > 1);
    let shown = |k: usize| {
        let p = &w.parts[k];
        if has(k) {
            return true;
        }
        if view == Some("dataOnly") {
            return false;
        }
        match p.layer {
            COUNTRY if best != usize::from(CONTINENT) => countries && (all_of_them || continents.contains(&p.of)),
            CONTINENT => best == usize::from(CONTINENT),
            l => usize::from(l) == best && p.of.is_some() && homes.contains(&p.of),
        }
    };
    let mut drawn: Vec<usize> = (0..w.parts.len()).filter(|k| shown(*k)).collect();
    drawn.sort_by_key(|k| w.parts[*k].layer);
    let of_point = chosen.iter().map(|c| c.and_then(|c| drawn.iter().position(|d| *d == c))).collect();
    let regions = drawn
        .iter()
        .map(|k| {
            let p = &w.parts[*k];
            let rank = match p.layer {
                CONTINENT | COUNTRY => p.layer,
                COUNTY => 3,
                _ => 2,
            };
            Region { id: String::new(), name: p.name.clone(), rank, rings: w.rings(*k) }
        })
        .collect();
    Some((regions, of_point))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(points: &[&[&str]], view: Option<&str>) -> Option<(Vec<Region>, Vec<Option<usize>>)> {
        regions(&points.iter().map(|p| p.to_vec()).collect::<Vec<_>>(), view, None)
    }

    /// The middles of the regions of `points`, whole degrees.
    fn middles(points: &[&[&str]]) -> Vec<(i32, i32)> {
        let (regions, at) = of(points, None).unwrap();
        at.iter()
            .map(|k| {
                let ring = regions[k.unwrap()].rings.iter().max_by(|a, b| super::super::geo::area(a).abs().total_cmp(&super::super::geo::area(b).abs())).unwrap();
                let (x, y) = ring.iter().fold((0.0, 0.0), |s, p| (s.0 + p.0, s.1 + p.1));
                ((x / ring.len() as f64) as i32, (y / ring.len() as f64) as i32)
            })
            .collect()
    }

    fn near(a: (i32, i32), b: (i32, i32)) -> bool {
        (a.0 - b.0).abs() < 8 && (a.1 - b.1).abs() < 8
    }

    #[test]
    fn every_region_has_an_outline_and_a_name_as_names_are_compared() {
        let w = world().unwrap();
        assert!(w.parts.len() > 8000);
        for (k, p) in w.parts.iter().enumerate() {
            assert!(!w.rings(k).is_empty(), "{:?}", p.names.first());
            assert!(!p.names.is_empty() && p.of.is_none_or(|o| w.parts[o].layer < p.layer), "{:?}", p.names);
            for n in &p.names {
                assert_eq!(w.words(n).concat(), *n);
            }
            assert!(w.rings(k).iter().flatten().all(|(x, y)| x.abs() < 541.0 && y.abs() < 90.1));
        }
    }

    #[test]
    fn a_name_is_known_however_it_is_written() {
        let at = |n: &str| middles(&[&[n]])[0];
        for n in ["France", "FRANCE", " france ", "FR", "FRA", "Frankreich", "Francia"] {
            assert!(near(at(n), (2, 46)), "{n}: {:?}", at(n));
        }
        for n in ["Côte d’Ivoire", "Cote d'Ivoire", "Ivory Coast", "Elfenbeinküste"] {
            assert!(near(at(n), (-5, 7)), "{n}: {:?}", at(n));
        }
        assert!(near(at("United States"), at("U.S.A.")) && near(at("São Paulo"), at("State of Sao Paulo")));
        assert!(near(at("日本"), (137, 36)) && near(at("Россия"), at("Russian Federation")));
    }

    #[test]
    fn a_name_of_two_places_is_the_one_that_goes_with_the_others() {
        // the country, then the state
        assert!(near(middles(&[&["Georgia"], &["Armenia"], &["Turkey"]])[0], (43, 42)));
        assert!(near(middles(&[&["Georgia"], &["Ohio"], &["Texas"]])[0], (-83, 32)));
        assert!(near(middles(&[&["CA"], &["DE"], &["NY"], &["TX"]])[0], (-120, 37)));
        assert!(near(middles(&[&["Georgia", "United States"]])[0], (-83, 32)));
        // a county by its state
        let pair = middles(&[&["Butler County", "Ohio"], &["Butler", "Kansas"], &["Butler, Pennsylvania"]]);
        assert!(near(pair[0], (-84, 39)) && near(pair[1], (-97, 38)) && near(pair[2], (-80, 41)), "{pair:?}");
    }

    #[test]
    fn the_view_says_how_much_of_the_world_is_shown() {
        let count = |points: &[&[&str]], view| of(points, view).unwrap().0.len();
        assert_eq!(count(&[&["Ohio"], &["Texas"]], None), 51);
        assert_eq!(count(&[&["Ohio"], &["Texas"]], Some("dataOnly")), 2);
        assert!(count(&[&["Ohio"], &["Texas"]], Some("world")) > 250);
        let europe = count(&[&["France"], &["Spain"]], None);
        assert!((40..70).contains(&europe), "{europe}");
        assert!(count(&[&["France"], &["Japan"]], None) > 200);
        assert_eq!(count(&[&["Butler", "Ohio"]], None), 88);
        assert_eq!(count(&[&["Scotland"], &["Wales"]], None), 4);
    }

    #[test]
    fn lands_across_the_sea_stand_on_their_own() {
        let (regions, at) = of(&[&["France"], &["Norway"], &["Guadeloupe"], &["Réunion"]], None).unwrap();
        let reach = |k: Option<usize>| regions[k.unwrap()].rings.iter().flatten().fold((400.0f64, -400.0f64), |b, p| (b.0.min(p.0), b.1.max(p.0)));
        assert!(reach(at[0]).0 > -6.0 && reach(at[0]).1 < 10.0 && reach(at[1]).0 > 3.0);
        assert!(reach(at[2]).1 < -60.0 && reach(at[3]).0 > 50.0);
    }

    #[test]
    fn neighbours_share_the_line_between_them() {
        let (regions, at) = of(&[&["France"], &["Spain"]], None).unwrap();
        let points = |k: Option<usize>| regions[k.unwrap()].rings.iter().flatten().map(|p| ((p.0 * 1000.0).round() as i64, (p.1 * 1000.0).round() as i64)).collect::<std::collections::HashSet<_>>();
        assert!(points(at[0]).intersection(&points(at[1])).count() > 10);
    }

    #[test]
    fn a_region_across_the_date_line_is_whole() {
        let (regions, at) = of(&[&["Russia"]], None).unwrap();
        let rings = &regions[at[0].unwrap()].rings;
        // its largest outline goes on past 180 degrees, and no side of it runs along that line
        assert!(rings.iter().any(|r| r.iter().any(|p| p.0 < 100.0) && r.iter().any(|p| p.0 > 185.0)));
        assert!(!rings.iter().any(|r| r.windows(2).any(|s| (s[0].0 - 180.0).abs() < 1e-6 && (s[1].0 - 180.0).abs() < 1e-6)));
    }

    #[test]
    fn what_has_no_outline_is_left_to_the_list() {
        assert!(of(&[&["Springfield"], &["12345"]], None).is_none());
        assert!(of(&[], None).is_none() && of(&[&[""]], None).is_none());
        let (_, at) = of(&[&["France"], &["Spain"], &["Atlantis"]], None).unwrap();
        assert!(at[0].is_some() && at[2].is_none());
    }
}
