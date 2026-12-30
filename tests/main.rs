//! The crate's one test harness (bmo-chat's docs/conventions.md, 「Rust builds」): each file of tests a
//! module of it, sharing the process.

mod guidance;
mod support;

mod cli;
mod hardware;
mod layout;
mod literals;
mod llm_bridge;
mod machine;
mod node_check;
mod node_exec;
mod nodes_tool;
mod openapi;
mod pc;
mod policy;
mod road;
mod server;
mod store;
mod tool_fallback;
mod tool_keys;
mod watching;
