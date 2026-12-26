//! A tree view: names inside names, such as folders. Down and Up move
//! through what is visible, Home and End jump, Right opens a closed item or
//! goes to its first child, Left closes an open one or goes out to its
//! parent, a letter moves to the next name that starts with it, and Enter or
//! Space chooses. It is one Tab stop.
//!
//! `Target::Item` and `Reply::chose` count the items from the top, all of
//! them, visible or not: an item keeps its number when others open or close.

use crate::part::{bool_text, open_text, Part};
use crate::roving::{step, typeahead, Orientation};
use crate::{Key, Reply, Target};
use ui::element::{BuildError, Element};

/// An item to build a tree from: its name and what is inside.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Branch {
    pub name: String,
    pub inside: Vec<Branch>,
}

impl Branch {
    pub fn new(name: &str, inside: Vec<Branch>) -> Branch {
        Branch { name: name.to_string(), inside }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Item {
    name: String,
    parent: Option<usize>,
    /// The items directly inside.
    children: Vec<usize>,
    open: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TreeView {
    items: Vec<Item>,
    top: Vec<usize>,
    focused: usize,
    chosen: Option<usize>,
}

impl TreeView {
    /// A tree with everything closed and nothing chosen.
    pub fn new(branches: &[Branch]) -> TreeView {
        let mut tree = TreeView { items: Vec::new(), top: Vec::new(), focused: 0, chosen: None };
        tree.top = tree.add(branches, None);
        tree
    }

    fn add(&mut self, branches: &[Branch], parent: Option<usize>) -> Vec<usize> {
        let mut added = Vec::new();
        for branch in branches {
            let at = self.items.len();
            self.items.push(Item { name: branch.name.clone(), parent, children: Vec::new(), open: false });
            self.items[at].children = self.add(&branch.inside, Some(at));
            added.push(at);
        }
        added
    }

    pub fn chosen(&self) -> Option<usize> {
        self.chosen
    }

    pub fn is_open(&self, item: usize) -> bool {
        self.items.get(item).is_some_and(|item| item.open)
    }

    /// The items not inside a closed one, from the top.
    pub fn visible(&self) -> Vec<usize> {
        // Items are numbered from the top, so a parent is always seen first.
        let mut shows = Vec::with_capacity(self.items.len());
        for item in &self.items {
            shows.push(item.parent.is_none_or(|parent| self.items[parent].open && shows[parent]));
        }
        (0..shows.len()).filter(|&at| shows[at]).collect()
    }

    /// The mark beside `item` was clicked: opens or closes it. Focus inside
    /// one that closes comes out to it.
    pub fn toggle(&mut self, item: usize) -> Reply {
        if self.items.get(item).is_none_or(|item| item.children.is_empty()) {
            return Reply::default();
        }
        self.items[item].open = !self.items[item].open;
        if self.visible().contains(&self.focused) { Reply::default() } else { self.go(item) }
    }

    /// The name of `item` was clicked: chosen.
    pub fn click(&mut self, item: usize) -> Reply {
        if item >= self.items.len() {
            return Reply::default();
        }
        self.chosen = Some(item);
        Reply { chose: Some(item), ..self.go(item) }
    }

    fn go(&mut self, item: usize) -> Reply {
        self.focused = item;
        Reply::focus(Target::Item(item))
    }

    pub fn key(&mut self, key: Key) -> Reply {
        let Some(item) = self.items.get(self.focused) else { return Reply::default() };
        match key {
            Key::Enter | Key::Space => self.click(self.focused),
            Key::Right if !item.open => self.toggle(self.focused),
            Key::Right => self.go(item.children[0]),
            Key::Left if item.open => self.toggle(self.focused),
            Key::Left => item.parent.map_or(Reply::default(), |parent| self.go(parent)),
            _ => {
                let visible = self.visible();
                let disabled = vec![false; visible.len()];
                let at = visible.iter().position(|&item| item == self.focused).unwrap_or(0);
                let to = if let Key::Char(c) = key {
                    let names: Vec<&str> = visible.iter().map(|&item| self.items[item].name.as_str()).collect();
                    typeahead(&names, &disabled, at, c)
                } else {
                    step(&disabled, at, key, Orientation::Vertical, false)
                };
                to.map_or(Reply::default(), |to| self.go(visible[to]))
            }
        }
    }

    /// The tree, named `label`. What is inside a closed item is not built.
    pub fn view(&self, label: &str) -> Result<Element, BuildError> {
        Part::new("ul", "tree")
            .attr("role", "tree")
            .attr("aria-label", label)
            .children(self.level(&self.top, 1))
            .build()
    }

    fn level(&self, items: &[usize], depth: usize) -> Vec<Result<Element, BuildError>> {
        let build = |(position, &at): (usize, &usize)| {
            let item = &self.items[at];
            let leaf = item.children.is_empty();
            let built = Part::new("li", "item")
                .attr("role", "treeitem")
                .attr("aria-label", &item.name)
                .attr("aria-level", depth.to_string())
                .attr("aria-posinset", (position + 1).to_string())
                .attr("aria-setsize", items.len().to_string())
                .attr("aria-selected", bool_text(self.chosen == Some(at)))
                .attr_if(!leaf, "aria-expanded", bool_text(item.open))
                .attr_if(!leaf, "data-state", open_text(item.open))
                .attr("tabindex", if at == self.focused { "0" } else { "-1" })
                .child(Part::new("span", "name").text(&item.name).build());
            if item.open {
                let inside = self.level(&item.children, depth + 1);
                built.child(Part::new("ul", "inside").attr("role", "group").children(inside).build()).build()
            } else {
                built.build()
            }
        };
        items.iter().enumerate().map(build).collect()
    }
}
