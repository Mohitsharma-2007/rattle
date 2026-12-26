//! Accessible primitive components: dialog, alert dialog, popover, hover
//! card, menu, context menu, tabs, accordion, slider, switch, tooltip,
//! select, combobox, number field, calendar, date picker, colour picker,
//! toggle group, toolbar, navigation menu, sidebar, data table, tree view,
//! virtual list, scroll area, pull to refresh, resizable panels, carousel,
//! toast, progress, loading, avatar, badge, separator, breadcrumb,
//! pagination, and the document of a rich text editor. Each
//! is a plain state value, with a `key` method for the keyboard on the ones
//! that are operated, and a view that builds an element tree with the roles,
//! states and relations a screen reader needs, so an app gets keyboard use,
//! focus and announcements right by default.
//!
//! Owns: each component's state, its keyboard behavior and its markup.
//! Never absorbs: styling or any platform call. Every part carries
//! `data-part` (what it is) and `data-state` (open, closed, on, off,
//! active ...) for any stylesheet to hook, and the views are element trees,
//! so every renderer shows them. Moving focus is the renderer's: a key
//! method says where focus goes and the renderer moves it. Tested in
//! `tests/`, one file per component, through `ui::a11y`'s tree and focus
//! order.

pub mod accordion;
pub mod alert_dialog;
pub mod avatar;
pub mod badge;
pub mod breadcrumb;
pub mod calendar;
pub mod carousel;
pub mod color_picker;
pub mod combobox;
pub mod context_menu;
pub mod data_table;
pub mod date_picker;
pub mod dialog;
pub mod hover_card;
pub mod key;
pub mod loading;
pub mod menu;
pub mod navigation_menu;
pub mod number_field;
pub mod pagination;
mod part;
pub mod popover;
pub mod progress;
pub mod pull_to_refresh;
pub mod resizable_panels;
pub mod rich_text;
pub mod roving;
pub mod scroll_area;
pub mod select;
pub mod separator;
pub mod sidebar;
pub mod slider;
pub mod switch;
pub mod tabs;
pub mod toast;
pub mod toggle_group;
pub mod toolbar;
pub mod tooltip;
pub mod tree_view;
pub mod virtual_list;
pub mod week;

pub use key::Key;

/// Where focus goes after a key, for the renderer to move it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// The element that opened the component (a menu's button, a select,
    /// a combobox's text box, the area of a context menu).
    Trigger,
    /// The item at this index (a menu item, a tab, an accordion header,
    /// a day of a calendar, a name in a tree, a row of a list).
    Item(usize),
}

/// What a key did: where focus goes, and the item chosen, if any.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Reply {
    pub focus: Option<Target>,
    pub chose: Option<usize>,
}

impl Reply {
    pub(crate) fn focus(target: Target) -> Reply {
        Reply { focus: Some(target), chose: None }
    }
}

#[cfg(test)]
mod tests;
