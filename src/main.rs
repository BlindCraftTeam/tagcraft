//! TagCraft: a Linux PDF accessibility editor (tag tree, properties, PDF/UA + WCAG checker,
//! structure repair tools). Usage: tagcraft [file.pdf] [--screenshot out.png]

// Windows: a windowed program, so no console window opens beside it
#![cfg_attr(windows, windows_subsystem = "windows")]

mod app;
mod autotag;
mod check_captions;
mod checks;
mod checktree;
mod content;
mod contentlist;
mod contrast;
mod dump;
mod extra;
mod forms;
mod spaces;
mod std14;
mod icon;
mod icons;
mod keys;
mod look;
mod langcodes;
mod manual;
mod mcp;
mod ocr;
mod measure;
mod platform;
mod model;
mod render;
mod sample;
mod tools;
mod util;
#[cfg(test)]
mod tests;

use std::path::PathBuf;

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
            "--check-tree" => {
                // the checker's results laid out like the original's checker tree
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
            "--measure-mechanics" => {
                // measure this build against mechanics.json and write mechanics-measured.json
                let sheet = args.next().map(PathBuf::from).unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("mechanics.json"));
                let out = args.next().map(PathBuf::from).unwrap_or_else(|| sheet.with_file_name("mechanics-measured.json"));
                match measure::run(&sheet, &out) {
                    Ok(s) => println!("{s}"),
                    Err(e) => {
                        eprintln!("{e}");
                        std::process::exit(1);
                    }
                }
                return Ok(());
            }
            "--export-measure-pdfs" => {
                // the measurements' test PDFs, to open in the original program for comparison
                let dir = args.next().map(PathBuf::from).unwrap_or_else(|| PathBuf::from("measure-pdfs"));
                let sheet = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("mechanics.json");
                match measure::export_pdfs(&sheet, &dir) {
                    Ok(s) => println!("{s}"),
                    Err(e) => {
                        eprintln!("{e}");
                        std::process::exit(1);
                    }
                }
                return Ok(());
            }
            "--mcp" => {
                // MCP server for AI assistants, on stdin/stdout; no window
                mcp::run();
                return Ok(());
            }
            "-h" | "--help" => {
                println!("tagcraft [file.pdf] [--screenshot out.png] [--check] [--mcp] [--manual] [--write-manual out.html [MANUAL.md]]");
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
        .with_inner_size([1360.0, 880.0])
        .with_min_inner_size([900.0, 600.0])
        .with_app_id(platform::app_id())
        .with_drag_and_drop(true)
        .with_icon(egui::IconData { rgba: icon::rgba(256), width: 256, height: 256 });
    if screenshot.is_some() {
        viewport = viewport.with_active(false);
        #[cfg(target_os = "windows")]
        {
            viewport = viewport.with_window_level(egui::WindowLevel::AlwaysOnBottom);
        }
    }
    let options = eframe::NativeOptions { viewport, ..Default::default() };
    eframe::run_native("TagCraft", options, Box::new(move |cc| Ok(Box::new(app::App::new(cc, open, screenshot, look)))))
}
