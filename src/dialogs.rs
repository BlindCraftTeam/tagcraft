//! The frame every dialog is drawn in: a modal window with a heading and a scrolling part.

use egui::{Id, Modal, ModalResponse, ScrollArea, Ui};

/// Shows a dialog named by its heading. It is as tall as its content needs, up to the window's
/// height, and scrolls to the control that focus moves to.
pub fn show(ctx: &egui::Context, title: &str, content: impl FnOnce(&mut Ui)) -> ModalResponse<()> {
    let screen = ctx.content_rect();
    // each dialog is a window of its own: with one identity for all, Narrator calls every dialog by
    // the first one's name
    let id = Id::unique(("tagcraft-dialog", title));
    Modal::new(id).area(Modal::default_area(id).accessible_name(title)).show(ctx, |ui| {
        // (in a window narrower than a dialog likes to be, as narrow as the window: its lines
        // wrap, and nothing is past the window's edge)
        let least = 360.0f32.min(screen.width() - 40.0);
        ui.set_min_width(least);
        ui.set_max_width((screen.width() - 40.0).clamp(least, 640.0));
        // egui offers a window no more than its last size, from before it had more to show
        ui.set_max_height(screen.height());
        crate::app::dialog_heading(ui, title);
        ScrollArea::vertical().max_height((screen.height() - 140.0).max(screen.height() * 0.6)).auto_shrink([true, true]).show(ui, |ui| {
            content(ui);
            follow_focus(ui, FOLLOWED, egui::Rect::EVERYTHING);
        });
    })
}

/// A list inside a dialog that scrolls by itself, and scrolls to the control that focus moves to.
pub fn list(ui: &mut Ui, area: ScrollArea, content: impl FnOnce(&mut Ui)) {
    let layer = ui.layer_id();
    let drawn = |ui: &Ui| ui.ctx().viewport(|v| v.this_pass.widgets.get_layer(layer).count());
    let before = drawn(ui);
    let out = area.show(ui, |ui| {
        content(ui);
        // focus can move while the content is drawn, so look for it afterwards
        let focus = ui.memory(|m| m.focused());
        let place = focus.and_then(|f| ui.ctx().viewport(|v| v.this_pass.widgets.order(f)));
        place.is_some_and(|(l, i)| l == layer && i >= before) && follow_focus(ui, FOLLOWED, egui::Rect::EVERYTHING)
    });
    if out.inner {
        // the list itself may be out of sight in a long dialog
        ui.scroll_to_rect(out.inner_rect, None);
    }
}

/// Where the focus a dialog last scrolled to is kept.
const FOLLOWED: &str = "tagcraft-dialog-focus";

/// Scrolls to the control focus has just moved to, or as much of it as is `within`. The last one
/// scrolled to is kept under `key`. Returns whether it did.
pub fn follow_focus(ui: &Ui, key: &str, within: egui::Rect) -> bool {
    let focus = ui.memory(|m| m.focused());
    let key = Id::unique(key);
    if focus == ui.data(|d| d.get_temp::<Option<Id>>(key)).flatten() {
        return false;
    }
    let place = focus.and_then(|f| ui.ctx().read_response(f)).filter(|r| r.layer_id == ui.layer_id() && r.rect.intersects(within));
    if let Some(r) = &place {
        ui.scroll_to_rect(r.rect.expand(4.0).intersect(within), None);
    }
    // not drawn yet: look again in the next frame
    if place.is_some() || focus.is_none() {
        ui.data_mut(|d| d.insert_temp(key, focus));
    }
    place.is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Draws a dialog of `n` buttons for a few frames in a window 600 points tall. Returns its
    /// height and where the last button is.
    fn draw(ctx: &egui::Context, n: usize, focus_last: bool) -> (f32, egui::Rect) {
        draw_in(ctx, n, focus_last, |ui, buttons| buttons(ui))
    }

    /// The same, with the buttons drawn inside `around`.
    fn draw_in(ctx: &egui::Context, n: usize, focus_last: bool, around: impl Fn(&mut Ui, &mut dyn FnMut(&mut Ui))) -> (f32, egui::Rect) {
        let mut out = (0.0, egui::Rect::NOTHING);
        for frame in 0..30 {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(Default::default(), egui::vec2(800.0, 600.0))),
                time: Some(ctx.input(|i| i.time) + 0.1),
                ..Default::default()
            };
            let mut done = ctx.run_ui(input, |ui| {
                let mut last = egui::Rect::NOTHING;
                let r = show(ui.ctx(), "Test", |ui| {
                    around(ui, &mut |ui| {
                        for i in 0..n {
                            let b = ui.button(format!("Button {i}"));
                            if i + 1 == n {
                                last = b.rect;
                                if focus_last && frame == 5 {
                                    b.request_focus();
                                }
                            }
                        }
                    });
                });
                out = (r.response.rect.height(), last);
            });
            done.textures_delta.clear();
        }
        out
    }

    #[test]
    fn a_dialog_grows_with_its_content() {
        let own = draw(&egui::Context::default(), 12, false).0;
        let ctx = egui::Context::default();
        let small = draw(&ctx, 1, false).0;
        assert!(small < own / 2.0);
        assert_eq!(draw(&ctx, 12, false).0, own);
        assert_eq!(draw(&ctx, 1, false).0, small);
    }

    #[test]
    fn each_dialog_is_its_own_window() {
        let ctx = egui::Context::default();
        let mut ids = vec![];
        for title in ["Insert new tag", "Rename Tags", "Insert new tag"] {
            let mut done = ctx.run_ui(Default::default(), |ui| ids.push(show(ui.ctx(), title, |_| {}).response.id));
            done.textures_delta.clear();
        }
        ids.dedup();
        assert!(ids.len() >= 3 && ids[0] != ids[1] && ids[0] == ids[ids.len() - 1]);
    }

    #[test]
    fn a_long_dialog_scrolls_to_focus() {
        let ctx = egui::Context::default();
        let (height, last) = draw(&ctx, 60, false);
        assert!(height <= 600.0 && last.top() > 600.0);
        let (_, last) = draw(&ctx, 60, true);
        assert!(last.bottom() < 600.0, "the button with focus is at {last:?}");
    }

    #[test]
    fn a_list_in_a_dialog_scrolls_to_focus() {
        // the list ends 200 points below its top; above it are 0 or 700 points of the dialog
        for above in [0.0, 700.0] {
            let top = std::cell::Cell::new(0.0);
            let (_, last) = draw_in(&egui::Context::default(), 60, true, |ui, buttons| {
                ui.add_space(above);
                top.set(ui.cursor().top());
                list(ui, ScrollArea::vertical().max_height(200.0), buttons);
            });
            let top = top.get();
            assert!(last.top() >= top && last.bottom() <= top + 200.0, "above {above}: list at {top}, focus at {last:?}");
            assert!(top >= 0.0 && last.bottom() < 600.0, "above {above}: list at {top}, focus at {last:?}");
        }
    }
}
