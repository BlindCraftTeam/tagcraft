//! Draws PDF pages to pictures on a background thread, so the window stays responsive.

use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::Pdf;
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{render, PixmapSettings, RenderCache, RenderSettings};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

pub struct Job {
    pub doc_gen: u64,
    pub bytes: Arc<Vec<u8>>,
    pub page: usize,
    pub scale: f32,
}

pub struct Done {
    pub doc_gen: u64,
    pub page: usize,
    pub scale: f32,
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
    pub error: Option<String>,
}

pub struct Renderer {
    tx: Sender<Job>,
    pub rx: Receiver<Done>,
}

impl Renderer {
    pub fn new(ctx: egui::Context) -> Renderer {
        let (tx, jrx) = channel::<Job>();
        let (dtx, rx) = channel::<Done>();
        std::thread::spawn(move || {
            let mut current: Option<(Arc<Vec<u8>>, Option<Pdf>)> = None;
            while let Ok(mut job) = jrx.recv() {
                // skip stale requests: only the newest queued job matters
                while let Ok(j) = jrx.try_recv() {
                    job = j;
                }
                let same = current.as_ref().map(|(b, _)| Arc::ptr_eq(b, &job.bytes)).unwrap_or(false);
                if !same {
                    let pdf = Pdf::new(job.bytes.clone()).ok();
                    current = Some((job.bytes.clone(), pdf));
                }
                let pdf = current.as_ref().and_then(|(_, p)| p.as_ref());
                let done = match pdf {
                    None => Done { doc_gen: job.doc_gen, page: job.page, scale: job.scale, width: 0, height: 0, rgba: vec![], error: Some("This page could not be drawn.".into()) },
                    Some(pdf) => {
                        let pages = pdf.pages();
                        match pages.get(job.page) {
                            None => Done { doc_gen: job.doc_gen, page: job.page, scale: job.scale, width: 0, height: 0, rgba: vec![], error: Some("Page not found.".into()) },
                            Some(page) => {
                                let (w, h) = page.render_dimensions();
                                // keep pictures within a sane size
                                let max_side = 6000.0f32;
                                let s = job.scale.min(max_side / w.max(h).max(1.0));
                                let cache = RenderCache::new();
                                let settings = InterpreterSettings::default();
                                let pix = render(page, &cache, &settings, &RenderSettings::default(), &PixmapSettings { x_scale: s, y_scale: s, bg_color: WHITE });
                                Done {
                                    doc_gen: job.doc_gen,
                                    page: job.page,
                                    scale: job.scale,
                                    width: pix.width() as usize,
                                    height: pix.height() as usize,
                                    rgba: pix.data_as_u8_slice().to_vec(),
                                    error: None,
                                }
                            }
                        }
                    }
                };
                if dtx.send(done).is_err() {
                    break;
                }
                ctx.request_repaint();
            }
        });
        Renderer { tx, rx }
    }

    pub fn request(&self, job: Job) {
        let _ = self.tx.send(job);
    }
}

/// A page's picture in the window's colours: what is dark on the page takes `ink`, what is light
/// takes `paper`, and what lies between lies between them. So black text on white paper is read
/// in the colours of high contrast or dark mode; a picture keeps its light and dark, not its hues.
pub fn in_colours(rgba: &mut [u8], paper: [u8; 3], ink: [u8; 3]) {
    for px in rgba.chunks_exact_mut(4) {
        // (premultiplied: what shows through is the white paper)
        let a = px[3] as u32;
        let c = |k: usize| px[k] as u32 + (255 - a);
        let light = (299 * c(0) + 587 * c(1) + 114 * c(2)) / 1000;
        for k in 0..3 {
            px[k] = ((paper[k] as u32 * light + ink[k] as u32 * (255 - light)) / 255) as u8;
        }
        px[3] = 255;
    }
}

#[cfg(test)]
mod colour_tests {
    #[test]
    fn a_page_takes_the_windows_colours() {
        // black, white, nothing drawn (the paper), and a middle grey
        let mut px = vec![0, 0, 0, 255, 255, 255, 255, 255, 0, 0, 0, 0, 128, 128, 128, 255];
        super::in_colours(&mut px, [0, 0, 0], [255, 255, 0]);
        assert_eq!(px[..12], [255, 255, 0, 255, 0, 0, 0, 255, 0, 0, 0, 255]);
        assert!(px[12] > 120 && px[12] < 135 && px[14] == 0 && px[15] == 255, "{px:?}");
    }
}
