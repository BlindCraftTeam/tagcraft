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
//! - A mouse click moves focus to the control it lands on, so the keyboard carries on from there
//!   ([`focus_clicked`], and [`focus_on_click`] for the items of a group).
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

/// Run at the start of a frame: a control that takes focus and was just clicked with the mouse gets
/// it. `opener` is the control that opened the menu or drop-down list that is open, if one is: a
/// click inside it leaves focus on the opener, because the clicked item goes away. Screen readers'
/// own clicks move no focus.
pub fn focus_clicked(ctx: &Context, opener: Option<Id>) {
    let Some(id) = ctx.viewport(|v| v.interact_widgets.clicked) else { return };
    let Some(clicked) = ctx.read_response(id) else { return };
    if let Some(o) = opener.and_then(|o| ctx.read_response(o)).filter(|o| o.layer_id != clicked.layer_id) {
        ctx.memory_mut(|m| m.request_focus(o.id));
    } else if clicked.sense.is_focusable() && clicked.enabled() {
        ctx.memory_mut(|m| m.request_focus(id));
    }
}

/// Whether the mouse has just clicked `id`. A row of a list or tree has to be focusable in the same
/// frame it gets focus, or VoiceOver stays on the whole list.
pub fn just_clicked(ctx: &Context, id: Id) -> bool {
    ctx.viewport(|v| v.interact_widgets.clicked) == Some(id)
}

/// For an item of a group (a tab, a row of a list): only the group's Tab stop is focusable, so
/// [`focus_clicked`] passes the others by. Call it before asking the item whether it has focus.
/// Returns whether it was clicked.
pub fn focus_on_click(response: &Response) -> bool {
    let clicked = just_clicked(&response.ctx, response.id);
    if clicked {
        response.request_focus();
    }
    clicked
}

/// The arrow keys, Home and End in an open menu: from the button that opened it (Down to the first
/// item, Up to the last) and between its items, round from the last to the first. `items` are the
/// ones that can be chosen.
pub fn menu_arrows(ui: &Ui, opener: &Response, items: &[Response]) {
    let at = items.iter().position(|r| r.has_focus());
    if items.is_empty() || (at.is_none() && !opener.has_focus()) {
        return;
    }
    claim_arrows(ui, at.map_or(opener.id, |i| items[i].id));
    let last = items.len() - 1;
    let to = ui.input_mut(|i| {
        if i.consume_key(Modifiers::NONE, Key::ArrowDown) {
            Some(at.map_or(0, |a| if a == last { 0 } else { a + 1 }))
        } else if i.consume_key(Modifiers::NONE, Key::ArrowUp) {
            Some(at.map_or(last, |a| if a == 0 { last } else { a - 1 }))
        } else if i.consume_key(Modifiers::NONE, Key::Home) {
            Some(0)
        } else if i.consume_key(Modifiers::NONE, Key::End) {
            Some(last)
        } else {
            None
        }
    });
    if let Some(to) = to {
        items[to].request_focus();
    }
}

/// Control+Space, also on a Mac, where Command+Space belongs to Spotlight.
pub fn control_space(i: &mut egui::InputState) -> bool {
    i.consume_key(Modifiers::COMMAND, Key::Space) || i.consume_key(Modifiers::CTRL, Key::Space)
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
        focus_on_click(response);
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

    /// A click on a button, on an item of a group and on plain text, each with focus elsewhere.
    #[test]
    fn a_click_moves_focus() {
        let ctx = Context::default();
        let mut rects = [egui::Rect::NOTHING; 3];
        let mut ids = [Id::unique("none"); 3];
        let frame = |events: Vec<Event>, rects: &mut [egui::Rect; 3], ids: &mut [Id; 3]| {
            let mut out = ctx.run_ui(RawInput { events, ..Default::default() }, |ui| {
                focus_clicked(ui.ctx(), None);
                let button = ui.button("button");
                let group = Roving::new(Id::unique("g"), 2, 0);
                let (_, first) = ui.allocate_exact_size(egui::vec2(40.0, 20.0), group.sense(ui, 0));
                group.item(ui, 0, &first);
                let (_, second) = ui.allocate_exact_size(egui::vec2(40.0, 20.0), group.sense(ui, 1));
                group.item(ui, 1, &second);
                let text = ui.add(egui::Label::new("text").sense(Sense::CLICK));
                *rects = [button.rect, second.rect, text.rect];
                *ids = [button.id, second.id, text.id];
            });
            out.textures_delta.clear();
            ctx.memory(|m| m.focused())
        };
        frame(vec![], &mut rects, &mut ids);
        for (n, takes) in [(0, true), (1, true), (2, false)] {
            let pos = rects[n].center();
            let press = |pressed| Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
            frame(vec![Event::PointerMoved(pos)], &mut rects, &mut ids);
            frame(vec![press(true)], &mut rects, &mut ids);
            let focused = frame(vec![press(false)], &mut rects, &mut ids);
            assert_eq!(focused == Some(ids[n]), takes, "control {n}");
        }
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
