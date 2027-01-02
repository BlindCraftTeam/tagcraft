//! Inline pictures: `sprmCPicLocation` → a `PICF` in the Data stream → embedded image bytes
//! ([MS-DOC] §2.9.190 PICF, §1.3.5 Pictures), and the shared store of every picture the
//! document reads (inline and floating).

use std::collections::{BTreeMap, HashMap};
use std::ops::Range;
use std::sync::Arc;

use crate::officeart;

/// `PICF.cbHeader` — the fixed size of the PICF structure.
const CB_HEADER: usize = 0x44;
/// Offsets inside PICF: `PICMID.dxaGoal/dyaGoal/mx/my` start at 28.
const OFF_PICMID: usize = 28;
/// TagCraft: `PICMID.dxaReserved1` and the three after it: in Word 97 files reserved, in Word
/// 6.0/95 files what is cropped off the left, top, right and bottom, in twips of the uncropped size.
const OFF_CROPS: usize = 36;

/// Most distinct pictures one document materialises from the Data stream.
const MAX_PICTURES: usize = 5_000;
/// Most picture bytes one document copies out of the Data stream, all pictures together.
pub(crate) const MAX_MEDIA_BYTES: usize = 256 << 20;
/// Most bytes one document decodes pictures into (metafiles inflated, DIB pixels), charged
/// per attempt whether it succeeds or not: retained media is capped separately, by
/// `MAX_MEDIA_BYTES` (#3711, #3712).
const MAX_DECODE_WORK: usize = 512 << 20;
/// The decode budget grows with the input: up to this many bytes per byte of the WordDocument
/// and Data streams. An uncompressed DIB declares at most 32 bytes of pixels per file byte (1
/// bit per pixel, 4 bytes charged each), so 64 passes any such picture. RLE8/RLE4 bitmaps
/// reach about 510 times that and rely on the `MAX_DECODE_WORK` floor instead; a decompression
/// bomb (ratios around 1e6) still hits the cap.
const DECODE_WORK_PER_INPUT_BYTE: usize = 64;
/// The most the decode budget grows to, whatever the input.
const MAX_DECODE_WORK_CEILING: usize = 2 << 30;

/// The decode budget for a document whose pictures live in `input` stream bytes, never less
/// than `floor`.
pub(crate) fn decode_work(input: usize, floor: usize) -> usize {
    input.saturating_mul(DECODE_WORK_PER_INPUT_BYTE).clamp(floor, floor.max(MAX_DECODE_WORK_CEILING))
}

/// The document's pictures, keyed by their location in the Data stream: anchors that share a
/// `fc_pic` share one media entry (or one failure), and the total bytes copied are capped, so a
/// file with thousands of anchors on one huge picture costs one copy, not thousands. Pictures of
/// the drawing layer's BLIP store are shared the same way, by store index.
pub(crate) struct Pictures {
    /// fc_pic → the inline picture already materialised (`None`: unreadable or over the cap,
    /// not retried).
    by_fc: HashMap<u32, Option<Inline>>,
    /// BLIP store index → media key (`None`: unreadable, not retried).
    by_bse: HashMap<u32, Option<String>>,
    /// (stream, foDelay, record length) of a BLIP record outside the store → media key: store
    /// entries and inline pictures that alias one record share one decode (`None`: failed, not
    /// retried). The stream is told apart by its address.
    by_delay: HashMap<(usize, usize, usize), Option<String>>,
    /// TagCraft: the picture of each embedded object shown in a Word 6.0/95 file, by its number.
    by_object: HashMap<u32, Inline>,
    /// TagCraft: the name and the properties of each form control of a Word 97-2003 file, by its
    /// number.
    controls: HashMap<u32, (String, Vec<u8>)>,
    /// The media entries, merged into the document at the end.
    pub(crate) media: BTreeMap<String, Arc<Vec<u8>>>,
    total: usize,
    /// The byte cap (`MAX_MEDIA_BYTES`; smaller in tests).
    pub(crate) limit: usize,
    /// Decode work left (`MAX_DECODE_WORK`; smaller in tests).
    pub(crate) work: officeart::Decode,
    /// TagCraft: whether the file is a Word 6.0/95 one: an inline picture's header says how it is
    /// cropped, and place 0 (the start of the file) is no picture's.
    pub(crate) word6: bool,
    /// TagCraft: the code page of such a file's own texts.
    pub(crate) code_page: u16,
    /// TagCraft: holds the text of WordArt that stands in a line of text, as parts numbered from
    /// [`ART_PARTS`] in the document.
    pub(crate) art: craft_wordmodel::Document,
    /// Anchors whose picture was dropped (only the first few are logged).
    dropped: usize,
    /// Pictures kept as placeholders (formats we can't draw).
    placeholders: usize,
}

impl Default for Pictures {
    fn default() -> Self {
        Pictures {
            by_fc: HashMap::new(),
            by_bse: HashMap::new(),
            by_delay: HashMap::new(),
            by_object: HashMap::new(),
            controls: HashMap::new(),
            media: BTreeMap::new(),
            total: 0,
            limit: MAX_MEDIA_BYTES,
            work: officeart::Decode::new(MAX_DECODE_WORK),
            word6: false,
            code_page: 1252,
            art: craft_wordmodel::Document::new(),
            dropped: 0,
            placeholders: 0,
        }
    }
}

/// An inline picture: its media key, display size (points), crop fractions and alt text.
#[derive(Clone, Debug)]
pub(crate) struct Inline {
    pub(crate) key: String,
    pub(crate) w: f32,
    pub(crate) h: f32,
    pub(crate) crop: [f32; 4],
    pub(crate) alt: String,
    /// TagCraft: the lines round it, and the shape it is cut to.
    pub(crate) frame: word_shapes::framed::Frame,
    /// TagCraft: what is drawn instead of a picture ([`crate::drawing::in_line`]).
    pub(crate) drawn: Vec<craft_wordmodel::para::InlineObject>,
}

impl Pictures {
    /// An empty store whose decode budget scales with the `input` stream bytes (WordDocument
    /// plus Data) the pictures can come from.
    pub(crate) fn for_input(input: usize) -> Self {
        Pictures { work: officeart::Decode::new(decode_work(input, MAX_DECODE_WORK)), ..Pictures::default() }
    }

    /// The inline picture at `fc_pic` in the Data stream, copying its bytes the first time.
    /// `None` when the header is malformed, the picture can't be read, or a picture
    /// count/byte cap is reached.
    pub(crate) fn get(&mut self, data: &[u8], fc_pic: u32) -> Option<&Inline> {
        if !self.by_fc.contains_key(&fc_pic) {
            if self.by_fc.len().saturating_add(self.by_bse.len()) >= MAX_PICTURES {
                return None;
            }
            let pic = self.read(data, fc_pic);
            self.by_fc.insert(fc_pic, pic);
        }
        self.by_fc.get(&fc_pic)?.as_ref()
    }

    /// Read the inline picture at `fc_pic`: nothing is decoded or copied beyond what is left of
    /// the byte cap, and nothing at all once it is used up.
    fn read(&mut self, data: &[u8], fc_pic: u32) -> Option<Inline> {
        let room = self.limit.saturating_sub(self.total);
        if room == 0 || (self.word6 && fc_pic == 0) {
            return None;
        }
        match locate(data, fc_pic, self)? {
            Found::Range(pic) => {
                let bytes = data.get(pic.range.clone()).filter(|b| b.len() <= room)?.to_vec();
                let key = self.insert(bytes, pic.ext, false)?;
                Some(Inline { key, w: pic.w, h: pic.h, crop: pic.crop, alt: String::new(), frame: sides(data, fc_pic), drawn: Vec::new() })
            }
            Found::Shape { w, h, blip: None, sp } => {
                let mut art = std::mem::take(&mut self.art);
                let mut drawn = crate::drawing::in_line(&sp, w, h, &mut art, self);
                self.art = art;
                for object in &mut drawn {
                    if let craft_wordmodel::para::InlineObject::Shape { story: Some(id), .. } = object {
                        *id += ART_PARTS;
                    }
                }
                (!drawn.is_empty()).then(|| Inline { key: String::new(), w, h, crop: [0.0; 4], alt: sp.props.alt, frame: Default::default(), drawn })
            }
            Found::Shape { w, h, blip: Some(key), sp } => {
                let officeart::Sp { spt, props, .. } = *sp;
                // The borders Word gives it, else the shape's own line.
                let bordered = sides(data, fc_pic);
                let own = crate::drawing::picture_frame(&props, spt.into(), w, h);
                let frame = if bordered.has_line() { word_shapes::framed::Frame { shape: own.shape, ..bordered } } else { own };
                Some(Inline { key: key?, w, h, crop: props.crop, alt: props.alt, frame, drawn: Vec::new() })
            }
        }
    }

    /// TagCraft: reads the picture an embedded object is shown by, from the object's own storage.
    pub(crate) fn add_object(&mut self, comp: &craft_cfb::CompoundFile<'_>, id: u32) {
        if self.by_object.len() >= MAX_PICTURES {
            return;
        }
        let room = self.limit.saturating_sub(self.total) as u64;
        let stream = |name: &str| comp.read_path_capped(&format!("ObjectPool/_{id}/\u{3}{name}"), room).ok();
        let Some(meta) = stream("META") else { return };
        if let Some((frame, ext)) = object_frame(&meta, &stream("PIC").unwrap_or_default())
            && let Some(body) = meta.get(CB_MFP..)
            && let Some(key) = self.insert(body.to_vec(), ext, false)
        {
            let ([w, h], crop) = frame;
            self.by_object.insert(id, Inline { key, w, h, crop, alt: String::new(), frame: Default::default(), drawn: Vec::new() });
        }
    }

    /// TagCraft: reads the form controls among the file's embedded objects: each is a storage of the
    /// object pool named `_` and its number, with its name and its properties in streams.
    pub(crate) fn read_controls(&mut self, comp: &craft_cfb::CompoundFile<'_>) {
        const MOST: usize = 10_000;
        const LARGEST: u64 = 1 << 20;
        for entry in comp.walk() {
            let Some(path) = comp.path(entry) else { continue };
            let Some((at, "contents")) = path.trim_start_matches('/').rsplit_once('/') else { continue };
            let Some(id) = at.strip_prefix("ObjectPool/_").and_then(|n| n.parse::<u32>().ok()) else { continue };
            if self.controls.len() >= MOST {
                break;
            }
            let Ok(contents) = comp.read_capped(entry, LARGEST) else { continue };
            let name = comp.read_path_capped(&format!("{at}/\u{3}OCXNAME"), 1024).unwrap_or_default();
            let name: Vec<u16> = name.as_chunks::<2>().0.iter().map(|b| u16::from_le_bytes(*b)).take_while(|u| *u != 0).collect();
            self.controls.insert(id, (String::from_utf16_lossy(&name), contents));
        }
    }

    /// TagCraft: form control `id`, whose `CONTROL` field gives its class.
    pub(crate) fn control(&self, class: &str, id: u32) -> Option<word_shapes::controls::Control> {
        let (name, contents) = self.controls.get(&id)?;
        word_shapes::controls::Control::read(class, name, contents)
    }

    /// TagCraft: the picture of embedded object `id`, if it was read ([`Pictures::add_object`]).
    pub(crate) fn object(&self, id: u32) -> Option<&Inline> {
        self.by_object.get(&id)
    }

    /// The media key of BLIP store entry `pib` (1-based), decoding it the first time; `delay`
    /// is the stream that holds BLIPs not embedded in the store (the WordDocument stream).
    pub(crate) fn bse(&mut self, pib: u32, bstore: &[&[u8]], delay: &[u8]) -> Option<String> {
        if let Some(hit) = self.by_bse.get(&pib) {
            return hit.clone();
        }
        if self.by_fc.len().saturating_add(self.by_bse.len()) >= MAX_PICTURES {
            return None;
        }
        let fbse = bstore.get((pib as usize).checked_sub(1)?)?;
        let key = self.decode_bse(fbse, delay);
        self.by_bse.insert(pib, key.clone());
        key
    }

    /// Decode a store entry's BLIP, once per delay-stream record however many entries name it.
    fn decode_bse(&mut self, fbse: &[u8], delay: &[u8]) -> Option<String> {
        let (rec, at) = officeart::fbse_record(fbse, delay)?;
        let at = at.map(|(fo, used)| (delay.as_ptr() as usize, fo, used));
        if let Some(hit) = at.and_then(|at| self.by_delay.get(&at)) {
            return hit.clone();
        }
        let room = self.limit.saturating_sub(self.total);
        let key = officeart::blip(&rec, room, &mut self.work).and_then(|b| self.insert(b.bytes, b.ext, b.placeholder));
        if let Some(at) = at {
            self.by_delay.insert(at, key.clone());
        }
        key
    }

    /// TagCraft: keeps a picture made here, not one of the file's.
    pub(crate) fn made(&mut self, png: Vec<u8>) -> Option<String> {
        self.insert(png, "png", false)
    }

    /// Add picture bytes as a new media entry, within the byte cap.
    fn insert(&mut self, bytes: Vec<u8>, ext: &str, placeholder: bool) -> Option<String> {
        let bytes = if ext == "wmf" { fitted(bytes) } else { bytes };
        let total = self.total.checked_add(bytes.len()).filter(|&t| t <= self.limit)?;
        let key = format!("image{}.{ext}", self.media.len() + 1);
        if placeholder {
            if self.placeholders < 10 {
                log::warn!("docbin: picture `{key}` is in a format WordCraft can't draw ({ext}); it shows as a placeholder");
            }
            self.placeholders = self.placeholders.saturating_add(1);
        }
        self.media.insert(key.clone(), Arc::new(bytes));
        self.total = total;
        Some(key)
    }

    /// Note a picture anchor that could not be materialised.
    pub(crate) fn dropped(&mut self, cp: u32) {
        if self.dropped < 10 {
            log::warn!("docbin: picture at CP {cp} could not be read (or a picture cap was reached) and was dropped");
        }
        self.dropped = self.dropped.saturating_add(1);
    }
}

/// TagCraft: `sprmCFOle2` and `sprmCFObj`: the character is an embedded object's, and its
/// `sprmCPicLocation` holds the object's number.
const C_F_OLE2: u16 = 0x080A;
const C_F_OBJ: u16 = 0x0856;

/// TagCraft: the number of the embedded object a picture character shows in a Word 6.0/95 file.
pub(crate) fn object_of(chpx: &[u8]) -> Option<u32> {
    let is_object = crate::sprm::iter(chpx).any(|p| matches!(p.op, C_F_OLE2 | C_F_OBJ) && p.operand.first().is_some_and(|v| *v != 0));
    if is_object { crate::pic_location(chpx) } else { None }
}

/// The metafile header (`METAFILEPICT`) an object's picture starts with: how it is mapped, then its
/// size in hundredths of a millimetre.
const CB_MFP: usize = 8;

/// TagCraft: the size in points an embedded object is shown at, what is cropped off it, and the kind
/// of its picture. `pic` says how the document shows it: its size, crops (twips) and scale
/// (thousandths).
fn object_frame(meta: &[u8], pic: &[u8]) -> Option<(([f32; 2], [f32; 4]), &'static str)> {
    let body = meta.get(CB_MFP..)?;
    let ext = match craft_metafile::sniff(body) {
        Some(craft_metafile::Kind::Emf) => "emf",
        Some(craft_metafile::Kind::Wmf) => "wmf",
        None if craft_metafile::pict::is_pict(body) => "pict",
        None => return None,
    };
    let i32_at = |at: usize| pic.get(at..at + 4).map(|b| i32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f32);
    let size = |goal: usize, first: usize, last: usize, scale: usize, extent: usize| -> (f32, f32, f32) {
        let goal = i32_at(goal).filter(|g| *g > 0.0);
        let extent = meta.get(extent..extent + 2).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]));
        let twips = goal.unwrap_or(f32::from(extent) * 1440.0 / 2540.0);
        let part = |at: usize| i32_at(at).map_or(0.0, |c| (c / twips.max(1.0)).clamp(-1.0, 0.99));
        let (first, last) = (part(first), part(last));
        let scale = i32_at(scale).filter(|s| *s > 0.0).map_or(1.0, |s| (s / 1000.0).clamp(0.01, 100.0));
        ((twips / 20.0 * (1.0 - first - last).max(0.01) * scale).clamp(1.0, 1584.0), first, last)
    };
    let (w, left, right) = size(0x14, 0x1C, 0x24, 0x2C, 2);
    let (h, top, bottom) = size(0x18, 0x20, 0x28, 0x30, 4);
    Some((([w, h], [left, top, right, bottom]), ext))
}

/// TagCraft: the borders of the picture at `fc_pic`: `PICF.brcTop80`, `brcLeft80`, `brcBottom80` and
/// `brcRight80`.
fn sides(data: &[u8], fc_pic: u32) -> word_shapes::framed::Frame {
    const OFF_BORDERS: usize = 46;
    let borders = data.get(fc_pic as usize + OFF_BORDERS..).and_then(|b| b.get(..16));
    word_shapes::framed::Frame::of_sides(std::array::from_fn(|i| crate::fmt::picture_side(borders?.get(4 * i..4 * i + 4)?)))
}

/// Where a picture's image bytes sit in the Data stream, and its display size in points.
struct Located {
    w: f32,
    h: f32,
    crop: [f32; 4],
    range: Range<usize>,
    ext: &'static str,
}

/// What a `PICFAndOfficeArtData` holds: raw image bytes (older writers), or an
/// `OfficeArtInlineSpContainer` (Word 97 and later) whose BLIP is decoded.
enum Found {
    Range(Located),
    /// `blip`: the picture it shows, `None` for a shape without one.
    Shape { w: f32, h: f32, blip: Option<Option<String>>, sp: Box<officeart::Sp> },
}

/// TagCraft: where the numbers of the parts in [`Pictures::art`] start in the document.
pub(crate) const ART_PARTS: u32 = 1 << 24;

/// `PICF.mfpf.mm` values of pictures stored as a shape (`MM_SHAPE`) or a shape with a file
/// name (`MM_SHAPEFILE`).
const MM_SHAPE: u16 = 0x0064;
const MM_SHAPEFILE: u16 = 0x0066;

/// Locate the picture at `fc_pic` in the Data stream ([MS-DOC] §2.9.192 PICFAndOfficeArtData);
/// the BLIP is decoded once per record and charged to the decode budget.
fn locate(data: &[u8], fc_pic: u32, pics: &mut Pictures) -> Option<Found> {
    let base = fc_pic as usize;
    let pic = data.get(base..)?;
    let lcb = u32::from_le_bytes(pic.get(0..4)?.try_into().ok()?) as usize;
    let cb_header = u16::from_le_bytes(pic.get(4..6)?.try_into().ok()?) as usize;
    let cb_header = if (0x20..=0x100).contains(&cb_header) { cb_header } else { CB_HEADER };
    let mm = u16::from_le_bytes(pic.get(6..8)?.try_into().ok()?);
    let m = pic.get(OFF_PICMID..OFF_PICMID + 8)?;
    let dxa_goal = i16::from_le_bytes([m[0], m[1]]) as f32;
    let dya_goal = i16::from_le_bytes([m[2], m[3]]) as f32;
    let mx = u16::from_le_bytes([m[4], m[5]]) as f32;
    let my = u16::from_le_bytes([m[6], m[7]]) as f32;
    let scale = |r: f32| if r > 0.0 { (r / 1000.0).clamp(0.01, 100.0) } else { 1.0 };
    let end = lcb.min(pic.len());
    if mm == MM_SHAPE || mm == MM_SHAPEFILE {
        let mut at = cb_header;
        if mm == MM_SHAPEFILE {
            at = at.checked_add(1 + *pic.get(at)? as usize)?;
        }
        let (blip, sp) = inline_shape(pic.get(at..end)?, data, pics)?;
        // The goal size is before cropping; the crop fractions take their share off it.
        let [cl, ct, cr, cb] = sp.props.crop;
        let w = (dxa_goal / 20.0 * (1.0 - cl - cr).max(0.01) * scale(mx)).clamp(1.0, 1584.0);
        let h = (dya_goal / 20.0 * (1.0 - ct - cb).max(0.01) * scale(my)).clamp(1.0, 1584.0);
        return Some(Found::Shape { w, h, blip, sp: Box::new(sp) });
    }
    // TagCraft: the goal size is before cropping, and each crop is in the same twips.
    let crops = pic.get(OFF_CROPS..OFF_CROPS + 8).filter(|_| pics.word6);
    let part = |i: usize, goal: f32| -> f32 {
        let crop = crops.and_then(|c| c.get(2 * i..2 * i + 2)).map_or(0, |b| i16::from_le_bytes([b[0], b[1]]));
        if goal > 0.0 { (f32::from(crop) / goal).clamp(-1.0, 0.99) } else { 0.0 }
    };
    let crop = [part(0, dxa_goal), part(1, dya_goal), part(2, dxa_goal), part(3, dya_goal)];
    let w = (dxa_goal / 20.0 * (1.0 - crop[0] - crop[2]).max(0.01) * scale(mx)).clamp(1.0, 1584.0);
    let h = (dya_goal / 20.0 * (1.0 - crop[1] - crop[3]).max(0.01) * scale(my)).clamp(1.0, 1584.0);
    let body = pic.get(cb_header..end)?;
    let (at, ext) = match sniff(body) {
        Some(at) => (at, ext_of(body.get(at..)?)),
        // TagCraft: a Windows metafile, as Word 6.0/95 and Word 97's own older pictures are kept.
        // Word for the Macintosh writes one that only stands in for the QuickDraw picture it puts
        // behind it.
        None => match craft_metafile::sniff(body)? {
            craft_metafile::Kind::Emf => (0, "emf"),
            craft_metafile::Kind::Wmf => match wmf_size(body).filter(|&n| craft_metafile::pict::is_pict(body.get(n..).unwrap_or_default())) {
                Some(n) => (n, "pict"),
                None => (0, "wmf"),
            },
        },
    };
    let image = body.get(at..)?;
    let start = base.checked_add(cb_header)?.checked_add(at)?;
    Some(Found::Range(Located { w, h, crop, range: start..start.checked_add(image.len())?, ext }))
}

/// TagCraft: Word plays a Windows metafile stretched to the picture's frame (`MM_ANISOTROPIC`), and a
/// file that relies on that doesn't say so itself: read alone it would be drawn unstretched, at a
/// part of its size. The mapping is put before its first record; a file that sets its own still does.
fn fitted(mut wmf: Vec<u8>) -> Vec<u8> {
    const SET_MAP_MODE_ANISOTROPIC: [u8; 8] = [4, 0, 0, 0, 0x03, 0x01, 8, 0];
    let head = wmf.get(2..4).map_or(0, |b| 2 * usize::from(u16::from_le_bytes([b[0], b[1]])));
    let plain = matches!(wmf.first(), Some(1 | 2)) && head >= 18 && head <= wmf.len();
    if plain {
        wmf.splice(head..head, SET_MAP_MODE_ANISOTROPIC);
    }
    wmf
}

/// TagCraft: the size in bytes of the Windows metafile `b` starts with ([MS-WMF] §2.3.2.2
/// META_HEADER), a placeable one's own 22 byte header included: its records, each beginning with its
/// size in 16-bit words, up to the end record. The size in the header isn't always the whole one.
fn wmf_size(b: &[u8]) -> Option<usize> {
    let placeable = if b.starts_with(&[0xD7, 0xCD, 0xC6, 0x9A]) { 22 } else { 0 };
    let word = |at: usize| Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?));
    let mut at = placeable + 2 * usize::from(word(placeable + 2)?);
    loop {
        let words = u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?);
        let end = word(at + 4)? == 0;
        at = at.checked_add(usize::try_from(words).ok().filter(|&n| n >= 3)?.checked_mul(2)?)?;
        if end {
            return Some(at).filter(|&n| n < b.len());
        }
    }
}

/// An `OfficeArtInlineSpContainer`: the picture shape, then the `OfficeArtFBSE` records its
/// `pib` indexes (BLIPs embedded, or at `foDelay` in the Data stream). The BLIP is decoded
/// once per record, however many pictures (and FBSE sizes) name it.
fn inline_shape(buf: &[u8], data: &[u8], pics: &mut Pictures) -> Option<(Option<Option<String>>, officeart::Sp)> {
    let mut budget = 10_000usize;
    let recs = officeart::children(buf, &mut budget);
    let sp = recs.iter().find(|r| r.typ == officeart::rt::SP_CONTAINER).map(|r| officeart::shape(r.body, &mut budget))?;
    let fbses: Vec<&[u8]> = recs.iter().filter(|r| r.typ == officeart::rt::FBSE).map(|r| r.body).collect();
    let fbse = sp.props.pib.and_then(|p| fbses.get((p as usize).checked_sub(1)?)).or(fbses.first());
    Some((fbse.map(|fbse| pics.decode_bse(fbse, data)), sp))
}

/// Offset of the first embedded raster image inside the payload, skipping the small
/// metafile header some writers put in front of PNG/JPEG data. `None` for metafiles.
fn sniff(body: &[u8]) -> Option<usize> {
    for at in [0usize, 8, 12, 16, 20, 22, 24, 32] {
        if let Some(b) = body.get(at..)
            && (b.starts_with(b"\x89PNG") || b.starts_with(b"\xFF\xD8\xFF") || b.starts_with(b"GIF8") || b.starts_with(b"BM"))
        {
            return Some(at);
        }
    }
    None
}

fn ext_of(b: &[u8]) -> &'static str {
    if b.starts_with(b"\x89PNG") {
        "png"
    } else if b.starts_with(b"\xFF\xD8\xFF") {
        "jpeg"
    } else if b.starts_with(b"GIF8") {
        "gif"
    } else {
        "bmp"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A Windows metafile of nothing but its header and end record.
    fn wmf() -> Vec<u8> {
        let mut b = vec![1, 0, 9, 0, 0, 3, 12, 0, 0, 0, 0, 0, 3, 0, 0, 0, 0, 0];
        b.extend_from_slice(&[3, 0, 0, 0, 0, 0]);
        b
    }

    /// A PICF whose picture is 2 by 1 inches, half as wide again, a quarter cropped off its left.
    fn picf(body: &[u8]) -> Vec<u8> {
        let mut b = vec![0u8; CB_HEADER];
        b[0..4].copy_from_slice(&((CB_HEADER + body.len()) as u32).to_le_bytes());
        b[4..6].copy_from_slice(&(CB_HEADER as u16).to_le_bytes());
        b[6..8].copy_from_slice(&8u16.to_le_bytes());
        for (i, v) in [2880u16, 1440, 1500, 1000, 720].iter().enumerate() {
            b[OFF_PICMID + 2 * i..OFF_PICMID + 2 * i + 2].copy_from_slice(&v.to_le_bytes());
        }
        b.extend_from_slice(body);
        b
    }

    #[test]
    fn a_word_6_picture_is_a_metafile_and_is_cropped_as_its_header_says() {
        let mut data = vec![0u8; 4];
        data.extend(picf(&wmf()));
        let mut pics = Pictures { word6: true, ..Pictures::default() };
        let pic = pics.get(&data, 4).cloned().unwrap();
        assert_eq!((pic.w, pic.h, pic.crop), (162.0, 72.0, [0.25, 0.0, 0.0, 0.0]));
        assert!(pic.key.ends_with(".wmf"));
        // in a Word 97 file the same bytes are reserved
        let pic = Pictures::default().get(&data, 4).cloned().unwrap();
        assert_eq!((pic.w, pic.crop), (216.0, [0.0; 4]));
        // a QuickDraw picture behind the metafile is the real one
        let mut both = vec![0u8; 4];
        let mut pict = wmf();
        pict[6] = 1; // the header's own size is short of the whole
        pict.extend([0, 0, 0, 0, 0, 0, 0, 40, 0, 40, 0, 0x11, 2, 0xFF, 0x0C, 0, 0xFF, 0xFF, 0xFF, 0xFF, 0, 0, 0, 0]);
        pict.extend([0u8; 20]);
        both.extend(picf(&pict));
        let mut pics = Pictures { word6: true, ..Pictures::default() };
        assert!(pics.get(&both, 4).is_some_and(|p| p.key.ends_with(".pict")));
        // place 0 is the file's own start
        assert!(pics.get(&picf(&wmf()), 0).is_none());
    }

    #[test]
    fn a_metafile_is_stretched_to_its_frame() {
        let plain = wmf();
        let made = fitted(plain.clone());
        assert_eq!(made[..18], plain[..18]);
        assert_eq!(made[18..26], [4, 0, 0, 0, 3, 1, 8, 0]);
        assert_eq!(made[26..], plain[18..]);
        // one with its bounds in front, and something that is no metafile, stay as they are
        let mut placeable = vec![0xD7, 0xCD, 0xC6, 0x9A];
        placeable.extend(plain);
        assert_eq!(fitted(placeable.clone()), placeable);
        assert_eq!(fitted(vec![1, 0]), [1, 0]);
    }

    #[test]
    fn an_object_is_shown_at_the_size_its_document_gives_it() {
        let mut meta = vec![8, 0, 0xEC, 0x09, 0xD8, 0x13, 0, 0];
        meta.extend(wmf());
        // on its own: 2540 by 5080 hundredths of a millimetre
        assert_eq!(object_frame(&meta, &[]), Some((([72.0, 144.0], [0.0; 4]), "wmf")));
        let mut pic = vec![0u8; 76];
        for (at, v) in [(0x14, 1440i32), (0x18, 2880), (0x24, 360), (0x2C, 1000), (0x30, 500)] {
            pic[at..at + 4].copy_from_slice(&v.to_le_bytes());
        }
        assert_eq!(object_frame(&meta, &pic), Some((([54.0, 72.0], [0.0, 0.0, 0.25, 0.0]), "wmf")));
        assert_eq!(object_frame(&meta[..12], &pic), None);
    }
}
