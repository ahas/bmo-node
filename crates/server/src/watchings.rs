//! The watchings the service holds, one for each controller on each node (docs/api.md, 「Watchings」). They
//! live in the service's memory alone and end with it.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use bmo_node_client::watchings::{WatchingFigures, WatchingNews};
use tokio::sync::watch;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use watching::screen::{Figures, Pause, Timing, Watched};

/// How many wakes running with no use of the PC end a watching.
const WAKES_MOST: u32 = 3;

const WOKEN: &str = "it woke its caller three times running with no use of the PC";
const STOPPING: &str = "the node service is stopping";

/// A node and the key of the controller watching it.
type At = (String, String);

struct Slot {
  watched: Arc<Watched>,
  /// The PC as the news names it.
  pc: String,
  wakes: u32,
  /// What an earlier watching of the slot left untold.
  before: Option<String>,
}

#[derive(Default)]
struct Held {
  slots: HashMap<At, Slot>,
  /// Why the last watching that never saw the screen ended, which is not told twice.
  refused: HashMap<At, String>,
}

#[derive(Default)]
pub struct Watchings {
  held: Mutex<Held>,
  pub timing: Timing,
}

/// What a waiting caller waits on.
struct Wait {
  moves: watch::Receiver<()>,
  due: Option<Instant>,
}

fn figures(figures: Figures) -> Option<WatchingFigures> {
  (figures.looks > 0).then_some(WatchingFigures {
    looks: figures.looks,
    waited_ms: figures.waited_ms,
    beside: figures.beside,
    first_ms: figures.first_ms,
    answer_ms: figures.answer_ms,
    total_ms: figures.total_ms,
    cached_tokens: figures.cached_tokens,
    change_to_news_ms: figures.change_to_news_ms,
  })
}

fn nothing() -> WatchingNews {
  WatchingNews {
    watching: false,
    text: None,
    figures: None,
  }
}

fn joined(before: Option<String>, text: Option<String>) -> Option<String> {
  match (before, text) {
    (Some(before), Some(text)) => Some(format!("{before}\n\n{text}")),
    (before, text) => before.or(text),
  }
}

impl Held {
  fn go_on(&mut self, at: &At) -> bool {
    let Some(slot) = self.slots.get_mut(at).filter(|slot| slot.watched.ended().is_none()) else {
      return false;
    };

    slot.watched.touch();
    slot.wakes = 0;
    true
  }

  /// The news of the slot at `at`, told now; an ended one is let go with it.
  fn tell(&mut self, at: &At) -> WatchingNews {
    let Some(slot) = self.slots.get_mut(at) else {
      return nothing();
    };
    let (mut text, ended) = slot.watched.take(&slot.pc);

    match &ended {
      Some(why) if !slot.watched.pictured() => {
        if self.refused.insert(at.clone(), why.clone()).as_ref() == Some(why) {
          text = None;
        }
      }
      _ => {
        self.refused.remove(at);
      }
    }

    let answer = WatchingNews {
      watching: ended.is_none(),
      text: joined(slot.before.take(), text),
      figures: figures(slot.watched.figures()),
    };

    if ended.is_some() {
      self.slots.remove(at);
    }

    answer
  }
}

impl Watchings {
  fn held(&self) -> MutexGuard<'_, Held> {
    self.held.lock().unwrap_or_else(PoisonError::into_inner)
  }

  /// Goes on with the watching at `at` where one stands: a use of its PC.
  pub fn go_on(&self, at: &At) -> bool {
    self.held().go_on(at)
  }

  /// Goes on with the watching at `at`, or begins the one `begin` runs. Held under one lock, so two calls arriving
  /// together open one.
  pub fn open(&self, at: At, pc: String, stopping: &CancellationToken, begin: impl FnOnce(Arc<Watched>)) {
    let mut held = self.held();
    let lapse = self.timing.lapse;

    held.slots.retain(|_, slot| !slot.watched.stale(lapse));

    if held.go_on(&at) {
      return;
    }

    let before = held.slots.contains_key(&at).then(|| held.tell(&at).text).flatten();
    let watched = Watched::new(stopping.child_token());

    begin(watched.clone());
    held.slots.insert(
      at,
      Slot {
        watched,
        pc,
        wakes: 0,
        before,
      },
    );
  }

  /// Holds the looks of the watching at `at` back; none where none goes on there.
  pub fn pause(&self, at: &At) -> Option<(Pause, Arc<Watched>)> {
    let held = self.held();
    let watched = &held.slots.get(at).filter(|slot| slot.watched.ended().is_none())?.watched;

    Some((watched.pause(), watched.clone()))
  }

  pub fn news(&self, at: &At) -> WatchingNews {
    self.held().tell(at)
  }

  /// The news once some has waited long enough to wake its caller, or the watching has ended.
  pub async fn next_news(&self, at: &At, stopping: &CancellationToken) -> WatchingNews {
    loop {
      let mut wait = {
        let mut held = self.held();
        let Some(slot) = held.slots.get_mut(at) else {
          return nothing();
        };
        // Taken before the look at what stands, so no move between the two goes unheard.
        let moves = slot.watched.moves();

        if stopping.is_cancelled() {
          slot.watched.end(STOPPING);
        }

        if slot.watched.ended().is_some() {
          return held.tell(at);
        }

        let due = slot.watched.untold().map(|since| since + self.timing.hold);

        if due.is_some_and(|due| due <= Instant::now()) {
          slot.wakes += 1;

          if slot.wakes >= WAKES_MOST {
            slot.watched.end(WOKEN);
          }

          return held.tell(at);
        }

        Wait { moves, due }
      };
      let due = async {
        match wait.due {
          Some(due) => tokio::time::sleep_until(due).await,
          None => std::future::pending().await,
        }
      };

      tokio::select! {
        _ = wait.moves.changed() => {}
        () = due => {}
        () = stopping.cancelled() => {}
      }
    }
  }

  /// Ends the watching at `at`: the news it left untold.
  pub fn close(&self, at: &At) -> WatchingNews {
    let mut held = self.held();

    held.refused.remove(at);

    let Some(mut slot) = held.slots.remove(at) else {
      return nothing();
    };
    let (text, _) = slot.watched.take(&slot.pc);

    slot.watched.end("the PC work is done");

    WatchingNews {
      watching: false,
      text: joined(slot.before.take(), text),
      figures: figures(slot.watched.figures()),
    }
  }

  /// The nodes the controller `key` has a watching on.
  pub fn of(&self, key: &str) -> Vec<String> {
    let mut nodes: Vec<String> = self
      .held()
      .slots
      .keys()
      .filter(|(_, controller)| controller == key)
      .map(|(node, _)| node.clone())
      .collect();

    nodes.sort_unstable();
    nodes
  }
}
