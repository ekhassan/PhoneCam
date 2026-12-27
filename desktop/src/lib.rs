pub mod delay;
pub mod engine;
#[path = "../../vcam/src/frames.rs"]
pub mod frames;
pub mod gpu;
pub mod net;
pub mod settings;
pub mod share;
pub mod stats;
pub mod timecode;
pub mod ui;
pub mod webcam;

pub type Res<T> = Result<T, Box<dyn std::error::Error>>;
