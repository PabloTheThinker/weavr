//! Weavr: a Meld Studio-style live streaming and recording studio for Linux.
//!
//! Module map:
//! - [`model`]   pure data: scenes, layers, sources, layout math, transitions (fully unit-tested)
//! - [`audio`]   pure DSP (gain, gate, compressor, meters) and the mixer (unit-tested)
//! - [`config`]  settings + project persistence (TOML in ~/.config/weavr), autosave
//! - [`secrets`] stream keys in the system keyring (Secret Service)
//! - [`capture`] GStreamer/PipeWire/portal source runtimes that produce frames + audio
//! - [`render`]  wgpu offscreen compositor for the Landscape and Portrait canvases
//! - [`output`]  GStreamer encode + tee into recording and RTMP(S) destinations
//! - [`control`] local WebSocket control API (Stream Deck etc.)
//! - [`gpu_guard`] NVIDIA/Wayland swapchain guard, safe mode, crash marker
//! - [`engine`]  glue: owns the runtimes, drives the compositor and audio clock
//! - [`hotkeys`] named actions, in-window shortcuts, GlobalShortcuts portal, Hyprland binds
//! - [`ui`]      eframe/egui front-end

pub mod audio;
pub mod browser;
pub mod capture;
pub mod config;
pub mod control;
pub mod engine;
pub mod gpu_guard;
pub mod hotkeys;
pub mod model;
pub mod output;
pub mod render;
pub mod secrets;
pub mod stats;
pub mod ui;
