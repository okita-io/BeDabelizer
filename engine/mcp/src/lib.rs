//! MCP server for BeDabelizer.
//!
//! An AI agent reaches the editor through this server. The tools either drive the app that
//! is open on the user's computer, so the user watches the changes happen in the window, or
//! work on a headless session when no app is open.

pub mod engine;
pub mod sandbox;
pub mod server;
pub mod tools;

pub use engine::{Engine, Local, Remote};
pub use sandbox::Roots;
pub use server::{Server, Sink};
