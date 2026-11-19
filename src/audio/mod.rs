// ------------------------------------------------------------
// Module: player
// Purpose: Owns the audio device on a background thread so the
//          window never blocks on decoding or the sound driver.
// ------------------------------------------------------------

mod clip;
mod player;
mod stream;

pub use clip::{export_mp3, prepare_clip};
pub use player::{AudioHandle, Phase, Snapshot};
