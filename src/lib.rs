//! Kovan's core: the tools, the permissions, the MCP server and the drivers that run the models.
//! The interface (`kovan.exe`) and the command line (`kovan-cli.exe`) use the same core.

pub mod api;
pub mod bridge;
pub mod desktop;
pub mod document;
pub mod engines;
pub mod files;
pub mod history;
pub mod lang;
pub mod lookout;
pub mod mcp;
pub mod models;
pub mod policy;
pub mod proc;
pub mod recipes;
pub mod second;
pub mod secrets;
pub mod session;
pub mod store;
pub mod tools;
pub mod trial;
pub mod triggers;
pub mod update;
pub mod voice;
pub mod voice_models;
pub mod web;
