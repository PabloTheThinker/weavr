//! GPU compositing with wgpu (Vulkan on NVIDIA).

pub mod compositor;
pub mod frame;
pub mod stinger;

pub use compositor::{Compositor, ReadFrame, Slot};
