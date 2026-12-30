//! One screen watched: the PC's pictures laid and acknowledged as they come, the model asked about what changed in
//! the newest one, a look at a time, and what it said kept until it is told.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use futures_util::future::{BoxFuture, OptionFuture};
use image::RgbImage;
use node_check::hub_stream::Unanswered;
use node_check::talk::{Talk, is_last};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::watch;
use tokio::time::{Instant, MissedTickBehavior, interval, sleep_until};
use tokio_util::sync::CancellationToken;

use crate::canvas::{self, Canvas, Patch};
use crate::changed::{self, Cells, Memory, Rect};
use crate::conversation::{Conversation, Piece, TOLD, light_asked, pieces_asked, turn, whole_turn};
use crate::millis;
use crate::news::{News, Taken, Told};
use crate::watcher::{Cost, Refusal, Watcher};

/// The most pictures one conversation of whole screens holds before it starts over.
const PICTURES: usize = 6;
/// How many failed looks running end a watching.
const FAILURES_MOST: u32 = 3;
/// How many times running a PC whose engine changes is opened again with no picture in between.
const REOPENS_MOST: u32 = 3;
/// How many of the latest samples a figure's median is taken of.
const SAMPLES: usize = 200;

/// The engine a PC says it leaves for a newer one, which takes the same call again.
const ENGINE_OUTDATED: &str = "engine-outdated";

/// How a watching is timed.
#[derive(Clone, Copy, Debug)]
pub struct Timing {
  /// How often the PC is told the watching goes on, which it needs every ten seconds.
  pub seen: Duration,
  /// The longest one look waits for its whole answer.
  pub look: Duration,
  /// How long after a failed look the next is made.
  pub pause: Duration,
  /// How long after a look a change of the light alone waits to be asked about.
  pub light: Duration,
  /// How long a watching stands with no call of the PC tool.
  pub lapse: Duration,
  /// How long news waits to be taken with a tool call before a waiting caller is woken with it.
  pub hold: Duration,
  /// How long the PC is given for its last line once told to end.
  pub last: Duration,
}

impl Default for Timing {
  fn default() -> Self {
    Self {
      seen: Duration::from_secs(3),
      look: Duration::from_secs(30),
      pause: Duration::from_secs(2),
      light: Duration::from_secs(10),
      lapse: Duration::from_secs(30 * 60),
      hold: Duration::from_secs(10),
      last: Duration::from_secs(5),
    }
  }
}

/// The medians of what the looks cost and of how long a change took to be told; a part never told is absent.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Figures {
  pub looks: u64,
  pub waited_ms: Option<u64>,
  pub beside: Option<u64>,
  pub first_ms: Option<u64>,
  pub answer_ms: Option<u64>,
  pub total_ms: Option<u64>,
  pub cached_tokens: Option<u64>,
  pub change_to_news_ms: Option<u64>,
}

#[derive(Default)]
struct Sample(VecDeque<u64>);

impl Sample {
  fn add(&mut self, value: Option<u64>) {
    self.0.extend(value);

    if self.0.len() > SAMPLES {
      self.0.pop_front();
    }
  }

  fn median(&self) -> Option<u64> {
    let mut sorted: Vec<u64> = self.0.iter().copied().collect();
    sorted.sort_unstable();

    sorted.get(sorted.len() / 2).copied()
  }
}

#[derive(Default)]
struct Samples {
  looks: u64,
  waited: Sample,
  beside: Sample,
  first: Sample,
  answer: Sample,
  total: Sample,
  cached: Sample,
  to_news: Sample,
}

struct State {
  news: News,
  samples: Samples,
  /// Whether no look is made and nothing waits to be asked about.
  current: bool,
  ended: Option<(String, Instant)>,
  /// Why it was told to end.
  stopped: Option<String>,
  called: Instant,
  pictured: bool,
}

/// A watching as those who ask of it hold it.
pub struct Watched {
  state: Mutex<State>,
  moved: watch::Sender<()>,
  /// How many hold the looks back.
  paused: watch::Sender<u32>,
  stop: CancellationToken,
}

/// Holds the looks of a watching back until it is dropped; the PC's pictures keep coming.
pub struct Pause(Arc<Watched>);

impl Drop for Pause {
  fn drop(&mut self) {
    self.0.paused.send_modify(|held| *held -= 1);
  }
}

/// Opens the kept call to the PC, its first line said.
pub type Open = Box<dyn Fn() -> BoxFuture<'static, Result<Talk, String>> + Send + Sync>;

#[derive(Deserialize)]
struct Frame {
  n: u64,
  size: [u32; 2],
  #[serde(default)]
  whole: Option<String>,
  #[serde(default)]
  changes: Vec<Patch>,
}

#[derive(Default, Deserialize)]
struct Last {
  #[serde(default)]
  code: Option<String>,
  #[serde(default)]
  message: Option<String>,
}

/// What is to be asked of a screen.
enum Due {
  /// The first look, at a screen nothing is known of.
  First,
  /// The parts that changed.
  Parts(Vec<Rect>),
  /// The whole screen, too much of it changed to show in parts.
  Whole,
  /// The light alone moved.
  Light,
}

/// A look under way.
struct Asked {
  picture: RgbImage,
  /// The turn the conversation keeps with the answer, where the whole screen was shown.
  turn: Option<Value>,
  taken: Taken,
  at: Instant,
}

/// What the watching has judged of a screen, over every call it is watched on.
struct Judged {
  /// The screen as the last whole answer was given about.
  picture: Option<RgbImage>,
  memory: Option<Memory>,
  conversation: Conversation,
  /// When the last look with a whole answer was made.
  asked: Instant,
}

/// The place of `part` in thousandths of a screen of `width` by `height`.
fn placed([left, top, right, bottom]: Rect, (width, height): (u32, u32)) -> [u32; 4] {
  [left * 1000 / width, top * 1000 / height, right * 1000 / width, bottom * 1000 / height]
}

impl Judged {
  fn new() -> Self {
    Self {
      picture: None,
      memory: None,
      conversation: Conversation::new(TOLD, PICTURES),
      asked: Instant::now(),
    }
  }

  fn see(&mut self, picture: &RgbImage) {
    let now = Instant::now().into_std();

    match &mut self.memory {
      Some(memory) => memory.see(picture, now),
      None => self.memory = Some(Memory::new(picture)),
    }
  }

  /// `picture` as it is set against `judged`: what blinks shows as it did there.
  fn shown(&self, picture: &RgbImage, judged: &RgbImage) -> RgbImage {
    let mut shown = picture.clone();

    if let Some(memory) = &self.memory {
      changed::cover(&mut shown, judged, &memory.blinking(Instant::now().into_std()));
    }

    shown
  }

  /// What is to be asked of `picture`, the picture as it is to be shown, and the changed cells the look leaves for a
  /// later one; none where nothing is to be asked.
  fn due(&self, picture: &RgbImage, light: Duration) -> Option<(RgbImage, Due, Option<Cells>)> {
    let Some(judged) = &self.picture else {
      return Some((picture.clone(), Due::First, None));
    };
    let shown = self.shown(picture, judged);
    let differs = changed::between(judged, &shown);
    // What keeps moving is asked about only where nothing else changed.
    let settled = match &self.memory {
      Some(memory) => differs.without(&memory.moving(Instant::now().into_std())),
      None => differs.clone(),
    };
    let marks = if settled.any() { settled } else { differs.clone() };
    let due = if marks.any() {
      changed::parts(&marks).map_or(Due::Whole, Due::Parts)
    } else if self.asked.elapsed() >= light && changed::lit(judged, &shown) {
      Due::Light
    } else {
      return None;
    };

    let later = match &due {
      Due::Parts(parts) => Some(differs.without(&marks).outside(parts)),
      _ => None,
    };

    Some((shown, due, later))
  }

  /// The request that asks what is `due` of `picture`, and the turn to keep with its answer.
  fn question(
    &mut self,
    picture: &RgbImage,
    due: &Due,
    state: &str,
  ) -> Option<(Vec<Value>, Option<Value>)> {
    let judged = self.picture.as_ref();

    Some(match due {
      Due::First => {
        let screen = turn(None, &canvas::encoded(picture)?);

        (self.conversation.asking(&screen, state), Some(screen))
      }
      Due::Whole => {
        if self.conversation.spent() {
          let stood = turn(None, &canvas::encoded(judged?)?);

          self.conversation.clear();
          self.conversation.answered(stood, state);
        }

        let screen = whole_turn(&canvas::encoded(picture)?);

        (self.conversation.asking(&screen, state), Some(screen))
      }
      Due::Parts(parts) => {
        let judged = judged?;
        let pieces = parts
          .iter()
          .map(|&part| {
            Some(Piece {
              place: placed(part, picture.dimensions()),
              before: canvas::part(judged, part)?,
              now: canvas::part(picture, part)?,
            })
          })
          .collect::<Option<Vec<_>>>()?;
        let asked = pieces_asked(state, &canvas::small(picture)?, &pieces);

        self.conversation.clear();

        (asked, None)
      }
      Due::Light => {
        let asked = light_asked(state, &canvas::small(judged?)?, &canvas::small(picture)?);

        self.conversation.clear();

        (asked, None)
      }
    })
  }

  /// Takes the whole answer `words` to the look `asked`.
  fn answered(&mut self, asked: Asked, words: &str) {
    if let Some(turn) = asked.turn {
      self.conversation.answered(turn, words);
    }

    self.picture = Some(asked.picture);
    self.asked = asked.at;
  }
}

fn lost(why: Unanswered) -> String {
  match why {
    Unanswered::Unreached(why) | Unanswered::Ended(why) => why,
    Unanswered::NotOffered | Unanswered::Absent => "the PC could not be reached".to_owned(),
  }
}

async fn look(
  watcher: &Watcher,
  key: &str,
  messages: Vec<Value>,
  within: Duration,
) -> Result<(String, Cost), Refusal> {
  let reply = tokio::time::timeout(within, watcher.send(key, messages, |_| {})).await.map_err(|_| {
    Refusal::failed(format!("the model gave no whole answer in {} seconds", within.as_secs()))
  })??;

  // The line the length limit cut is left out: asked again, the same picture would be cut the same way.
  let words = match reply.cut {
    true => reply.words.rsplit_once('\n').map_or("", |(whole, _)| whole),
    false => &reply.words,
  };

  if words.trim().is_empty() {
    return Err(Refusal::failed("the model's answer held no whole line"));
  }

  Ok((words.to_owned(), reply.cost))
}

impl Watched {
  pub fn new(stop: CancellationToken) -> Arc<Self> {
    Arc::new(Self {
      state: Mutex::new(State {
        news: News::default(),
        samples: Samples::default(),
        current: false,
        ended: None,
        stopped: None,
        called: Instant::now(),
        pictured: false,
      }),
      moved: watch::Sender::default(),
      paused: watch::Sender::default(),
      stop,
    })
  }

  fn state(&self) -> MutexGuard<'_, State> {
    self.state.lock().unwrap_or_else(PoisonError::into_inner)
  }

  /// Said at each call of the PC tool, which the watching lasts from.
  pub fn touch(&self) {
    self.state().called = Instant::now();
  }

  pub fn pause(self: &Arc<Self>) -> Pause {
    self.paused.send_modify(|held| *held += 1);

    Pause(self.clone())
  }

  /// Ends the watching for `why`, at once to everyone who asks; the PC is told after.
  pub fn end(&self, why: &str) {
    let mut state = self.state();

    state.stopped.get_or_insert_with(|| why.to_owned());
    state.ended.get_or_insert_with(|| (why.to_owned(), Instant::now()));
    drop(state);
    self.stop.cancel();
    self.moved.send_replace(());
  }

  /// Why it ended, where it did.
  pub fn ended(&self) -> Option<String> {
    self.state().ended.as_ref().map(|(why, _)| why.clone())
  }

  /// Whether it ended longer ago than `kept`, so that nobody is to be told of it any more.
  pub fn stale(&self, kept: Duration) -> bool {
    self.state().ended.as_ref().is_some_and(|(_, at)| at.elapsed() > kept)
  }

  /// Whether a picture of the screen ever came.
  pub fn pictured(&self) -> bool {
    self.state().pictured
  }

  /// Since when news has waited; none where none does.
  pub fn untold(&self) -> Option<Instant> {
    self.state().news.untold().map(Instant::from_std)
  }

  /// Moves with each piece of news and at the end.
  pub fn moves(&self) -> watch::Receiver<()> {
    self.moved.subscribe()
  }

  /// Whether no look is under way and nothing of the newest picture waits to be asked about.
  pub(crate) fn current(&self) -> bool {
    self.state().current
  }

  /// The news not told yet of the PC `pc`, told now, and whether the watching has ended: read together, so the
  /// word of the end is told with the answer that says so.
  pub fn take(&self, pc: &str) -> (Option<String>, Option<String>) {
    let mut state = self.state();
    let State {
      news,
      samples,
      current,
      ended,
      ..
    } = &mut *state;
    let ended = ended.as_ref().map(|(why, _)| why.clone());
    let text = news.take(pc, *current, ended.as_deref()).map(|Told { text, changed }| {
      for came in changed {
        samples.to_news.add(Some(millis(came.elapsed())));
      }

      text
    });

    (text, ended)
  }

  pub fn figures(&self) -> Figures {
    let state = self.state();
    let samples = &state.samples;

    Figures {
      looks: samples.looks,
      waited_ms: samples.waited.median(),
      beside: samples.beside.median(),
      first_ms: samples.first.median(),
      answer_ms: samples.answer.median(),
      total_ms: samples.total.median(),
      cached_tokens: samples.cached.median(),
      change_to_news_ms: samples.to_news.median(),
    }
  }

  /// Watches over the call `open` makes, the model asked under `key`, until something ends it.
  pub async fn run(self: Arc<Self>, open: Open, watcher: Watcher, key: String, timing: Timing) {
    let why = self.watch(&open, &watcher, &key, timing).await;
    let mut state = self.state();

    state.ended.get_or_insert_with(|| (why, Instant::now()));
    drop(state);
    self.moved.send_replace(());
  }

  async fn watch(&self, open: &Open, watcher: &Watcher, key: &str, timing: Timing) -> String {
    let mut judged = Judged::new();
    let mut reopened = 0;

    loop {
      let mut talk = tokio::select! {
        () = self.stop.cancelled() => return self.stopped(),
        opened = open() => match opened {
          Ok(talk) => talk,
          Err(why) => return why,
        },
      };
      let ended = self.over(&mut talk, &mut judged, watcher, key, timing, &mut reopened).await;

      match ended {
        Some(why) => return why,
        None => reopened += 1,
      }
    }
  }

  fn stopped(&self) -> String {
    self
      .state()
      .stopped
      .clone()
      .unwrap_or_else(|| "the node service is stopping".to_owned())
  }

  /// Watches over one kept call. Why the watching ended; none where the same call is to be made again.
  async fn over(
    &self,
    talk: &mut Talk,
    judged: &mut Judged,
    watcher: &Watcher,
    key: &str,
    timing: Timing,
    reopened: &mut u32,
  ) -> Option<String> {
    let mut canvas = Canvas::default();
    let mut frame = 0;
    // When the newest picture came, and since when the oldest change not yet asked about has waited.
    let mut latest: Option<Taken> = None;
    let mut waiting: Option<Taken> = None;
    let mut asked: Option<Asked> = None;
    let mut asking: Option<BoxFuture<'_, Result<(String, Cost), Refusal>>> = None;
    let mut after = Instant::now();
    let mut failures = 0;
    let mut tick = interval(timing.seen);
    tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut paused = self.paused.subscribe();

    loop {
      let held = *paused.borrow_and_update() > 0;

      let mut pending = false;

      if asking.is_none() {
        match canvas.picture().and_then(|picture| judged.due(picture, timing.light)) {
          Some((mut picture, due, later)) => {
            pending = true;

            if !held && after <= Instant::now() {
              let state = self.state().news.state().to_owned();
              let question = judged.question(&picture, &due, &state);

              if let Some((messages, turn)) = question {
                // What the look was not asked about is judged as it stood, so a later look asks about it.
                if let (Some(later), Some(stood)) = (&later, &judged.picture) {
                  changed::cover(&mut picture, stood, later);
                }

                asked = Some(Asked {
                  picture,
                  turn,
                  taken: waiting.take().or(latest).unwrap_or_else(Taken::now),
                  at: Instant::now(),
                });
                asking = Some(Box::pin(look(watcher, key, messages, timing.look)));
              }
            }
          }
          None => waiting = None,
        }
      }

      self.state().current = asking.is_none() && !pending;
      let lapses = self.state().called + timing.lapse;

      tokio::select! {
        () = self.stop.cancelled() => {
          self.leave(talk, timing.last).await;

          return Some(self.stopped());
        }
        line = talk.hear() => match line {
          Ok(line) if is_last(&line) => {
            let last: Last = serde_json::from_str(&line).unwrap_or_default();

            if last.code.as_deref() == Some(ENGINE_OUTDATED) && *reopened < REOPENS_MOST {
              return None;
            }

            return Some(last.message.unwrap_or_else(|| "the PC ended it".to_owned()));
          }
          Ok(line) => {
            let Ok(sent) = serde_json::from_str::<Frame>(&line) else {
              return Some("the PC sent a line that does not read".to_owned());
            };

            if let Err(why) = canvas.lay(sent.size, sent.whole.as_deref(), &sent.changes) {
              return Some(why);
            }

            (frame, *reopened) = (sent.n, 0);

            let taken = Taken::now();
            latest = Some(taken);

            if let Some(picture) = canvas.picture() {
              judged.see(picture);

              // Behind a look under way, only what differs from what it asks about waits.
              let waits = asked.as_ref().is_none_or(|asked| {
                changed::between(&asked.picture, &judged.shown(picture, &asked.picture)).any()
              });

              if waits {
                waiting.get_or_insert(taken);
              }
            }
            self.state().pictured = true;
            talk.say(json!({ "live": "seen", "frame": frame }).to_string());
          }
          Err(why) => return Some(lost(why)),
        },
        Some(answer) = OptionFuture::from(asking.as_mut()) => {
          asking = None;

          let Some(look) = asked.take() else {
            continue;
          };

          match answer {
            Ok((words, cost)) => {
              failures = 0;
              self.heard(&words, look.taken, cost);
              judged.answered(look, &words);
            }
            Err(refused) => {
              failures += 1;

              if refused.rests() || failures >= FAILURES_MOST {
                self.leave(talk, timing.last).await;

                return Some(match refused.rests() {
                  true => refused.why,
                  false => format!("the watching model failed {FAILURES_MOST} times running: {refused}"),
                });
              }

              // What it asked about is judged still, and is asked again though no other picture comes.
              waiting = Some(look.taken);
              after = Instant::now() + timing.pause;
            }
          }
        }
        _ = tick.tick() => {
          if frame > 0 {
            talk.say(json!({ "live": "seen", "frame": frame }).to_string());
          }
        }
        () = sleep_until(after), if pending && after > Instant::now() => {}
        _ = paused.changed() => {}
        () = sleep_until(lapses) => {
          if self.state().called.elapsed() >= timing.lapse {
            self.leave(talk, timing.last).await;

            return Some(format!("no call of the PC tool came for {} minutes", timing.lapse.as_secs() / 60));
          }
        }
      }
    }
  }

  fn heard(&self, words: &str, taken: Taken, cost: Cost) {
    let mut state = self.state();
    let samples = &mut state.samples;

    samples.looks += 1;
    samples.waited.add(cost.waited_ms);
    samples.beside.add(cost.beside);
    samples.first.add(cost.first_ms);
    samples.answer.add(cost.first_ms.map(|first| cost.total_ms.saturating_sub(first)));
    samples.total.add(Some(cost.total_ms));
    samples.cached.add(cost.cached_tokens);

    let before = state.news.untold();
    state.news.heard(words, taken);
    let moved = state.news.untold() != before;

    drop(state);

    if moved {
      self.moved.send_replace(());
    }
  }

  async fn leave(&self, talk: &mut Talk, within: Duration) {
    talk.say(json!({ "live": "end" }).to_string());

    let _ =
      tokio::time::timeout(within, async { while talk.hear().await.is_ok_and(|line| !is_last(&line)) {} })
        .await;
  }
}
