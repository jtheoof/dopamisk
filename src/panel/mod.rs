//! The config panel on gpui (feature `panel-gpui`), to replace the iced
//! one. Built up in steps: for now its toolkit-neutral parts, its theme
//! and its widgets.

mod eve_theme;
#[cfg(feature = "panel-gpui")]
mod kit;
#[cfg(test)]
mod literals;
mod store;
#[cfg(feature = "panel-gpui")]
mod theme;
mod tokens;
