//! What the model saw, kept until it is told once: how the screen stands, and what changed with the time of the
//! picture that showed it.

use std::collections::VecDeque;
use std::fmt::Write as _;
use std::time::{Instant, SystemTime};

use chrono::{DateTime, Local};

/// The most characters of how the screen stands, and of one change.
const STATE_CHARS: usize = 600;
const CHANGE_CHARS: usize = 200;
/// The most changes held untold.
const CHANGES_MOST: usize = 40;

const LEFT_OUT: &str = "(older changes left out)";

/// When a picture came.
#[derive(Clone, Copy, Debug)]
pub struct Taken {
  pub at: Instant,
  pub time: SystemTime,
}

impl Taken {
  pub fn now() -> Self {
    Self {
      at: Instant::now(),
      time: SystemTime::now(),
    }
  }
}

struct Change {
  taken: Taken,
  line: String,
}

/// News handed over: its words, and when the picture of each change in them came.
pub struct Told {
  pub text: String,
  pub changed: Vec<Instant>,
}

#[derive(Default)]
pub struct News {
  state: Option<String>,
  told_state: Option<String>,
  changes: VecDeque<Change>,
  left_out: bool,
  /// The change lines of the last answer that had any.
  last: Vec<String>,
  /// Since when something has waited to be told.
  untold: Option<Instant>,
  seen: Option<Taken>,
}

fn flat(words: &str, most: usize) -> String {
  let line = words.split_whitespace().collect::<Vec<_>>().join(" ");

  match line.char_indices().nth(most) {
    Some((end, _)) => line[..end].to_owned(),
    None => line,
  }
}

fn clock(time: SystemTime) -> String {
  DateTime::<Local>::from(time).format("%H:%M:%S").to_string()
}

impl News {
  /// Takes the model's answer to the picture `taken`. The first says how the screen stands and is no change.
  pub fn heard(&mut self, words: &str, taken: Taken) {
    self.seen = Some(taken);

    let mut lines =
      words.lines().map(str::trim).filter(|line| !line.is_empty() && !line.starts_with("```"));
    let same = |line: &str| line.trim().trim_end_matches('.').eq_ignore_ascii_case("same");

    if self.state.is_none() {
      let shown = lines.filter(|line| !same(line)).collect::<Vec<_>>().join("; ");

      if !shown.is_empty() {
        self.untold.get_or_insert_with(Instant::now);
      }

      self.state = Some(flat(&shown, STATE_CHARS));
      return;
    }

    let mut changes = Vec::new();
    let mut state = None;

    while let Some(line) = lines.next() {
      match line.strip_prefix("now:").or_else(|| line.strip_prefix("Now:")) {
        // How the screen stands may go on over the lines after it.
        Some(now) => {
          let stands: Vec<&str> =
            std::iter::once(now).chain(lines.by_ref()).filter(|line| !same(line)).collect();

          state = Some(flat(&stands.join(" "), STATE_CHARS)).filter(|state| !state.is_empty());
        }
        None if same(line) => {}
        None => changes.push(flat(line, CHANGE_CHARS)),
      }
    }

    if state.is_some() && state != self.state {
      self.state = state;
      self.untold.get_or_insert_with(Instant::now);
    }

    // The words of the answer just before say nothing new.
    let repeated = changes == self.last;
    self.last.clone_from(&changes);

    if repeated {
      return;
    }

    for line in changes {
      self.add(taken, line);
    }
  }

  /// A line the watching itself has to tell, beside what the model saw.
  pub fn add(&mut self, taken: Taken, line: String) {
    self.changes.push_back(Change { taken, line });
    self.untold.get_or_insert_with(Instant::now);

    if self.changes.len() > CHANGES_MOST {
      self.changes.pop_front();
      self.left_out = true;
    }
  }

  /// How the screen stands, as last said.
  pub fn state(&self) -> &str {
    self.state.as_deref().unwrap_or_default()
  }

  /// Since when something has waited to be told; none where nothing does.
  pub fn untold(&self) -> Option<Instant> {
    self.untold
  }

  /// What is not told yet, told now: the PC by `pc`, `current` true where no picture waits to be judged, and
  /// `ended` why the watching is over. None where there is nothing to say.
  pub fn take(&mut self, pc: &str, current: bool, ended: Option<&str>) -> Option<Told> {
    if self.untold.is_none() && ended.is_none() {
      return None;
    }

    let mut text = format!("PC: {pc}");

    if let Some(seen) = self.seen {
      let seen = if current && ended.is_none() { Taken::now() } else { seen };

      let _ = write!(text, "\nLast seen: {} ({} s ago)", clock(seen.time), seen.at.elapsed().as_secs());
    }

    if let Some(ended) = ended {
      let _ = write!(text, "\nThe watching ended: {}.", ended.trim_end_matches('.'));
    }

    if self.state != self.told_state
      && let Some(state) = self.state.as_ref().filter(|state| !state.is_empty())
    {
      let _ = write!(text, "\nNow: {state}");
      self.told_state = self.state.clone();
    }

    let mut changed = Vec::new();

    if !self.changes.is_empty() {
      text.push_str("\nChanges:");

      if std::mem::take(&mut self.left_out) {
        let _ = write!(text, "\n{LEFT_OUT}");
      }

      for change in self.changes.drain(..) {
        let _ = write!(text, "\n- {} {}", clock(change.taken.time), change.line);
        changed.push(change.taken.at);
      }
    }

    self.untold = None;

    Some(Told { text, changed })
  }
}
