//! A native GPUI terminal backed by an `AttachStream` and Alacritty's parser.
//!
//! Construct with `cx.new(|cx| TerminalView::new(stream, settings, colors, window, cx))`.
//! The view owns the attach lifetime; dropping it detaches. The caller keeps the
//! CoreClient's Tokio runtime alive. No runtime is needed on GPUI's UI thread.
//! `TerminalView::preview` provides the same renderer without a remote stream.

pub mod colors;
pub mod copy_mode;
mod element;
pub mod find;
mod input;
pub mod keys;
pub mod links;
mod session;
mod text;
mod view;

pub use element::TerminalElement;
pub use session::{GridSize, TerminalSession};
pub use view::{TerminalEvent, TerminalView};

#[cfg(test)]
mod protocol_tests;
