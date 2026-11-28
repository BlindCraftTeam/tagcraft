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
