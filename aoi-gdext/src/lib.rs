use godot::prelude::*;
mod bridge;
mod media;
mod movie;
mod profile_stats;
pub mod registry;
struct Aoi;
#[gdextension(entry_symbol = gdext_rust_init)]
unsafe impl ExtensionLibrary for Aoi {}
mod thumbnails;
