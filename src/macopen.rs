//! macOS: a file opened from the Finder (a double click, Open With, dropped on the Dock's icon)
//! doesn't come on the command line. AppKit hands it to the application's delegate
//! (`application:openFiles:`), and says that TagCraft can't open the file when the delegate has no
//! answer. winit's has none, so TagCraft adds one. A file that starts TagCraft comes before there
//! is a window: the answer is added as soon as AppKit says the program is about to be ready.

use crate::macquit::{class_addMethod, get, objc_getClass, objc_msgSend, object_getClass, sel, Obj};
use std::ffi::{c_char, c_void, CStr, OsStr};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

#[link(name = "objc")]
extern "C" {
    fn objc_allocateClassPair(parent: Obj, name: *const c_char, extra: usize) -> Obj;
    fn objc_registerClassPair(class: Obj);
}

static OPENED: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
static CTX: OnceLock<egui::Context> = OnceLock::new();

/// Whether TagCraft was started with this file on its command line, which AppKit hands over too.
fn on_the_command_line(path: &Path) -> bool {
    std::env::args_os().skip(1).any(|a| std::fs::canonicalize(a).is_ok_and(|a| std::fs::canonicalize(path).is_ok_and(|p| p == a)))
}

extern "C" fn open_files(_this: Obj, _cmd: Obj, app: Obj, files: Obj) {
    unsafe {
        let count: unsafe extern "C" fn(Obj, Obj) -> usize = std::mem::transmute(objc_msgSend as *const c_void);
        let at: unsafe extern "C" fn(Obj, Obj, usize) -> Obj = std::mem::transmute(objc_msgSend as *const c_void);
        let text: unsafe extern "C" fn(Obj, Obj) -> *const c_char = std::mem::transmute(objc_msgSend as *const c_void);
        for i in 0..count(files, sel(c"count")) {
            let path = text(at(files, sel(c"objectAtIndex:"), i), sel(c"fileSystemRepresentation"));
            if path.is_null() {
                continue;
            }
            let path = PathBuf::from(OsStr::from_bytes(CStr::from_ptr(path).to_bytes()));
            if CTX.get().is_some() || !on_the_command_line(&path) {
                OPENED.lock().unwrap_or_else(|e| e.into_inner()).push(path);
            }
        }
        // NSApplicationDelegateReplySuccess
        let reply: unsafe extern "C" fn(Obj, Obj, usize) = std::mem::transmute(objc_msgSend as *const c_void);
        reply(app, sel(c"replyToOpenOrPrint:"), 0);
    }
    if let Some(ctx) = CTX.get() {
        ctx.request_repaint();
    }
}

extern "C" fn about_to_be_ready(_this: Obj, _cmd: Obj, _note: Obj) {
    unsafe {
        let delegate = get(get(objc_getClass(c"NSApplication".as_ptr()), c"sharedApplication"), c"delegate");
        if !delegate.is_null() {
            // adds nothing if a later winit answers for itself
            class_addMethod(object_getClass(delegate), sel(c"application:openFiles:"), open_files as *const c_void, c"v@:@@".as_ptr());
        }
    }
}

/// Once, before the window's event loop starts.
pub fn watch() {
    unsafe {
        let class = objc_allocateClassPair(objc_getClass(c"NSObject".as_ptr()), c"TagCraftOpener".as_ptr(), 0);
        if class.is_null() {
            return;
        }
        class_addMethod(class, sel(c"ready:"), about_to_be_ready as *const c_void, c"v@:@".as_ptr());
        objc_registerClassPair(class);
        // kept for as long as the program runs
        let watcher = get(class, c"new");
        let string: unsafe extern "C" fn(Obj, Obj, *const c_char) -> Obj = std::mem::transmute(objc_msgSend as *const c_void);
        let name = string(objc_getClass(c"NSString".as_ptr()), sel(c"stringWithUTF8String:"), c"NSApplicationWillFinishLaunchingNotification".as_ptr());
        let centre = get(objc_getClass(c"NSNotificationCenter".as_ptr()), c"defaultCenter");
        let add: unsafe extern "C" fn(Obj, Obj, Obj, Obj, Obj, Obj) = std::mem::transmute(objc_msgSend as *const c_void);
        add(centre, sel(c"addObserver:selector:name:object:"), watcher, sel(c"ready:"), name, std::ptr::null_mut());
    }
}

/// Every frame TagCraft can open a file in: the first of the files it was asked to open since.
pub fn opened(ctx: &egui::Context) -> Option<PathBuf> {
    CTX.get_or_init(|| ctx.clone());
    std::mem::take(&mut *OPENED.lock().unwrap_or_else(|e| e.into_inner())).into_iter().next()
}
