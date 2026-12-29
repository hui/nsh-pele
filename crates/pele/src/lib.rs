//! A Rust port of [Pele](https://github.com/obsidianmd/pele), a fast Mermaid renderer.

#[macro_use]
extern crate pele_text;

pub mod core;
pub mod detect;
mod diagrams;
pub mod error;
pub mod js;
pub mod layout;
pub mod preprocess;
pub mod svg;
pub mod text;
pub mod types;
pub mod util;
pub mod value;

pub use core::{Parsed, detect_type, parse, render, supports};
pub use error::{ErrorCode, PeleError, Result};
pub use types::{LinkInfo, RenderOptions, Rendered};
pub use value::{Config, Value};
