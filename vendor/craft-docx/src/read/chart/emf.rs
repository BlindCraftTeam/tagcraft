//! TagCraft: a small writer of Windows metafiles (EMF with EMF+ records, [MS-EMF] and
//! [MS-EMFPLUS]) for what a chart's own items can't hold: colours that let through what is behind
//! them, pictures cut to an outline, and slanted letters. One unit is one point.

use super::PathSeg;

/// Units of a clip path to a point: its corners are whole numbers.
const FINE: f32 = 64.0;

/// How letters are set in a metafile.
pub(super) struct Letters<'a> {
    pub(super) family: &'a str,
    pub(super) size: f32,
    pub(super) bold: bool,
    pub(super) italic: bool,
}

/// The records of a metafile, without its header and end.
#[derive(Default)]
pub(super) struct Emf {
    body: Vec<u8>,
    records: u32,
    /// EMF+ records not yet put in a comment.
    plus: Vec<u8>,
}

/// Red, green, blue and how solid, 0 to 1, as EMF+ writes a colour.
fn argb((r, g, b): (u8, u8, u8), solid: f32) -> u32 {
    let a = (solid.clamp(0.0, 1.0) * 255.0).round() as u32;
    a << 24 | u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b)
}

fn words(v: &[u32]) -> Vec<u8> {
    v.iter().flat_map(|v| v.to_le_bytes()).collect()
}

fn floats(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|v| v.to_le_bytes()).collect()
}

/// The version every EMF+ object begins with.
const VERSION: u32 = 0xDBC0_1002;

impl Emf {
    pub(super) fn new() -> Emf {
        let mut e = Emf::default();
        e.put(0x4001, 0, &words(&[VERSION, 0, 72, 72]));
        e
    }

    pub(super) fn size(&self) -> usize {
        self.body.len() + self.plus.len()
    }

    /// An EMF+ record.
    fn put(&mut self, kind: u16, flags: u16, data: &[u8]) {
        let len = data.len().next_multiple_of(4);
        self.plus.extend(kind.to_le_bytes());
        self.plus.extend(flags.to_le_bytes());
        self.plus.extend((len as u32 + 12).to_le_bytes());
        self.plus.extend((len as u32).to_le_bytes());
        self.plus.extend(data);
        self.plus.resize(self.plus.len() + len - data.len(), 0);
    }

    /// Puts the EMF+ records so far in a comment, so that a plain record may follow.
    fn close(&mut self) {
        if !self.plus.is_empty() {
            let plus = std::mem::take(&mut self.plus);
            let mut data = words(&[plus.len() as u32 + 4, 0x2B46_4D45]);
            data.extend(plus);
            self.raw(70, &data);
        }
    }

    /// A plain EMF record.
    fn plain(&mut self, kind: u32, data: &[u8]) {
        self.close();
        self.raw(kind, data);
    }

    fn raw(&mut self, kind: u32, data: &[u8]) {
        let len = data.len().next_multiple_of(4);
        self.body.extend(words(&[kind, len as u32 + 8]));
        self.body.extend(data);
        self.body.resize(self.body.len() + len - data.len(), 0);
        self.records += 1;
    }

    /// The object of the kind `kind` (2 pen, 3 path, 5 image, 6 font), numbered as its kind is: all
    /// kinds share one row of numbers.
    fn object(&mut self, kind: u16, data: &[u8]) {
        self.put(0x4008, kind << 8 | kind, data);
    }

    fn path(&mut self, segs: &[PathSeg]) {
        let mut pts: Vec<f32> = Vec::with_capacity(segs.len() * 2);
        let mut kinds: Vec<u8> = Vec::with_capacity(segs.len());
        for s in segs {
            match *s {
                PathSeg::Move(x, y) => {
                    pts.extend([x, y]);
                    kinds.push(0);
                }
                PathSeg::Line(x, y) => {
                    pts.extend([x, y]);
                    kinds.push(1);
                }
                PathSeg::Cubic(a, b, c, d, x, y) => {
                    pts.extend([a, b, c, d, x, y]);
                    kinds.extend([3; 3]);
                }
                PathSeg::Close => {
                    if let Some(k) = kinds.last_mut() {
                        *k |= 0x80;
                    }
                }
            }
        }
        let mut data = words(&[VERSION, kinds.len() as u32, 0]);
        data.extend(floats(&pts));
        data.extend(kinds);
        self.object(3, &data);
    }

    pub(super) fn fill(&mut self, segs: &[PathSeg], color: (u8, u8, u8), solid: f32) {
        self.path(segs);
        self.put(0x4014, 0x8003, &words(&[argb(color, solid)]));
    }

    pub(super) fn stroke(&mut self, segs: &[PathSeg], color: (u8, u8, u8), solid: f32, width: f32) {
        self.path(segs);
        let mut pen = words(&[VERSION, 0, 0, 0]);
        pen.extend(floats(&[width]));
        pen.extend(words(&[VERSION, 0, argb(color, solid)]));
        self.object(2, &pen);
        self.put(0x4015, 3, &words(&[2]));
    }

    /// Everything until [`Emf::unclip`] is cut to `segs`.
    pub(super) fn clip(&mut self, segs: &[PathSeg]) {
        self.plain(33, &[]);
        let scale = |k: f32| floats(&[k, 0.0, 0.0, k, 0.0, 0.0]);
        self.plain(35, &scale(1.0 / FINE));
        self.plain(59, &[]);
        let at = |x: f32, y: f32| [x, y].map(|v| ((v * FINE).round() as i32) as u32);
        for s in segs {
            match *s {
                PathSeg::Move(x, y) => self.plain(27, &words(&at(x, y))),
                PathSeg::Line(x, y) => self.plain(54, &words(&at(x, y))),
                PathSeg::Cubic(a, b, c, d, x, y) => {
                    let mut data = words(&[0, 0, 0, 0, 3]);
                    data.extend(words(&[at(a, b), at(c, d), at(x, y)].concat()));
                    self.plain(5, &data);
                }
                PathSeg::Close => self.plain(61, &[]),
            }
        }
        self.plain(60, &[]);
        self.plain(67, &words(&[5]));
        self.plain(35, &scale(1.0));
    }

    pub(super) fn unclip(&mut self) {
        self.plain(34, &words(&[-1i32 as u32]));
    }

    /// The picture the next [`Emf::show`] draws: another metafile.
    pub(super) fn metafile(&mut self, bytes: &[u8]) {
        // 3 says EMF, 1 a WMF with its placeable header.
        let mut data = words(&[VERSION, 2, if bytes.starts_with(&[1, 0, 0, 0]) { 3 } else { 1 }, bytes.len() as u32]);
        data.extend(bytes);
        self.object(5, &data);
    }

    /// The picture the next [`Emf::show`] draws: `w` by `h` dots of red, green, blue and how solid.
    pub(super) fn dots(&mut self, w: u32, h: u32, rgba: &[u8]) {
        let mut data = words(&[VERSION, 1, w, h, w * 4, 0x0026_200A, 0]);
        data.extend(rgba.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0], p[3]]));
        self.object(5, &data);
    }

    pub(super) fn show(&mut self, [x, y, w, h]: [f32; 4]) {
        // A unit other than dots with nothing said of the source is the whole picture.
        let mut data = words(&[0, 0]);
        data.extend(floats(&[0.0, 0.0, 0.0, 0.0, x, y, w, h]));
        self.put(0x401A, 5, &data);
    }

    /// `s` from (`x`, `y`) on its baseline, everything then turned by `turn`.
    pub(super) fn text(&mut self, s: &str, f: &Letters, (x, y): (f32, f32), turn: [f32; 6], color: (u8, u8, u8), solid: f32) {
        let name: Vec<u16> = f.family.encode_utf16().take(100).collect();
        let style = u32::from(f.bold) | u32::from(f.italic) << 1;
        let mut font = words(&[VERSION]);
        font.extend(floats(&[f.size]));
        font.extend(words(&[0, style, 0, name.len() as u32]));
        font.extend(name.iter().flat_map(|c| c.to_le_bytes()));
        self.object(6, &font);
        let units: Vec<u16> = s.encode_utf16().collect();
        let mut data = words(&[argb(color, solid), 5, 1, units.len() as u32]);
        data.extend(units.iter().flat_map(|c| c.to_le_bytes()));
        data.extend(units.iter().flat_map(|_| floats(&[x, y])));
        data.extend(floats(&turn));
        self.put(0x4036, 0x8006, &data);
    }

    /// The whole file, `w` by `h` points.
    pub(super) fn done(mut self, w: f32, h: f32) -> Vec<u8> {
        self.put(0x4002, 0, &[]);
        self.close();
        let mm = |v: f32| (f64::from(v) * 2540.0 / 72.0).round() as u32;
        let (pw, ph) = (w.ceil() as u32, h.ceil() as u32);
        let total = 108 + self.body.len() as u32 + 20;
        let mut out = words(&[1, 108, 0, 0, pw, ph, 0, 0, mm(w), mm(h), 0x464D_4520, 0x1_0000, total, self.records + 2, 1, 0, 0, 0]);
        // A device of 72 dots to the inch, so that a dot is a point.
        out.extend(words(&[72_000, 72_000, 25_400, 25_400, 0, 0, 0, 25_400_000, 25_400_000]));
        out.extend(self.body);
        out.extend(words(&[14, 20, 0, 16, 20]));
        out
    }
}
