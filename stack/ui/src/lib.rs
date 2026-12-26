//! `ui`: the core of a Rattle UI library, of our own design.
//! See rfcs/0058-front-end.md and issue #56.
//!
//! Owns: the element tree, server-side rendering and diffing, and a local
//! component registry for the CLI. The element tree, rendering and diffing
//! are pure: no I/O and no platform calls, so they can be proved. The registry
//! reads and writes only the local paths it is given; it never uses a network.
//! Renderers for the browser, desktop and mobile live elsewhere and only read
//! patches.
//!
//! These files are in Rattle's Rust dialect (`.rs`), so the same source also
//! builds with rustc. Contracts come when a file is renamed to `.rt`.

pub mod a11y;
pub mod css_module;
pub mod diff;
pub mod element;
pub mod format;
pub mod head;
pub mod html;
pub mod i18n;
pub mod island;
pub mod lint;
pub mod page_assets;
pub mod markup;
pub mod props;
pub mod render;
pub mod registry;
pub mod server_only;
pub mod style;
pub mod svg;
pub mod utility;

#[cfg(test)]
mod tests;
