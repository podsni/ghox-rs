//! ghox: a multi-account Git switcher and universal downloader.
//!
//! This crate is a behavior-preserving Rust port of the Go `ghox` v0.2.0. Module
//! names follow the Go packages they port (`internal/<pkg>` -> `crate::<pkg>`),
//! so the two implementations can be read side by side.

#![forbid(unsafe_code)]

pub mod account;
pub mod cli;
pub mod commands;
pub mod config;
pub mod download;
pub mod git;
pub mod gojson;
pub mod gopath;
pub mod http;
pub mod platform;
pub mod shell;
pub mod ssh;
pub mod ui;
pub mod uninstall;
pub mod update;

/// The version reported by `ghox version` and used by `ghox update`.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
