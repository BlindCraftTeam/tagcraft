//! TagCraft: the outlines of a map chart's regions. Office saves those it got from its map service
//! in the chart (`cx:geoCache`, [MS-ODRAWXML] §2.24.3.35), as elements or as the same elements packed
//! (`cx:binary`: deflate in base64), so a map is drawn from the file alone.

use std::io::Read;

use base64::Engine;

use crate::xml::{El, parse_counted};

/// Most bytes unpacked from one map.
const MAX_BYTES: u64 = 64 << 20;
/// Most elements read from one map.
const MAX_ELEMENTS: usize = 400_000;
/// Most points of all outlines together.
const MAX_POINTS: usize = 1_500_000;
/// Degrees in one step of a packed point.
const STEP: f64 = 1e-5;

/// Longitude and latitude, degrees.
pub(super) type Place = (f64, f64);

/// One region: its name, and its outlines, holes among them.
#[derive(Debug, Default)]
pub(super) struct Region {
    pub(super) id: String,
    pub(super) name: String,
    /// What kind of place it is: 0 for the largest.
    pub(super) rank: u8,
    pub(super) rings: Vec<Vec<Place>>,
}

/// Where the file says a name of the chart's data is.
#[derive(Debug)]
struct Found {
    /// The names that were looked up, in small letters.
    asked: Vec<String>,
    name: String,
    at: Place,
}

#[derive(Debug, Default)]
pub(super) struct Atlas {
    pub(super) regions: Vec<Region>,
    pub(super) copyrights: Vec<String>,
    found: Vec<Found>,
    /// Which region a place is in.
    within: Vec<(Place, String)>,
}

fn rank(kind: &str) -> u8 {
    // Office writes them with a small letter first; the format's own text with a capital.
    match kind.to_ascii_lowercase().as_str() {
        "planet" | "ocean" | "continent" | "region" | "countryregions" => 0,
        "countryregion" => 1,
        "admindistrict" => 2,
        "admindistrict2" => 3,
        "admindistrict3" => 4,
        "locality" => 5,
        "postalcode" => 6,
        _ => 7,
    }
}

/// A name as it is compared.
fn plain(s: &str) -> String {
    s.trim().to_lowercase()
}

/// A child by its name without a prefix: packed elements may have none.
fn kid<'a>(e: &'a El, name: &str) -> Option<&'a El> {
    e.els().find(|k| k.local() == name)
}

fn degrees(e: &El, name: &str) -> Option<f64> {
    e.attr(name)?.trim().parse::<f64>().ok().filter(|v| v.is_finite() && v.abs() <= 360.0)
}

fn place(e: &El) -> Option<Place> {
    Some((degrees(e, "longitude")?, degrees(e, "latitude")?))
}

/// The points of a ring packed by Bing's point compression: in every number two steps, from the
/// point before, north and east.
pub(super) fn unpack(s: &str) -> Option<Vec<Place>> {
    let (mut out, mut lat, mut lon) = (Vec::new(), 0i64, 0i64);
    let (mut n, mut shift) = (0u64, 0u32);
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'_' => 62,
            b'-' => 63,
            _ => return None,
        };
        if shift > 55 {
            return None;
        }
        n |= u64::from(v & 31) << shift;
        shift += 5;
        if v >= 32 {
            continue;
        }
        // The two numbers were made one by counting along the diagonals of a table.
        let n128 = u128::from(n);
        let mut d = ((((8.0 * n as f64 + 1.0).sqrt() - 1.0) / 2.0).floor().max(0.0)) as u128;
        while d * (d + 1) / 2 > n128 {
            d -= 1;
        }
        while (d + 1) * (d + 2) / 2 <= n128 {
            d += 1;
        }
        let north = (n128 - d * (d + 1) / 2) as i64;
        let east = d as i64 - north;
        let signed = |v: i64| if v % 2 == 0 { v / 2 } else { -(v + 1) / 2 };
        lat += signed(north);
        lon += signed(east);
        if lat.abs() > 9_100_000 || lon.abs() > 72_000_000 {
            return None;
        }
        out.push((lon as f64 * STEP, lat as f64 * STEP));
        (n, shift) = (0, 0);
    }
    (shift == 0).then_some(out)
}

/// The text packed in a `cx:binary`. Office may leave the end of the deflate stream open, so what
/// came out before it ran dry counts.
fn inflate(text: &str) -> Option<Vec<u8>> {
    let clean: Vec<u8> = text.bytes().filter(|b| !b.is_ascii_whitespace() && *b != b'=').collect();
    let raw = base64::engine::general_purpose::STANDARD_NO_PAD.decode(clean).ok()?;
    let open = |from: Box<dyn Read + '_>| {
        let (mut from, mut out, mut part) = (from.take(MAX_BYTES), Vec::new(), vec![0u8; 1 << 16]);
        while let Ok(n) = from.read(&mut part) {
            if n == 0 {
                break;
            }
            out.extend_from_slice(&part[..n]);
        }
        out
    };
    let marked = |v: &[u8]| v.iter().take(64).any(|b| *b == b'<');
    [open(Box::new(flate2::read::DeflateDecoder::new(raw.as_slice()))), open(Box::new(flate2::read::ZlibDecoder::new(raw.as_slice()))), raw.clone()]
        .into_iter()
        .find(|v| marked(v))
}

impl Atlas {
    /// An atlas of regions that don't come from the file.
    pub(super) fn with(regions: Vec<Region>, copyrights: Vec<String>) -> Atlas {
        Atlas { regions, copyrights, ..Atlas::default() }
    }

    /// The outlines saved in a `cx:geography`; `None` when it has none.
    pub(super) fn of(geography: &El) -> Option<Atlas> {
        let mut out = Atlas::default();
        let mut room = MAX_POINTS;
        for cache in geography.els().filter(|k| k.local() == "geoCache") {
            for e in cache.els() {
                if e.local() != "binary" {
                    out.read(e, &mut room, 0);
                    continue;
                }
                let Some(bytes) = inflate(&e.text()) else { continue };
                // The packed elements may stand side by side.
                let text = String::from_utf8_lossy(&bytes);
                let text = text.trim_start_matches('\u{FEFF}').trim_start();
                let body = if text.starts_with("<?") { text.split_once("?>").map_or("", |t| t.1) } else { text };
                let whole = format!(r#"<cx:clear xmlns:cx="http://schemas.microsoft.com/office/drawing/2014/chartex">{body}</cx:clear>"#);
                let source = if bytes.contains(&0) { bytes.as_slice() } else { whole.as_bytes() };
                if let Ok((root, _)) = parse_counted(source, MAX_ELEMENTS) {
                    out.read(&root, &mut room, 0);
                }
            }
        }
        out.regions.sort_by_key(|r| r.rank);
        (!out.regions.is_empty()).then_some(out)
    }

    fn read(&mut self, e: &El, room: &mut usize, deep: usize) {
        match e.local() {
            "geoDataEntityQueryResult" => {
                let kind = kid(e, "geoDataEntityQuery").and_then(|q| q.attr("entityType")).unwrap_or("");
                if let Some(d) = kid(e, "geoData") {
                    self.region(d, rank(kind), room);
                }
            }
            "geoData" => self.region(e, rank(""), room),
            "geoDataPointToEntityQueryResult" => {
                let at = kid(e, "geoDataPointQuery").and_then(place);
                let id = kid(e, "geoDataPointToEntityQuery").and_then(|q| q.attr("entityId"));
                if let (Some(at), Some(id)) = (at, id) {
                    self.within.push((at, id.to_string()));
                }
            }
            "geoLocationQueryResult" => {
                let asked = |q: &El| ["postalCode", "adminDistrict2", "adminDistrict1", "countryRegion"].iter().filter_map(|a| q.attr(a)).map(plain).filter(|s| !s.is_empty()).collect();
                let found = kid(e, "geoLocations").and_then(|l| l.els().find(|l| l.local() == "geoLocation"));
                if let (Some(q), Some(l)) = (kid(e, "geoLocationQuery"), found)
                    && let Some(at) = place(l)
                {
                    self.found.push(Found { asked: asked(q), name: l.attr("entityName").unwrap_or("").to_string(), at });
                }
            }
            _ if deep < 8 => e.els().for_each(|k| self.read(k, room, deep + 1)),
            _ => {}
        }
    }

    fn region(&mut self, d: &El, rank: u8, room: &mut usize) {
        for c in kid(d, "copyrights").into_iter().flat_map(El::els) {
            let c = c.text().trim().chars().take(200).collect::<String>();
            if !c.is_empty() && self.copyrights.len() < 8 && !self.copyrights.contains(&c) {
                self.copyrights.push(c);
            }
        }
        let id = d.attr("entityId").unwrap_or("").to_string();
        if self.regions.iter().any(|r| r.id == id) {
            return;
        }
        let mut r = Region { id, name: d.attr("entityName").unwrap_or("").trim().to_string(), rank, rings: Vec::new() };
        for p in kid(d, "geoPolygons").into_iter().flat_map(El::els) {
            let parts: Vec<&str> = p.attr("pcaRings").unwrap_or("").split(',').map(str::trim).collect();
            // The number of rings comes first.
            let counted = parts.len() > 1 && parts[0].bytes().all(|b| b.is_ascii_digit());
            for ring in parts.iter().skip(usize::from(counted)).filter_map(|p| unpack(p)).filter(|p| p.len() > 2) {
                if ring.len() > *room {
                    return;
                }
                *room -= ring.len();
                r.rings.push(ring);
            }
        }
        if !r.rings.is_empty() {
            self.regions.push(r);
        }
    }

    /// The region of a point of the chart's data: the one the file names (`id`), or the one its
    /// names were found to be in, else one of that name. `names` are its own and those it is part
    /// of (Ohio, United States).
    pub(super) fn region_of(&self, id: &str, names: &[&str]) -> Option<usize> {
        let by_id = |id: &str| self.regions.iter().position(|r| !id.is_empty() && r.id == id);
        if let Some(k) = by_id(id) {
            return Some(k);
        }
        let mut names: Vec<String> = names.iter().map(|n| plain(n)).filter(|n| !n.is_empty()).collect();
        let first = names.first()?.clone();
        names.sort();
        let same = |f: &&Found| {
            let mut asked = f.asked.clone();
            asked.sort();
            asked == names
        };
        // What was asked may have the country that the chart leaves out.
        let part = |f: &&Found| f.asked.first() == Some(&first) && names.iter().all(|n| f.asked.contains(n));
        if let Some(f) = self.found.iter().find(same).or_else(|| self.found.iter().find(part)) {
            let near = |p: &Place| (p.0 - f.at.0).abs() < 1e-6 && (p.1 - f.at.1).abs() < 1e-6;
            let told = self.within.iter().find(|w| near(&w.0)).and_then(|w| by_id(&w.1));
            let named = || self.regions.iter().position(|r| !f.name.is_empty() && plain(&r.name) == plain(&f.name));
            // The smallest that holds the place.
            let around = || self.regions.iter().rposition(|r| r.holds(f.at));
            if let Some(k) = told.or_else(named).or_else(around) {
                return Some(k);
            }
        }
        self.regions.iter().position(|r| plain(&r.name) == first)
    }
}

/// Whether `p` is inside `ring`.
pub(super) fn inside(ring: &[Place], p: Place) -> bool {
    let mut odd = false;
    let Some(mut a) = ring.last().copied() else { return false };
    for &b in ring {
        if (a.1 > p.1) != (b.1 > p.1) && p.0 < (b.0 - a.0) * (p.1 - a.1) / (b.1 - a.1) + a.0 {
            odd = !odd;
        }
        a = b;
    }
    odd
}

/// Twice the area within `ring`, below zero when it turns the other way.
pub(super) fn area(ring: &[Place]) -> f64 {
    let Some(mut a) = ring.last().copied() else { return 0.0 };
    let mut sum = 0.0;
    for &b in ring {
        sum += a.0 * b.1 - b.0 * a.1;
        a = b;
    }
    sum
}

impl Region {
    fn holds(&self, p: Place) -> bool {
        self.rings.iter().filter(|r| inside(r, p)).count() % 2 == 1
    }
}

/// How the round earth is laid flat (`cx:geography/@projectionType`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Flat {
    Mercator,
    Miller,
    Robinson,
    /// A cone: its turn, its constant, and the longitude in its middle.
    Albers { n: f64, c: f64 },
}

/// How far north the maps that grow without end towards the poles go, degrees.
const POLE: f64 = 84.0;

/// Robinson's table, every 5 degrees: how long a parallel is, and how far from the equator.
const ROBINSON: [(f64, f64); 19] = [
    (1.0, 0.0),
    (0.9986, 0.0620),
    (0.9954, 0.1240),
    (0.9900, 0.1860),
    (0.9822, 0.2480),
    (0.9730, 0.3100),
    (0.9600, 0.3720),
    (0.9427, 0.4340),
    (0.9216, 0.4958),
    (0.8962, 0.5571),
    (0.8679, 0.6176),
    (0.8350, 0.6769),
    (0.7986, 0.7346),
    (0.7597, 0.7903),
    (0.7186, 0.8435),
    (0.6732, 0.8936),
    (0.6213, 0.9394),
    (0.5722, 0.9761),
    (0.5322, 1.0),
];

impl Flat {
    /// Albers' cone through two parallels, a sixth in from the map's `south` and `north`; a map
    /// even on both sides of the equator has no cone.
    pub(super) fn albers(south: f64, north: f64) -> Flat {
        let (south, north) = (south.clamp(-89.0, 89.0), north.clamp(-89.0, 89.0));
        let sixth = (north - south) / 6.0;
        let (a, b) = ((south + sixth).to_radians(), (north - sixth).to_radians());
        let n = f64::midpoint(a.sin(), b.sin());
        if n.abs() < 0.05 { Flat::Miller } else { Flat::Albers { n, c: a.cos().powi(2) + 2.0 * n * a.sin() } }
    }

    /// Where a place `lon` degrees east of the map's middle is, to the right and down.
    pub(super) fn at(self, (lon, lat): Place) -> Place {
        let x = lon.to_radians();
        let lat = lat.clamp(-90.0, 90.0);
        match self {
            Flat::Mercator => (x, -lat.clamp(-POLE, POLE).to_radians().tan().asinh()),
            Flat::Miller => (x, -1.25 * (0.8 * lat.to_radians()).tan().asinh()),
            Flat::Robinson => {
                let k = lat.abs() / 5.0;
                let i = (k.floor() as usize).min(17);
                let (a, b, t) = (ROBINSON[i], ROBINSON[i + 1], k - i as f64);
                let (long, far) = (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
                (0.8487 * long * x, -1.3523 * far * lat.signum())
            }
            Flat::Albers { n, c } => {
                let r = (c - 2.0 * n * lat.to_radians().sin()).max(0.0).sqrt() / n;
                let turn = n * x;
                (r * turn.sin(), r * turn.cos())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packed_points_come_out_as_microsofts_example_has_them() {
        let p = unpack("vx1vilihnM6hR7mEl2Q").unwrap();
        let want = [(-110.72522, 35.89431), (-110.72578, 35.89393), (-110.72606, 35.89374), (-110.72662, 35.89337)];
        assert_eq!(p.len(), want.len());
        for (a, b) in p.iter().zip(want) {
            assert!((a.0 - b.0).abs() < 1e-9 && (a.1 - b.1).abs() < 1e-9, "{a:?} {b:?}");
        }
        assert!(unpack("v!").is_none() && unpack("vvvvvvvvvvvvvvvvvvvvvv").is_none() && unpack("v").is_none());
    }

    #[test]
    fn north_is_up_and_east_is_right_however_it_is_laid_flat() {
        for f in [Flat::Mercator, Flat::Miller, Flat::Robinson, Flat::albers(25.0, 50.0), Flat::albers(-50.0, -25.0)] {
            let (o, n, e) = match f {
                Flat::Albers { n, .. } if n < 0.0 => (f.at((0.0, -40.0)), f.at((0.0, -30.0)), f.at((10.0, -40.0))),
                _ => (f.at((0.0, 30.0)), f.at((0.0, 40.0)), f.at((10.0, 30.0))),
            };
            assert!(n.1 < o.1 && e.0 > o.0, "{f:?}");
        }
        assert_eq!(Flat::albers(-30.0, 30.0), Flat::Miller);
    }
}
