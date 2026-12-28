mod control;
pub mod delay;
pub mod engine;
#[path = "../../vcam/src/frames.rs"]
pub mod frames;
pub mod gpu;
mod icons;
mod look;
pub mod net;
mod phones;
pub mod settings;
pub mod share;
#[cfg(test)]
mod shots;
pub mod stats;
pub mod timecode;
mod toasts;
pub mod ui;
mod view;
pub mod webcam;

pub type Res<T> = Result<T, Box<dyn std::error::Error>>;
