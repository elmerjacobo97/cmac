//! Core of `cmac`: domain, ports and use cases.
//!
//! Dependency rule: frontends (CLI, MCP, GUI) depend on `app`;
//! `app` depends on `domain` and `ports`; infrastructure implements `ports`.
//! This crate knows nothing about clap, terminals or the real file system.

pub mod app;
pub mod domain;
pub mod ports;
pub mod rules;
pub mod safety;
pub mod testing;
