//! What egui tells screen readers, corrected for VoiceOver on macOS before it is handed over.
//!
//! - egui's panels are panes, a role macOS hasn't got ("AXUnknown"), and none of its containers has
//!   a size. VoiceOver speaks a control in one when it gets focus, but its cursor doesn't go there,
//!   so its own keys act on something else. Panes without a name are left out of the tree (what is
//!   in them stays), and a container gets the space its contents take.
//! - VoiceOver calls every divider "collapsed", whatever its position. It is given as a slider:
//!   VoiceOver reads how far it is between its least and greatest width, and moves it.
//! - A tree is given the way macOS's own outlines are. Its rows are next to each other, not inside
//!   one another (each has its level), and each has one cell with its text, because VoiceOver's
//!   cursor goes to cells, never to rows. The tree has the focus and the row the person is on is the
//!   selected one, because that is the row VoiceOver's cursor follows. A row that is selected in
//!   TagCraft says so in its name. When a mouse click brings the focus into a tree, VoiceOver stays
//!   on the whole tree and is silent for the arrow keys after it: the clicked row's cell has the
//!   focus then, until the person moves on. A tree with columns (the Checker's) is an outline too:
//!   the cell with a row's text is followed by one for each other column, which says its column's
//!   name. The header row's text comes before the tree: with a header row in it, VoiceOver stops
//!   on the whole tree and doesn't go into it.
//! - egui puts an open menu inside the button that opened it. VoiceOver keeps its place inside a
//!   control: after the menu closed it went back to the menu's item, now gone ("divider, dimmed"),
//!   whenever the button got focus. The menu comes after the button instead. The list of an open
//!   drop-down does the same, and is a menu, as it is in macOS's own pop-up buttons.
//!
//! Orca and NVDA read the tree as egui makes it, so it stays that way on Linux and Windows.

use eframe::egui;
use egui::accesskit::{Action, Node, NodeId, Rect, Role};
use std::collections::{HashMap, HashSet};

/// The trees as they were last given out.
#[derive(Default)]
pub struct VoiceOver {
    /// Each cell's row.
    cells: HashMap<NodeId, NodeId>,
    /// Each tree's row the person is on, or was last.
    current: HashMap<NodeId, NodeId>,
    /// The focus egui gave last.
    focus: Option<NodeId>,
    /// The row a click brought the focus to from outside its tree.
    clicked: Option<NodeId>,
}

impl egui::Plugin for VoiceOver {
    fn debug_name(&self) -> &'static str {
        "voiceover"
    }

    fn output_hook(&mut self, ctx: &egui::Context, output: &mut egui::FullOutput) {
        if let Some(update) = &mut output.platform_output.accesskit_update {
            correct(&mut update.nodes);
            let clicked = ctx.viewport(|v| v.interact_widgets.clicked).map(|id| id.accesskit_id());
            self.outlines(&mut update.nodes, &mut update.focus, clicked);
        }
    }

    fn input_hook(&mut self, ctx: &egui::Context, input: &mut egui::RawInput) {
        let mut wanted = None;
        for event in &mut input.events {
            if let egui::Event::AccessKitActionRequest(request) = event {
                if self.redirect(&mut request.target_node, &mut request.action) && request.action == Action::Focus {
                    wanted = Some(request.target_node);
                }
            }
        }
        ctx.data_mut(|d| d.insert_temp(wanted_id(), wanted));
    }
}

fn wanted_id() -> egui::Id {
    egui::Id::unique("voiceover-wanted-row")
}

/// The one of `rows` VoiceOver has just moved to. Only a tree's Tab stop can take focus from
/// egui, so the tree itself has to move there, as it does for the arrow keys.
pub fn wanted_row(ctx: &egui::Context, mut rows: impl Iterator<Item = egui::Id>) -> Option<egui::Id> {
    let wanted = ctx.data(|d| d.get_temp::<Option<NodeId>>(wanted_id())).flatten()?;
    rows.find(|id| id.accesskit_id() == wanted)
}

/// Remembers which rows of a list are drawn, for [`stays`].
pub fn in_view(ctx: &egui::Context, list: &str, rows: &std::ops::Range<usize>) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::unique(("rows-in-view", list)), rows.clone()));
}

/// Whether a list stays put as focus moves to row `i`. VoiceOver draws its box before the list
/// scrolls, so on macOS that happens only near the ends of what is in view.
pub fn stays(ctx: &egui::Context, list: &str, i: usize) -> bool {
    let rows = ctx.data(|d| d.get_temp::<std::ops::Range<usize>>(egui::Id::unique(("rows-in-view", list))));
    cfg!(target_os = "macos") && rows.is_some_and(|r| r.start + 1 < i && i + 2 < r.end)
}

impl VoiceOver {
    /// Gives each tree the focus of its rows, a selected row and a cell in every row.
    /// `clicked` is what the mouse has just clicked.
    fn outlines(&mut self, nodes: &mut Vec<(NodeId, Node)>, focus: &mut NodeId, clicked: Option<NodeId>) {
        let given = *focus;
        let before = self.focus.replace(given);
        if before != Some(given) {
            self.clicked = None;
        }
        let at: HashMap<NodeId, usize> = nodes.iter().enumerate().map(|(i, (id, _))| (*id, i)).collect();
        let mut current = HashMap::new();
        let mut unseen = HashSet::new();
        self.cells.clear();
        for i in 0..nodes.len() {
            if nodes[i].1.role() != Role::Tree {
                continue;
            }
            let tree = nodes[i].0;
            let headers = headers_first(nodes, &at, i, &mut unseen);
            let mut rows = Vec::new();
            rows_of(nodes, &at, i, &mut rows);
            // rows out of view that stand in for the parents of those in view: no parents here
            rows.retain(|&r| {
                let seen = nodes[r].1.bounds().is_none_or(|b| b.height() > 0.0);
                if !seen {
                    unseen.insert(nodes[r].0);
                }
                seen
            });
            let on = rows.iter().map(|&r| nodes[r].0).find(|id| id == focus);
            if on.is_some() {
                *focus = tree;
                let outside = before.is_none_or(|b| !rows.iter().any(|&r| nodes[r].0 == b));
                if outside && clicked == Some(given) {
                    self.clicked = clicked;
                }
                if self.clicked == Some(given) {
                    *focus = cell_of(given);
                }
            }
            let last = self.current.get(&tree).copied().filter(|id| rows.iter().any(|&r| nodes[r].0 == *id));
            if let Some(row) = on.or(last).or(rows.first().map(|&r| nodes[r].0)) {
                current.insert(tree, row);
                nodes[i].1.add_action(Action::Focus);
                // without it, VoiceOver's press clicks wherever the mouse is
                nodes[i].1.add_action(Action::Click);
            }
            for (n, r) in rows.into_iter().enumerate() {
                let (id, row) = &mut nodes[r];
                let id = *id;
                if row.is_selected() == Some(true) {
                    let name = format!("{}, selected", row.label().unwrap_or_default());
                    row.set_label(name);
                }
                // the row's number in the outline (AXIndex), which VoiceOver finds the selected row by
                row.set_position_in_set(n);
                row.set_selected(current.get(&tree) == Some(&id));
                let mut cell = Node::new(Role::Cell);
                if let Some(name) = row.label() {
                    cell.set_label(name.to_owned());
                }
                if let Some(bounds) = row.bounds() {
                    cell.set_bounds(bounds);
                }
                if row.supports_action(Action::Click) {
                    cell.add_action(Action::Click);
                }
                let cell_id = cell_of(id);
                // the row's own cells: the made one stands for the first
                let kids = row.children().to_vec();
                let is_cell = |c: &NodeId| at.get(c).is_some_and(|&c| nodes[c].1.role() == Role::Cell);
                let (own, inside): (Vec<NodeId>, Vec<NodeId>) = kids.into_iter().partition(is_cell);
                if let Some(first) = own.first() {
                    cell.set_column_index(0);
                    unseen.insert(*first);
                }
                cell.set_children(inside);
                for c in own.iter().skip(1) {
                    let node = &mut nodes[at[c]].1;
                    if let (Some(header), Some(words)) = (node.column_index().and_then(|k| headers.get(k)), node.label()) {
                        let words = format!("{header}: {words}");
                        node.set_label(words);
                    }
                }
                let own: Vec<NodeId> = std::iter::once(cell_id).chain(own.into_iter().skip(1)).collect();
                self.cells.extend(own.iter().map(|c| (*c, id)));
                nodes[r].1.set_children(own);
                nodes.push((cell_id, cell));
            }
        }
        self.current = current;
        if !unseen.is_empty() {
            // with what is left inside them: a node outside the tree makes AccessKit panic
            let mut inside: Vec<NodeId> = unseen.iter().copied().collect();
            while let Some(id) = inside.pop() {
                for child in at.get(&id).map_or(&[][..], |&i| nodes[i].1.children()) {
                    if unseen.insert(*child) {
                        inside.push(*child);
                    }
                }
            }
            nodes.retain(|(id, _)| !unseen.contains(id));
            for (_, node) in nodes.iter_mut() {
                if node.children().iter().any(|c| unseen.contains(c)) {
                    let left: Vec<NodeId> = node.children().iter().copied().filter(|c| !unseen.contains(c)).collect();
                    node.set_children(left);
                }
            }
        }
    }

    /// What VoiceOver does with a tree or a cell is meant for a row. Selecting a row is moving to
    /// it; pressing its cell is a click on the row. Whether `target` is a row now.
    fn redirect(&self, target: &mut NodeId, action: &mut Action) -> bool {
        if let Some(row) = self.cells.get(target) {
            *target = *row;
        } else if let Some(row) = self.current.get(target) {
            *target = *row;
        } else if *action == Action::Click && self.cells.values().any(|row| row == target) {
            *action = Action::Focus;
        } else {
            return false;
        }
        true
    }
}

fn cell_of(row: NodeId) -> NodeId {
    NodeId(row.0 ^ 0x7467_6365_6c6c)
}

/// Puts the text of a tree's header row just before the tree, and takes the row out into `gone`.
/// Returns the columns' names.
fn headers_first(nodes: &mut [(NodeId, Node)], at: &HashMap<NodeId, usize>, i: usize, gone: &mut HashSet<NodeId>) -> Vec<String> {
    let kids = nodes[i].1.children().to_vec();
    let (rows, rest): (Vec<NodeId>, Vec<NodeId>) = kids.into_iter().partition(|id| at.get(id).is_some_and(|&c| nodes[c].1.role() == Role::Row));
    let mut names = Vec::new();
    if rows.is_empty() {
        return names;
    }
    let mut words = Vec::new();
    let mut look: Vec<NodeId> = rows.iter().rev().copied().collect();
    while let Some(id) = look.pop() {
        gone.insert(id);
        let Some(&c) = at.get(&id) else { continue };
        let inside = std::mem::replace(&mut nodes[c].1, Node::new(Role::GenericContainer));
        if inside.role() == Role::ColumnHeader {
            names.push(inside.label().unwrap_or_default().to_owned());
            words.extend_from_slice(inside.children());
        } else {
            look.extend(inside.children().iter().rev());
        }
    }
    let tree = nodes[i].0;
    nodes[i].1.set_children(rest);
    nodes[i].1.clear_bounds();
    size(nodes, at, i);
    if let Some((_, parent)) = nodes.iter_mut().find(|(_, n)| n.children().contains(&tree)) {
        let mut kids = parent.children().to_vec();
        let place = kids.iter().position(|k| *k == tree).unwrap_or(0);
        kids.splice(place..place, words);
        parent.set_children(kids);
    }
    names
}

/// A tree's rows, also those in containers inside it.
fn rows_of(nodes: &[(NodeId, Node)], at: &HashMap<NodeId, usize>, i: usize, out: &mut Vec<usize>) {
    for child in nodes[i].1.children() {
        let Some(&c) = at.get(child) else { continue };
        if nodes[c].1.role() == Role::TreeItem {
            out.push(c);
        } else {
            rows_of(nodes, at, c, out);
        }
    }
}

pub fn correct(nodes: &mut [(NodeId, Node)]) {
    let at: HashMap<NodeId, usize> = nodes.iter().enumerate().map(|(i, (id, _))| (*id, i)).collect();
    for i in 0..nodes.len() {
        if nodes[i].1.role() == Role::TreeGrid {
            nodes[i].1.set_role(Role::Tree);
        }
        if nodes[i].1.role() == Role::Tree {
            flatten(nodes, &at, i);
        }
        let node = &mut nodes[i].1;
        if node.role() == Role::Pane && node.label().is_none() {
            node.set_role(Role::GenericContainer);
        }
        if node.role() == Role::ListBoxOption {
            node.set_role(Role::MenuItem);
            if node.is_selected() == Some(true) {
                let name = format!("{}, selected", node.label().unwrap_or_default());
                node.set_label(name);
            }
            node.clear_selected();
        }
        if node.role() == Role::Splitter {
            node.set_role(Role::Slider);
            percent(node);
        }
    }
    menus_out(nodes, &at);
    for i in 0..nodes.len() {
        size(nodes, &at, i);
    }
}

/// Puts each open menu after the button it is in, and each open list after its drop-down.
fn menus_out(nodes: &mut [(NodeId, Node)], at: &HashMap<NodeId, usize>) {
    let opens = |nodes: &[(NodeId, Node)], id: &NodeId| at.get(id).is_some_and(|&i| matches!(nodes[i].1.role(), Role::Button | Role::ComboBox));
    for i in 0..nodes.len() {
        if !nodes[i].1.children().iter().any(|c| opens(nodes, c)) {
            continue;
        }
        let mut kids = Vec::new();
        for child in nodes[i].1.children().to_vec() {
            kids.push(child);
            if !opens(nodes, &child) {
                continue;
            }
            let button = at[&child];
            let (menus, own): (Vec<NodeId>, Vec<NodeId>) = nodes[button].1.children().iter().copied().partition(|c| holds_menu(nodes, at, *c));
            if !menus.is_empty() {
                for m in &menus {
                    list_to_menu(nodes, at, *m);
                }
                nodes[button].1.set_children(own);
                kids.extend(menus);
            }
        }
        nodes[i].1.set_children(kids);
    }
}

fn list_to_menu(nodes: &mut [(NodeId, Node)], at: &HashMap<NodeId, usize>, id: NodeId) {
    let Some(&i) = at.get(&id) else { return };
    if nodes[i].1.role() == Role::ListBox {
        nodes[i].1.set_role(Role::Menu);
    } else {
        for child in nodes[i].1.children().to_vec() {
            list_to_menu(nodes, at, child);
        }
    }
}

/// Whether `id` is a menu or a list, or a container with one in it.
fn holds_menu(nodes: &[(NodeId, Node)], at: &HashMap<NodeId, usize>, id: NodeId) -> bool {
    at.get(&id).is_some_and(|&i| {
        let node = &nodes[i].1;
        matches!(node.role(), Role::Menu | Role::ListBox) || node.role() == Role::GenericContainer && node.children().iter().any(|c| holds_menu(nodes, at, *c))
    })
}

/// Puts the rows inside other rows next to them, in the order they are shown. egui has containers
/// (a scroll area) between a tree and its rows; those stay.
fn flatten(nodes: &mut [(NodeId, Node)], at: &HashMap<NodeId, usize>, i: usize) {
    let mut out = Vec::new();
    for child in nodes[i].1.children().to_vec() {
        out.push(child);
        let Some(&c) = at.get(&child) else { continue };
        flatten(nodes, at, c);
        if nodes[c].1.role() == Role::TreeItem {
            lift(nodes, at, c, &mut out);
        }
    }
    nodes[i].1.set_children(out);
}

/// Takes the rows out of a row whose own contents are flat already.
fn lift(nodes: &mut [(NodeId, Node)], at: &HashMap<NodeId, usize>, i: usize, out: &mut Vec<NodeId>) {
    let mut own = Vec::new();
    for child in nodes[i].1.children().to_vec() {
        match at.get(&child) {
            Some(&c) if nodes[c].1.role() == Role::TreeItem => out.push(child),
            Some(&c) => {
                lift(nodes, at, c, out);
                own.push(child);
            }
            None => own.push(child),
        }
    }
    nodes[i].1.set_children(own);
}

/// The node's place and size; one that has none gets the space its contents take.
fn size(nodes: &mut [(NodeId, Node)], at: &HashMap<NodeId, usize>, i: usize) -> Option<Rect> {
    let place = |n: &Node, r: Rect| n.transform().map_or(r, |t| t.transform_rect_bbox(r));
    // the window's own size comes from the window
    if nodes[i].1.bounds().is_none() && nodes[i].1.role() != Role::Window {
        let mut all: Option<Rect> = None;
        for child in nodes[i].1.children().to_vec() {
            let Some(r) = at.get(&child).and_then(|&c| size(nodes, at, c)) else { continue };
            all = Some(all.map_or(r, |a| a.union(r)));
        }
        nodes[i].1.set_bounds(all?);
    }
    let node = &nodes[i].1;
    node.bounds().map(|r| place(node, r))
}

/// Cuts off what sticks out at the right of the panel a row is in, for VoiceOver's box.
pub fn keep_in(node: &mut Node, panel: egui::Rect) {
    if let Some(mut r) = node.bounds() {
        r.x1 = r.x1.min(f64::from(panel.max.x)).max(r.x0);
        node.set_bounds(r);
    }
}

fn percent(node: &mut Node) {
    if let Some(v) = node.numeric_value() {
        node.set_numeric_value((v * 100.0).round());
    }
    if let Some(v) = node.min_numeric_value() {
        node.set_min_numeric_value((v * 100.0).round());
    }
    if let Some(v) = node.max_numeric_value() {
        node.set_max_numeric_value((v * 100.0).round());
    }
    if let Some(v) = node.numeric_value_step() {
        node.set_numeric_value_step(v * 100.0);
    }
    // egui would take a value set in percent for a fraction; the step actions stay
    node.remove_action(Action::SetValue);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn containers_get_their_contents_size_and_dividers_percent() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            egui::Panel::left("tree").show(ui, |ui| {
                ui.scope_builder(egui::UiBuilder::new().accessibility_role(Role::Group).accessibility_label("Tags"), |ui| {
                    let _ = ui.button("Rename");
                    let _ = ui.button("Delete");
                });
            });
        });
        out.textures_delta.clear();
        let mut nodes = out.platform_output.accesskit_update.unwrap().nodes;
        assert!(nodes.iter().any(|(_, n)| n.role() == Role::Pane), "egui stopped using panes: is this still needed?");
        correct(&mut nodes);
        let named = |role, name: &str| &nodes.iter().find(|(_, n)| n.role() == role && n.label() == Some(name)).unwrap().1;
        let (group, first, last) = (named(Role::Group, "Tags").bounds().unwrap(), named(Role::Button, "Rename").bounds().unwrap(), named(Role::Button, "Delete").bounds().unwrap());
        assert_eq!(group, first.union(last));
        assert!(nodes.iter().all(|(_, n)| n.role() != Role::Pane));
        let divider = &nodes.iter().find(|(_, n)| n.role() == Role::Slider).unwrap().1;
        assert!(divider.numeric_value().unwrap() >= 1.0, "{:?}", divider.numeric_value());
        assert!(!divider.supports_action(Action::SetValue));
    }

    #[test]
    fn an_open_menu_comes_after_its_button() {
        let node = |role, children: &[u64]| {
            let mut n = Node::new(role);
            n.set_children(children.iter().map(|c| NodeId(*c)).collect::<Vec<_>>());
            n
        };
        // 1: a button 2 with a label 3 and a container 4 with a menu 5; a button 6
        let mut nodes = vec![
            (NodeId(1), node(Role::GenericContainer, &[2, 6, 7])),
            (NodeId(2), node(Role::Button, &[3, 4])),
            (NodeId(3), node(Role::Label, &[])),
            (NodeId(4), node(Role::GenericContainer, &[5])),
            (NodeId(5), node(Role::Menu, &[])),
            (NodeId(6), node(Role::Button, &[])),
            (NodeId(7), node(Role::ComboBox, &[8])),
            (NodeId(8), node(Role::ListBox, &[9])),
            (NodeId(9), node(Role::ListBoxOption, &[])),
        ];
        correct(&mut nodes);
        assert_eq!(nodes[0].1.children(), [NodeId(2), NodeId(4), NodeId(6), NodeId(7), NodeId(8)]);
        assert_eq!([nodes[7].1.role(), nodes[8].1.role()], [Role::Menu, Role::MenuItem]);
        assert_eq!(nodes[1].1.children(), [NodeId(3)]);
    }

    #[test]
    fn a_trees_rows_are_all_in_the_tree() {
        let node = |role, children: &[u64]| {
            let mut n = Node::new(role);
            n.set_children(children.iter().map(|c| NodeId(*c)).collect::<Vec<_>>());
            n
        };
        // 1 tree: a scroll area 8 with 2 (3 (a container 9 with 4), a label 5) and 6; a scroll bar 7
        let mut nodes = vec![
            (NodeId(1), node(Role::Tree, &[8, 7])),
            (NodeId(2), node(Role::TreeItem, &[3, 5])),
            (NodeId(3), node(Role::TreeItem, &[9])),
            (NodeId(4), node(Role::TreeItem, &[])),
            (NodeId(5), node(Role::Label, &[])),
            (NodeId(6), node(Role::TreeItem, &[])),
            (NodeId(7), node(Role::ScrollBar, &[])),
            (NodeId(8), node(Role::GenericContainer, &[2, 6])),
            (NodeId(9), node(Role::GenericContainer, &[4])),
        ];
        correct(&mut nodes);
        let kids = |i: usize| nodes[i].1.children().iter().map(|c| c.0).collect::<Vec<_>>();
        assert_eq!(kids(0), [8, 7]);
        assert_eq!(kids(7), [2, 3, 4, 6]);
        assert_eq!(kids(1), [5]);
        assert_eq!(kids(2), [9]);
        assert!(kids(8).is_empty());
    }

    #[test]
    fn a_tree_is_an_outline_with_cells() {
        let row = |name: &str, selected: bool| {
            let mut n = Node::new(Role::TreeItem);
            n.set_label(name.to_owned());
            n.set_selected(selected);
            n.add_action(Action::Click);
            n
        };
        let mut tree = Node::new(Role::Tree);
        tree.set_children(vec![NodeId(2), NodeId(3)]);
        let start = vec![(NodeId(1), tree), (NodeId(2), row("H1", true)), (NodeId(3), row("P", false))];
        let mut vo = VoiceOver::default();
        let mut nodes = start.clone();
        let mut focus = NodeId(3);
        vo.outlines(&mut nodes, &mut focus, None);
        assert_eq!(focus, NodeId(1));
        assert_eq!((nodes[1].1.position_in_set(), nodes[2].1.position_in_set()), (Some(0), Some(1)));
        assert_eq!((nodes[1].1.is_selected(), nodes[2].1.is_selected()), (Some(false), Some(true)));
        assert_eq!(nodes[1].1.label(), Some("H1, selected"));
        let cell = nodes[2].1.children()[0];
        assert_eq!(nodes.iter().find(|(id, _)| *id == cell).unwrap().1.label(), Some("P"));

        // a row that only stands in for a parent out of view is left out
        nodes = start.clone();
        nodes[1].1.set_bounds(Rect::new(0.0, 5.0, 90.0, 5.0));
        VoiceOver::default().outlines(&mut nodes, &mut NodeId(3), None);
        assert!(!nodes.iter().any(|(id, _)| *id == NodeId(2)));
        assert_eq!(nodes[0].1.children(), [NodeId(3)]);

        // with the focus elsewhere, the tree keeps its row
        nodes = start.clone();
        focus = NodeId(9);
        vo.outlines(&mut nodes, &mut focus, None);
        assert_eq!((focus, nodes[2].1.is_selected()), (NodeId(9), Some(true)));

        // a click from outside the tree: the row's cell has the focus until the person moves on
        let tree = NodeId(1);
        for (on, clicked, given) in [(3, Some(3), cell), (3, None, cell), (2, None, tree), (3, Some(3), tree)] {
            focus = NodeId(on);
            vo.outlines(&mut start.clone(), &mut focus, clicked.map(NodeId));
            assert_eq!(focus, given, "{on} {clicked:?}");
        }

        let sent = |target, action| {
            let (mut t, mut a) = (target, action);
            vo.redirect(&mut t, &mut a);
            (t, a)
        };
        assert_eq!(sent(cell, Action::Click), (NodeId(3), Action::Click));
        assert_eq!(sent(NodeId(2), Action::Click), (NodeId(2), Action::Focus));
        assert_eq!(sent(NodeId(1), Action::Focus), (NodeId(3), Action::Focus));
        assert_eq!(sent(NodeId(1), Action::Click), (NodeId(3), Action::Click));
        assert_eq!(sent(NodeId(9), Action::Click), (NodeId(9), Action::Click));
    }

    /// The Checker's rows: the made cell has the row's text, and Count is the cell after it.
    #[test]
    fn a_tree_with_columns_keeps_them() {
        let node = |role, label: &str, children: &[u64]| {
            let mut n = Node::new(role);
            n.set_label(label.to_owned());
            n.set_children(children.iter().map(|c| NodeId(*c)).collect::<Vec<_>>());
            n
        };
        let mut nodes = vec![
            (NodeId(1), node(Role::TreeGrid, "Checker results", &[2, 5])),
            (NodeId(10), node(Role::Window, "", &[1])),
            (NodeId(11), node(Role::Label, "Issue", &[])),
            (NodeId(2), node(Role::Row, "", &[3, 4])),
            (NodeId(3), node(Role::ColumnHeader, "Issue", &[11])),
            (NodeId(4), node(Role::ColumnHeader, "Count", &[])),
            (NodeId(5), node(Role::TreeItem, "PDF/UA: 2 errors", &[6, 7, 8])),
            (NodeId(6), node(Role::Cell, "PDF/UA", &[])),
            (NodeId(7), node(Role::Cell, "2 errors", &[])),
            (NodeId(8), node(Role::TreeItem, "Title: 1 error", &[9])),
            (NodeId(9), node(Role::Cell, "Title: 1 error", &[])),
        ];
        nodes[7].1.set_column_index(0);
        nodes[8].1.set_column_index(1);
        let mut focus = NodeId(5);
        let mut vo = VoiceOver::default();
        correct(&mut nodes);
        vo.outlines(&mut nodes, &mut focus, None);
        let get = |id: NodeId| nodes.iter().find(|(i, _)| *i == id).map(|(_, n)| n);
        let table = get(NodeId(1)).unwrap();
        assert_eq!((table.role(), table.children()), (Role::Tree, &[NodeId(5), NodeId(8)][..]));
        assert_eq!(get(NodeId(10)).unwrap().children(), [NodeId(11), NodeId(1)], "the header's text comes before the tree");
        let cells = get(NodeId(5)).unwrap().children();
        assert_eq!(cells.iter().map(|c| get(*c).unwrap().label().unwrap()).collect::<Vec<_>>(), ["PDF/UA: 2 errors", "Count: 2 errors"]);
        assert!([2, 3, 4, 6, 9].iter().all(|id| get(NodeId(*id)).is_none()), "nothing outside the tree");
        let (mut t, mut a) = (NodeId(7), Action::Click);
        vo.redirect(&mut t, &mut a);
        assert_eq!((t, a), (NodeId(5), Action::Click));
    }

    /// TagCraft's own rows in egui, scrolled so that the parents of the rows in view are out of
    /// view: AccessKit takes every update (it stops the program over a node outside the tree).
    #[test]
    fn a_scrolled_tree_is_whole() {
        struct Changes;
        impl accesskit_consumer::TreeChangeHandler for Changes {
            fn node_added(&mut self, _: &accesskit_consumer::NodeRef) {}
            fn node_updated(&mut self, _: &accesskit_consumer::NodeRef, _: &accesskit_consumer::NodeRef) {}
            fn focus_moved(&mut self, _: Option<&accesskit_consumer::NodeRef>, _: Option<&accesskit_consumer::NodeRef>) {}
            fn node_removed(&mut self, _: &accesskit_consumer::NodeRef) {}
        }
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        ctx.add_plugin(VoiceOver::default());
        let id = |i: usize| egui::Id::unique(("row", i));
        // 0 (1 (2, 3, 4 ...))
        let parent = |i: usize| (i > 0).then(|| if i == 1 { 0 } else { 1 });
        let mut tree: Option<accesskit_consumer::Tree> = None;
        for first in [0, 1, 2, 5, 9, 3, 0] {
            for _ in 0..2 {
                let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                    ui.scope_builder(egui::UiBuilder::new().accessibility_role(Role::Tree).accessibility_label("Rows"), |ui| {
                        egui::ScrollArea::vertical().show(ui, |ui| {
                            crate::app::tree_stand_ins(ui, first, 20, parent, |i| (id(i), 0, format!("Row {i}")));
                            for i in first..first + 6 {
                                crate::app::tree_row_under(ui, parent(i).map(id), |ui| {
                                    let (rect, _) = ui.allocate_exact_size(egui::vec2(90.0, 20.0), egui::Sense::hover());
                                    let r = ui.interact(rect, id(i), if i == first + 2 { egui::Sense::click() } else { egui::Sense::CLICK });
                                    r.widget_info(|| egui::WidgetInfo::labeled(Role::TreeItem, true, format!("Row {i}")));
                                    if i == first + 2 {
                                        r.request_focus();
                                    }
                                });
                            }
                        });
                    });
                });
                out.textures_delta.clear();
                let update = out.platform_output.accesskit_update.take().unwrap();
                let rows = update.nodes.iter().filter(|(_, n)| n.role() == Role::TreeItem).count();
                assert_eq!(rows, 6);
                match &mut tree {
                    None => tree = Some(accesskit_consumer::Tree::new(update, true)),
                    Some(t) => t.update_and_process_changes(update, &mut Changes),
                }
            }
        }
    }
}
