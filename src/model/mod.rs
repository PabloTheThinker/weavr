//! Pure data model. Nothing in here touches GStreamer, wgpu or the filesystem,
//! so it is cheap to clone and easy to test.

pub mod effects;
pub mod history;
pub mod layout;
pub mod scene;
pub mod source;
pub mod templates;
pub mod transition;

pub use effects::{BlendMode, Effect, EffectKind, EffectPreset};
pub use layout::{Crop, FitMode, Rect, Transform};
pub use scene::{Canvas, Layer, Project, Scene, SceneId, LayerId};
pub use source::{SourceConfig, SourceId, SourceKind};
pub use transition::{TransitionKind, TransitionSettings};
