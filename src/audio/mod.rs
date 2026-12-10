//! Audio: pure DSP building blocks and the mixer. All audio inside Weavr is
//! 48 kHz, stereo, interleaved f32.

pub mod drift;
pub mod dsp;
pub mod ducking;
pub mod filters;
pub mod mixer;
pub mod monitor;
pub mod thread;

pub const SAMPLE_RATE: u32 = 48_000;
pub const CHANNELS: usize = 2;
/// Mixer tick: 10 ms.
pub const BLOCK_FRAMES: usize = 480;
