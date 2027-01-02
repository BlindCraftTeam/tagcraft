//! TagCraft: a PDF accessibility editor (tag tree, properties, PDF/UA + WCAG checker,
//! structure repair tools). Usage: tagcraft [file.pdf or Word file] [--screenshot out.png]

// Windows: a windowed program, so no console window opens beside it
#![cfg_attr(windows, windows_subsystem = "windows")]

mod app;
mod autotag;
mod boxes;
mod check_captions;
mod checks;
mod checktree;
mod content;
mod contentlist;
mod contrast;
mod dialogs;
mod dump;
mod extra;
mod fontembed;
mod forms;
mod lists;
mod ruled;
mod settings;
mod spaces;
mod std14;
mod icon;
mod icons;
mod keys;
mod look;
mod langcodes;
#[cfg(target_os = "macos")]
mod macopen;
#[cfg(target_os = "macos")]
mod macquit;
mod manual;
mod mcp;
mod ocr;
#[cfg(test)]
mod measure;
mod platform;
mod model;
mod render;
mod sample;
mod table;
mod tip;
mod tools;
mod util;
mod voiceover;
mod word;
mod wordgone;
mod wordeq;
mod wordfields;
mod wordink;
mod wordkinds;
mod wordparts;
mod wordrtf;
mod wordshown;
mod wordsvg;
mod wordweb;
#[cfg(test)]
mod tests;

use std::path::PathBuf;

/// The size the window opens at, in points.
const FIRST_SIZE: [f32; 2] = [1360.0, 880.0];

/// The password for a Word file given on the command line: the TAGCRAFT_WORD_PASSWORD
/// environment variable, so that it is not in the command line others can see.
fn word_password() -> Option<String> {
    std::env::var("TAGCRAFT_WORD_PASSWORD").ok()
}

fn main() -> eframe::Result {
    if std::env::args().len() > 1 {
        platform::attach_parent_console();
    }
    let mut args = std::env::args().skip(1);
    let mut open: Option<PathBuf> = None;
    let mut screenshot: Option<PathBuf> = None;
    let mut check_only = false;
    while let Some(a) = args.next() {
        match a.as_str() {
            "--screenshot" => screenshot = args.next().map(PathBuf::from),
            "--check" => check_only = true,
            "--dump" => {
                // tags, marked content, text, annotations and fonts of a PDF, for comparing
                let path = args.next().map(PathBuf::from).unwrap_or_default();
                match std::fs::read(&path).map_err(|e| e.to_string()).and_then(|b| model::PdfDoc::load(b, Some(path.clone()))) {
                    Ok(d) => print!("{}", dump::text(&d)),
                    Err(e) => {
                        eprintln!("{e}");
                        std::process::exit(1);
                    }
                }
                return Ok(());
            }
            "--content" => {
                // what the Content list says, page by page
                let path = args.next().map(PathBuf::from).unwrap_or_default();
                match std::fs::read(&path).map_err(|e| e.to_string()).and_then(|b| model::PdfDoc::load(b, Some(path.clone()))) {
                    Ok(d) => print!("{}", contentlist::text(&d)),
                    Err(e) => {
                        eprintln!("{e}");
                        std::process::exit(1);
                    }
                }
                return Ok(());
            }
            "--word" => {
                // a Word file made into a tagged PDF: --word in.docx out.pdf
                let input = args.next().map(PathBuf::from).unwrap_or_default();
                let output = args.next().map(PathBuf::from).unwrap_or_else(|| input.with_extension("pdf"));
                let made = std::fs::read(&input).map_err(|e| e.to_string()).and_then(|b| word::make_at(&b, word_password().as_deref(), Some(&input)).map_err(|e| e.to_string()));
                match made.and_then(|made| std::fs::write(&output, &made.pdf).map(|()| made).map_err(|e| e.to_string())) {
                    Ok(made) => {
                        println!("PDF written to {}", output.display());
                        for message in [made.files_message(), made.missing_message(), made.fonts_message()].into_iter().flatten() {
                            println!("\n{message}");
                        }
                    }
                    Err(e) => {
                        eprintln!("{e}");
                        std::process::exit(1);
                    }
                }
                return Ok(());
            }
            "--check-tree" => {
                // the checker's results laid out as its tree
                let path = args.next().map(PathBuf::from);
                let bytes = match &path {
                    Some(p) => std::fs::read(p).unwrap_or_default(),
                    None => sample::sample_pdf(),
                };
                match model::PdfDoc::load(bytes, path) {
                    Ok(d) => print!("{}", checktree::text(&checks::run(&d, checks::Options::default()))),
                    Err(e) => {
                        eprintln!("{e}");
                        std::process::exit(1);
                    }
                }
                return Ok(());
            }
            "--write-icons" => {
                let dir = args.next().map(PathBuf::from).unwrap_or_else(|| PathBuf::from("icons"));
                match icon::write_pngs(&dir) {
                    Ok(()) => println!("Icons written to {}", dir.display()),
                    Err(e) => eprintln!("Couldn't write the icons: {e}"),
                }
                return Ok(());
            }
            "--write-manual" => {
                // the manual as one web page with every screenshot inside it
                let out = args.next().map(PathBuf::from).unwrap_or_else(|| PathBuf::from("MANUAL.html"));
                let md = args.next().map(PathBuf::from).or_else(manual::markdown_path);
                match md.ok_or_else(|| "The manual (MANUAL.md) wasn't found.".to_string()).and_then(|m| manual::write_html(&m, &out)) {
                    Ok(n) => println!("Manual written to {} ({n} screenshots inside)", out.display()),
                    Err(e) => {
                        eprintln!("{e}");
                        std::process::exit(1);
                    }
                }
                return Ok(());
            }
            "--manual" => {
                println!("{}", manual::open());
                return Ok(());
            }
            "--mcp" => {
                // MCP server for AI assistants, on stdin/stdout; no window
                mcp::run();
                return Ok(());
            }
            "-h" | "--help" => {
                println!("tagcraft [file.pdf or Word file] [--screenshot out.png] [--check] [--word in.docx [out.pdf]] [--mcp] [--manual] [--write-manual out.html [MANUAL.md]]");
                return Ok(());
            }
            _ => open = Some(PathBuf::from(a)),
        }
    }
    if check_only {
        // command-line check: print the checker's findings and exit
        let bytes = match &open {
            Some(p) => std::fs::read(p).unwrap_or_default(),
            None => sample::sample_pdf(),
        };
        // a Word file is checked as the PDF made from it
        let bytes = match &open {
            Some(p) if word::is_word(p) => match word::to_pdf(&bytes, word_password().as_deref()) {
                Ok(pdf) => pdf,
                Err(e) => {
                    eprintln!("{e}");
                    std::process::exit(1);
                }
            },
            _ => bytes,
        };
        match model::PdfDoc::load(bytes, open.clone()) {
            Ok(d) => {
                let r = checks::run(&d, checks::Options::default());
                println!("{}", r.summary.text());
                for i in &r.issues {
                    println!("[{}] {} / {} / {}: {}{}", i.set.label(), i.group, i.check, i.stype, i.msg, i.page.map(|p| format!(" (page {})", p + 1)).unwrap_or_default());
                }
            }
            Err(e) => eprintln!("{e}"),
        }
        return Ok(());
    }

    // the system's appearance settings, read once here and followed from then on
    let look = look::read();
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("TagCraft")
        .with_inner_size(FIRST_SIZE)
        .with_min_inner_size([480.0, 360.0])
        .with_app_id(platform::app_id())
        .with_drag_and_drop(true)
        .with_icon(egui::IconData { rgba: icon::rgba(256), width: 256, height: 256 });
    if screenshot.is_some() {
        // TAGCRAFT_WINDOW=WIDTHxHEIGHT: another first size, for pictures of a small window
        if let Some((w, h)) = std::env::var("TAGCRAFT_WINDOW").ok().and_then(|v| v.split_once('x').and_then(|(w, h)| Some((w.parse::<f32>().ok()?, h.parse::<f32>().ok()?)))) {
            viewport = viewport.with_inner_size([w, h]).with_min_inner_size([200.0, 200.0]);
        }
        viewport = viewport.with_active(false);
        #[cfg(target_os = "windows")]
        {
            viewport = viewport.with_window_level(egui::WindowLevel::AlwaysOnBottom);
        }
    }
    let options = eframe::NativeOptions { viewport, ..Default::default() };
    #[cfg(target_os = "macos")]
    macopen::watch();
    eframe::run_native("TagCraft", options, Box::new(move |cc| Ok(Box::new(app::App::new(cc, open, screenshot, look)))))
}
