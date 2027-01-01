//! macOS: Cmd+Q, the TagCraft menu's Quit, the Dock's Quit and logging out all end a program with
//! `terminate:`, which winit lets through without a close request, so unsaved changes would be
//! lost without a question. AppKit first asks the application's delegate
//! (`applicationShouldTerminate:`); winit's delegate has no answer, so TagCraft adds one: with
//! unsaved changes the quit is cancelled, and the app asks whether to save, as it does when the
//! window is closed.

use std::ffi::{c_char, c_void, CStr};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::OnceLock;

pub(crate) type Obj = *mut c_void;

#[link(name = "objc")]
extern "C" {
    pub(crate) fn objc_getClass(name: *const c_char) -> Obj;
    pub(crate) fn object_getClass(obj: Obj) -> Obj;
    fn sel_registerName(name: *const c_char) -> Obj;
    pub(crate) fn class_addMethod(class: Obj, sel: Obj, imp: *const c_void, types: *const c_char) -> bool;
    pub(crate) fn objc_msgSend();
}

static UNSAVED: AtomicBool = AtomicBool::new(false);
static ASKED: AtomicBool = AtomicBool::new(false);
static CTX: OnceLock<egui::Context> = OnceLock::new();

pub(crate) fn sel(name: &CStr) -> Obj {
    unsafe { sel_registerName(name.as_ptr()) }
}

/// Sends a message without arguments that returns an object.
pub(crate) unsafe fn get(obj: Obj, name: &CStr) -> Obj {
    let send: unsafe extern "C" fn(Obj, Obj) -> Obj = std::mem::transmute(objc_msgSend as *const c_void);
    send(obj, sel(name))
}

/// NSTerminateNow is 1, NSTerminateCancel 0.
extern "C" fn should_terminate(_this: Obj, _cmd: Obj, app: Obj) -> usize {
    if !UNSAVED.load(SeqCst) {
        return 1;
    }
    ASKED.store(true, SeqCst);
    // the question has to be seen: a hidden program or a minimised window is brought back
    unsafe {
        let with: unsafe extern "C" fn(Obj, Obj, Obj) = std::mem::transmute(objc_msgSend as *const c_void);
        with(app, sel(c"unhide:"), std::ptr::null_mut());
        let each: unsafe extern "C" fn(Obj, Obj, Obj, Obj) = std::mem::transmute(objc_msgSend as *const c_void);
        each(get(app, c"windows"), sel(c"makeObjectsPerformSelector:withObject:"), sel(c"deminiaturize:"), std::ptr::null_mut());
        let front: unsafe extern "C" fn(Obj, Obj, bool) = std::mem::transmute(objc_msgSend as *const c_void);
        front(app, sel(c"activateIgnoringOtherApps:"), true);
    }
    if let Some(ctx) = CTX.get() {
        ctx.request_repaint();
    }
    0
}

/// Once, when the window is made (winit's delegate is there by then).
pub fn install(ctx: &egui::Context) {
    let _ = CTX.set(ctx.clone());
    unsafe {
        let delegate = get(get(objc_getClass(c"NSApplication".as_ptr()), c"sharedApplication"), c"delegate");
        if delegate.is_null() {
            return;
        }
        // adds nothing if a later winit answers for itself
        class_addMethod(object_getClass(delegate), sel(c"applicationShouldTerminate:"), should_terminate as *const c_void, c"Q@:@".as_ptr());
    }
}

/// Every frame: says whether there are unsaved changes, and returns true once when macOS was
/// told to wait with quitting.
pub fn asked(unsaved: bool) -> bool {
    UNSAVED.store(unsaved, SeqCst);
    ASKED.swap(false, SeqCst)
}
