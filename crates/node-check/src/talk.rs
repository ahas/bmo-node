//! A call to a PC kept open: lines go both ways until its last answer, and dropping it cuts it.

use tokio::sync::mpsc;

use crate::hub_stream::Unanswered;

/// Whether no line follows this one of the PC's: every line but the last starts as a live one.
pub fn is_last(line: &str) -> bool {
  !line.starts_with("{\"live\":")
}

/// The caller's end.
pub struct Talk {
  said: mpsc::UnboundedSender<String>,
  heard: mpsc::UnboundedReceiver<Result<String, Unanswered>>,
}

/// A way to say lines into a `Talk` another holds, which does not keep the call open.
#[derive(Clone)]
pub struct Voice(mpsc::WeakUnboundedSender<String>);

/// The end of what carries a `Talk`'s lines. `said` ends once the talk is dropped.
pub struct Carrier {
  pub said: mpsc::UnboundedReceiver<String>,
  pub heard: mpsc::UnboundedSender<Result<String, Unanswered>>,
}

impl Talk {
  pub fn pair() -> (Self, Carrier) {
    let (said, taken) = mpsc::unbounded_channel();
    let (answers, heard) = mpsc::unbounded_channel();

    (
      Self { said, heard },
      Carrier {
        said: taken,
        heard: answers,
      },
    )
  }

  /// A call already over, with `answer` as its last line.
  pub(crate) fn answered(answer: String) -> Self {
    let (talk, carrier) = Self::pair();
    let _ = carrier.heard.send(Ok(answer));

    talk
  }

  /// Sends one line with no line end of its own; one said after the call ended goes nowhere.
  pub fn say(&self, line: String) {
    let _ = self.said.send(line);
  }

  pub fn voice(&self) -> Voice {
    Voice(self.said.downgrade())
  }

  /// The PC's next line. Safe to drop while it waits.
  pub async fn hear(&mut self) -> Result<String, Unanswered> {
    self
      .heard
      .recv()
      .await
      .unwrap_or_else(|| Err(Unanswered::Ended("the call to the PC is over".into())))
  }
}

impl Voice {
  /// Says the line, unless the talk is gone.
  pub fn say(&self, line: String) -> bool {
    self.0.upgrade().is_some_and(|said| said.send(line).is_ok())
  }
}
