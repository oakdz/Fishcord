// SPDX-License-Identifier: GPL-3.0-only
// Fishcord contributors 2026. Portions derived from Ashcord (Copyright (c) 2026 Tjabooo, MIT); see THIRD_PARTY_LICENSES.md.

//! Fishcord: Vencord-style plugins in Rust for Discord's native client (Phoenix) and today's client.
//!
//! Fishcord works where every Discord client has to talk to Discord: the network. It runs as a small
//! local HTTPS proxy between the client and Discord, terminating Discord's API and gateway hosts with
//! its own name-constrained CA, and lets plugins change requests, responses and gateway events.

pub mod admin;
pub mod app;
pub mod ca;
pub mod codec;
pub mod config;
#[cfg(target_os = "linux")]
pub mod desktop;
pub mod etf;
#[cfg(target_os = "linux")]
pub mod gate;
pub mod gateway;
pub mod launch;
pub mod notify;
pub mod plugins;
pub mod proxy;
pub mod rest;
pub mod runner;
pub mod selftest;
pub mod service;
pub mod state;
pub mod tray;
#[cfg(target_os = "linux")]
pub mod tray_linux;
pub mod trust;
pub mod val;
pub mod vencord;
