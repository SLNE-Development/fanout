//! The `fanout` CLI as a library: Hub client, local tools and the MCP server, so they can be tested and
//! reused. The binary is `src/main.rs`.

pub mod app;
pub mod cli;
pub mod config;
pub mod error;
pub mod hub;
pub mod local;
pub mod make_video;
pub mod mcp;
pub mod oauth;
pub mod output;
pub mod progress;
pub mod session;
pub mod upload;

pub use error::{Error, Result};
