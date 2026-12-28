//! Tooltips that are no Tab stop. With a screen reader running, egui makes every label one, a
//! tooltip's too: the Tab key would go from a control to its tooltip, whose text the screen
//! reader has just read as the control's description.

use eframe::egui::{self, accesskit, Sense, WidgetText};

pub trait Tip {
    /// Shows `text` when the pointer rests on the control, and gives it to screen readers as
    /// the control's description (and its name, if it has none).
    fn tip(self, text: impl Into<WidgetText>) -> Self;
    /// The same, shown when the control can't be used.
    fn disabled_tip(self, text: impl Into<WidgetText>) -> Self;
}

impl Tip for egui::Response {
    fn tip(self, text: impl Into<WidgetText>) -> Self {
        let text = text.into();
        describe(&self, text.text());
        self.on_hover_ui(|ui| show(ui, text))
    }

    fn disabled_tip(self, text: impl Into<WidgetText>) -> Self {
        let text = text.into();
        describe(&self, text.text());
        self.on_disabled_hover_ui(|ui| show(ui, text))
    }
}

fn describe(r: &egui::Response, text: &str) {
    if !r.ctx.has_accesskit_node(r.id) {
        return;
    }
    r.ctx.accesskit_node_builder(r.id, |node| {
        if node.description().is_none() {
            node.set_description(text);
        }
        if node.role() != accesskit::Role::Label && node.labelled_by().is_empty() && node.label().is_none_or(str::is_empty) {
            node.set_label(text);
        }
    });
}

fn show(ui: &mut egui::Ui, text: WidgetText) {
    // as egui's own tooltips: text that changes doesn't make them narrower and narrower
    // (and never wider than the window, where that is narrow)
    ui.set_max_width(ui.spacing().tooltip_width.min(ui.ctx().content_rect().width() - 24.0));
    ui.add(egui::Label::new(text).sense(Sense::hover()));
}
