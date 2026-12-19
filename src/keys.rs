//! (From the BlindCraft Launcher, crates/ui/src/keys.rs.)
//!
//! One keyboard model for the whole window (WCAG 2.1.1, 2.4.3):
//!
//! - Tab and Shift+Tab move between controls and groups, in reading order.
//! - Inside a group the screen reader announces as one (a tab list, a radio group, a list of
//!   items), the group is one Tab stop and the arrow keys move within it ([`Roving`]).
//! - Anywhere else the arrow keys don't move focus. egui on its own moves focus with the arrows
//!   to whichever control is nearest on screen, which gives every page a second, unpredictable
//!   way around; [`filter_input`] stops that. Menus, drop-down lists, text fields and sliders keep
//!   their arrow keys.
//! - Escape never drops focus. egui clears focus on Escape; [`restore_after_escape`] puts it back
//!   where it was when nothing else (a dialog closing, Settings closing) chose a new place.

use egui::{Context, Event, Id, Key, Modifiers, RawInput, Response, Sense, Ui};

/// Where the ids of the widgets that use the arrow keys themselves this frame are collected.
fn claims_id() -> Id {
    Id::unique("keys-arrow-claims")
}

/// Where last frame's claims are kept for [`filter_input`].
fn claimed_id() -> Id {
    Id::unique("keys-arrow-claimed")
}

/// The focused widget when Escape was pressed, for [`restore_after_escape`].
fn escaped_id() -> Id {
    Id::unique("keys-escaped-from")
}

/// The widget `id` uses the arrow keys itself while focused (a group, a slider, a list): egui
/// doesn't move focus with them, and [`filter_input`] lets them through.
pub fn claim_arrows(ui: &Ui, id: Id) {
    ui.ctx().data_mut(|d| d.get_temp_mut_or_default::<Vec<Id>>(claims_id()).push(id));
    ui.memory_mut(|m| {
        m.set_focus_lock_filter(id, egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, ..Default::default() });
    });
}

fn is_arrow(key: Key) -> bool {
    matches!(key, Key::ArrowUp | Key::ArrowDown | Key::ArrowLeft | Key::ArrowRight)
}

/// Run on every frame's input before egui sees it (eframe's `raw_input_hook`). Drops plain
/// arrow keys unless focus is on a widget that uses them (a claimed group or slider, a text
/// field) or a menu or drop-down list is open, and remembers where focus was when Escape is
/// pressed.
pub fn filter_input(ctx: &Context, raw: &mut RawInput) {
    let claimed: Vec<Id> = ctx.data_mut(|d| std::mem::take(d.get_temp_mut_or_default::<Vec<Id>>(claims_id())));
    ctx.data_mut(|d| d.insert_temp(claimed_id(), claimed.clone()));
    let focused = ctx.memory(|m| m.focused());
    let popup_open = egui::Popup::is_any_open(ctx);
    let text_field = focused.is_some_and(|id| egui::text_edit::TextEditState::load(ctx, id).is_some());
    let arrows_wanted = popup_open || text_field || focused.is_some_and(|id| claimed.contains(&id));
    if !arrows_wanted {
        raw.events.retain(|e| !matches!(e, Event::Key { key, modifiers, .. } if is_arrow(*key) && modifiers.is_none()));
    }
    let escape = raw.events.iter().any(|e| matches!(e, Event::Key { key: Key::Escape, pressed: true, modifiers, .. } if modifiers.is_none()));
    if escape && !popup_open {
        ctx.data_mut(|d| d.insert_temp(escaped_id(), (focused, text_field)));
    } else {
        ctx.data_mut(|d| d.remove::<(Option<Id>, bool)>(escaped_id()));
    }
}

/// Whether this frame's Escape was pressed in a text field (it should only leave the field, not
/// close the page around it).
pub fn escape_was_in_text_field(ctx: &Context) -> bool {
    ctx.data(|d| d.get_temp::<(Option<Id>, bool)>(escaped_id())).is_some_and(|(_, text)| text)
}

/// At the end of a frame in which Escape cleared focus and nothing chose a new place for it, puts
/// focus back on the control that had it. `chosen` is true when the app has a focus target
/// waiting (a dialog or page that closed sends focus somewhere on purpose).
pub fn restore_after_escape(ctx: &Context, chosen: bool) {
    let Some((Some(id), _)) = ctx.data(|d| d.get_temp::<(Option<Id>, bool)>(escaped_id())) else { return };
    ctx.data_mut(|d| d.remove::<(Option<Id>, bool)>(escaped_id()));
    if chosen || ctx.memory(|m| m.focused()).is_some() {
        return;
    }
    ctx.memory_mut(|m| m.request_focus(id));
}

/// A group that is one Tab stop with the arrow keys inside it: tab lists, radio groups, lists.
/// Only the current item is in the Tab order; Left/Up and Right/Down move to the previous and
/// next item, Home and End to the first and last.
pub struct Roving {
    group: Id,
    count: usize,
    current: usize,
}

impl Roving {
    /// `current` is the item that takes the Tab stop (the selected tab or option).
    pub fn new(group: Id, count: usize, current: usize) -> Self {
        Self { group, count, current: current.min(count.saturating_sub(1)) }
    }

    /// The sense for item `index`: clickable, and focusable only when it is the Tab stop or
    /// was just moved to with an arrow.
    pub fn sense(&self, ui: &Ui, index: usize) -> Sense {
        if index == self.current || self.pending(ui) == Some(index) { Sense::click() } else { Sense::CLICK }
    }

    fn pending_id(&self) -> Id {
        self.group.with("keys-roving-focus")
    }

    fn pending(&self, ui: &Ui) -> Option<usize> {
        ui.ctx().data(|d| d.get_temp::<usize>(self.pending_id()))
    }

    /// Call once per item after allocating it. Puts focus on an item an arrow moved to, and
    /// returns the item to move to when an arrow is pressed on this one.
    pub fn item(&self, ui: &Ui, index: usize, response: &Response) -> Option<usize> {
        if self.pending(ui) == Some(index) {
            response.request_focus();
            ui.ctx().data_mut(|d| d.remove::<usize>(self.pending_id()));
        }
        if !response.has_focus() || self.count == 0 {
            return None;
        }
        claim_arrows(ui, response.id);
        let last = self.count - 1;
        let target = ui.input_mut(|i| {
            if i.consume_key(Modifiers::NONE, Key::ArrowLeft) || i.consume_key(Modifiers::NONE, Key::ArrowUp) {
                Some(if index == 0 { last } else { index - 1 })
            } else if i.consume_key(Modifiers::NONE, Key::ArrowRight) || i.consume_key(Modifiers::NONE, Key::ArrowDown) {
                Some(if index >= last { 0 } else { index + 1 })
            } else if i.consume_key(Modifiers::NONE, Key::Home) {
                Some(0)
            } else if i.consume_key(Modifiers::NONE, Key::End) {
                Some(last)
            } else {
                None
            }
        })?;
        if target == index {
            return None;
        }
        ui.ctx().data_mut(|d| d.insert_temp(self.pending_id(), target));
        ui.ctx().request_repaint();
        Some(target)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(k: Key) -> Event {
        Event::Key { key: k, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }
    }

    #[test]
    fn arrows_are_dropped_unless_something_uses_them() {
        let ctx = Context::default();
        let mut raw = RawInput { events: vec![key(Key::ArrowDown), key(Key::Tab), key(Key::ArrowLeft)], ..Default::default() };
        filter_input(&ctx, &mut raw);
        assert!(matches!(raw.events[0], Event::Key { key: Key::Tab, .. }), "only Tab is left");
        // Shift+Arrow (text selection) is never touched.
        let mut raw = RawInput { events: vec![Event::Key { key: Key::ArrowLeft, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::SHIFT }], ..Default::default() };
        filter_input(&ctx, &mut raw);
        assert_eq!(raw.events.len(), 1);
    }

    #[test]
    fn roving_group_has_one_tab_stop() {
        let ctx = Context::default();
        let mut out = ctx.run_ui(RawInput::default(), |ui| {
            let group = Roving::new(Id::unique("g"), 3, 1);
            assert_eq!(group.sense(ui, 1), Sense::click());
            assert_eq!(group.sense(ui, 0), Sense::CLICK);
            assert_eq!(group.sense(ui, 2), Sense::CLICK);
        });
        out.textures_delta.clear();
    }
}
