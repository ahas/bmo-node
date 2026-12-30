//! A PC's screen watched by the screen watching agent (docs/api.md, 「Watchings」): the PC sends pictures, the
//! model is asked what changed, and what it said is kept until it is told.

pub mod canvas;
pub mod changed;
pub mod conversation;
pub mod drawn;
pub mod news;
pub mod ready;
pub mod screen;
pub mod watcher;

/// The port of the PC a Jake serves a request for the PC on.
pub const PORT: u16 = 7575;

pub(crate) fn millis(spent: std::time::Duration) -> u64 {
  u64::try_from(spent.as_millis()).unwrap_or(u64::MAX)
}
