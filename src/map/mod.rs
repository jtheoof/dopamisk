//! The region map (`dopamisk map`), a proof of concept on gpui, built
//! with the `map` feature. It runs in its own process: gpui and the
//! panel's iced each want the main thread.

pub mod data;
pub mod fonts;
