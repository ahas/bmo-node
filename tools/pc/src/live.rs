//! The watch loop (docs/tools.md, 「The PC tool」): the PC's screen is looked at by the watching model as it
//! changes, one look at a time in one conversation, and each order it answers goes to the PC over the one kept
//! call.

use std::collections::{HashSet, VecDeque};
use std::time::Duration;

use futures_util::StreamExt;
use futures_util::future::BoxFuture;
use futures_util::stream::FuturesUnordered;
use node_check::hub_stream::Unanswered;
use node_check::talk::{Talk, is_last};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use tokio::sync::mpsc;
use tokio::time::{Instant, MissedTickBehavior, interval};

use crate::millis;
use crate::orders::{self, Order, TOLD};
use watching::canvas::{Canvas, Patch};
use watching::conversation::{Conversation, turn};
use watching::watcher::Watcher;

/// How many orders a goal is given: past them it goes back to the caller, who sees what the orders did not.
const ACTS_MOST: u32 = 8;
/// How many looks running may send no order, whether or not one is under way: the caller's turn waits for the call,
/// and waiting for a screen to change is the standing watching's work.
const QUIET_MOST: u32 = 20;
/// How many orders the model is reminded of.
const REMEMBERED: usize = 6;
/// How many times running the same refusal ends the watching.
const REFUSALS_MOST: u32 = 3;
/// How many late answers running end the watching.
const LATE_MOST: u32 = 3;
/// How much of an order is kept to remind the model of it.
const ORDER_CHARS: usize = 80;
/// The most windows the model is told of.
const WINDOWS_MOST: usize = 15;

/// What came of a watching.
pub(crate) struct Watched {
  /// The PC's last answer; none where the screen was never watched to the end.
  pub last: Option<Map<String, Value>>,
  /// Why it ended and what was ordered last, for the caller.
  pub note: String,
  pub looks: u64,
  /// The median time of a look.
  pub look_ms: u64,
}

#[derive(Deserialize)]
#[serde(tag = "live", rename_all = "lowercase")]
enum PcLine {
  Frame {
    n: u64,
    size: [u32; 2],
    #[serde(default)]
    whole: Option<String>,
    #[serde(default)]
    changes: Vec<Patch>,
    pointer: [i32; 2],
    #[serde(default)]
    window: Option<Front>,
  },
  Did {
    id: u64,
    #[serde(default)]
    ms: u64,
    #[serde(default)]
    code: Option<String>,
    #[serde(default)]
    message: Option<String>,
  },
}

#[derive(Deserialize)]
struct Front {
  id: String,
  program: String,
  title: String,
}

/// An order as the model is reminded of it.
struct Given {
  id: u64,
  line: String,
  came: Option<String>,
  holds: bool,
}

/// An act of the look numbered `seq`, to be sent.
struct Act {
  seq: u64,
  begun: Instant,
  line: String,
  action: Value,
  holds: bool,
}

/// The most pictures one conversation holds before it starts over.
const PICTURES: usize = 10;

/// A look as it ended: the time it took, and the turn asked with the answer it had.
type Looked = (Duration, Result<(Value, String), String>);

/// A line of the look numbered `seq`, begun at `begun`, which saw the picture numbered `frame`.
struct Said {
  seq: u64,
  begun: Instant,
  frame: u64,
  line: String,
}

struct Watching<'a> {
  talk: &'a mut Talk,
  canvas: Canvas,
  frame: u64,
  pointer: [i32; 2],
  front: Option<Front>,
  held: bool,
  given: VecDeque<Given>,
  orders: u64,
  /// The number of the next look.
  looks: u64,
  /// The orders sent that the PC has not answered.
  running: HashSet<u64>,
  /// How many orders were sent, whether one was since the last look ended, and how many looks running ended with
  /// none.
  sent: u32,
  ordered: bool,
  quiet: u32,
  /// The stroke the PC draws: its order's id and its look.
  drawing: Option<(u64, u64)>,
  /// What the same look answered after that stroke, held until it ends: the PC would take a new stroke in the
  /// place of the one drawn.
  queued: VecDeque<Act>,
  /// When what waits goes on: a little after the stroke before it ended.
  due: Option<Instant>,
  /// The number of the next look when `done` was first answered.
  done: Option<u64>,
  refused: Option<(String, u32)>,
  /// Whether something came that the model has not looked at.
  news: bool,
  answered: bool,
}

impl Watching<'_> {
  fn say(&self, line: Value) {
    self.talk.say(line.to_string());
  }

  fn remember(&mut self, line: &str, came: Option<String>, holds: bool) -> u64 {
    self.orders += 1;
    let line = line.chars().take(ORDER_CHARS).collect();

    self.given.push_back(Given {
      id: self.orders,
      line,
      came,
      holds,
    });

    if self.given.len() > REMEMBERED {
      self.given.pop_front();
    }

    self.orders
  }

  fn send(&mut self, act: Act, frame: u64) {
    // The PC lets a held button go before anything but a stroke that holds it.
    self.held = act.holds;

    let id = self.remember(&act.line, None, act.holds);

    (self.sent, self.ordered) = (self.sent + 1, true);
    self.running.insert(id);

    if act.action["kind"] == "stroke" {
      self.drawing = Some((id, act.seq));
    }

    self.say(json!({ "live": "act", "id": id, "frame": frame, "action": act.action }));
  }

  /// The stroke under way ended: what waited for it goes on after `settle`, unless the PC refused it.
  fn drawn(&mut self, id: u64, refused: bool, settle: Duration) {
    if self.drawing.is_none_or(|(drawing, _)| drawing != id) {
      return;
    }

    self.drawing = None;

    if refused {
      self.queued.clear();
    }

    self.due = (!self.queued.is_empty()).then(|| Instant::now() + settle);
  }

  /// Whether no order is under way or waits to be sent.
  fn settled(&self) -> bool {
    self.running.is_empty() && self.queued.is_empty() && self.drawing.is_none()
  }

  fn stop(&mut self) {
    self.held = false;
    self.drawing = None;
    self.queued.clear();
    self.due = None;
    self.say(json!({ "live": "stop" }));
  }

  /// Stop where the button is down: what was last ordered is too old to go on with.
  fn let_go(&mut self) {
    if self.held || self.drawing.is_some() {
      self.stop();
    }
  }

  /// Send what waited, up to the next stroke.
  fn go_on(&mut self, stale: Duration) {
    self.due = None;

    if self.queued.front().is_some_and(|next| next.begun.elapsed() > stale) {
      self.queued.clear();
      self.let_go();
    }

    while self.drawing.is_none()
      && let Some(next) = self.queued.pop_front()
    {
      self.send(next, self.frame);
    }
  }

  /// A line of the PC's that is not its last.
  fn heard(&mut self, line: &str, settle: Duration) -> Result<(), String> {
    let Ok(line) = serde_json::from_str::<PcLine>(line) else {
      return Ok(());
    };

    match line {
      PcLine::Frame {
        n,
        size,
        whole,
        changes,
        pointer,
        window,
      } => {
        self.canvas.lay(size, whole.as_deref(), &changes)?;
        (self.frame, self.pointer, self.front) = (n, pointer, window);
        self.say(json!({ "live": "seen", "frame": n }));
      }
      PcLine::Did {
        id,
        ms,
        code,
        message,
      } => {
        self.running.remove(&id);

        let came = match (&code, &message) {
          (Some(code), message) => format!("refused {code}: {}", message.as_deref().unwrap_or_default()),
          (None, Some(message)) => message.clone(),
          (None, None) => format!("done in {ms} ms"),
        };

        if let Some(given) = self.given.iter_mut().find(|given| given.id == id) {
          self.held &= !(given.holds && code.is_some());
          given.came = Some(came.clone());
        }

        self.drawn(id, code.is_some(), settle);

        // A stopped or replaced order has a message and no code, and counts neither way.
        match code {
          Some(code) => {
            let times = self.refused.take().filter(|(last, _)| *last == code).map_or(0, |(_, times)| times);

            self.refused = Some((code, times + 1));

            if times + 1 >= REFUSALS_MOST {
              return Err(format!("the same refusal came {REFUSALS_MOST} times running: {came}"));
            }
          }
          None if message.is_none() => self.refused = None,
          None => {}
        }
      }
    }

    self.news = true;

    Ok(())
  }

  /// Follow one line of the model's; why the watching ends, where it does.
  fn follow(&mut self, said: &Said, stale: Duration) -> Option<String> {
    if said.begun.elapsed() > stale {
      self.let_go();

      return None;
    }

    if said.line.is_empty() || said.line.starts_with("```") {
      return None;
    }

    let mut order = orders::read(&said.line, self.canvas.size()?);

    // A goal is not reached while what was ordered for it is under way or the button is down.
    if order == Some(Order::Done) && (!self.settled() || self.held) {
      order = Some(Order::Wait);
    }

    // Only a look begun after the first `done` can confirm it, and one that says anything else takes it back.
    match (&order, self.done) {
      (Some(Order::Done), Some(after)) if said.seq >= after => return Some("done".to_owned()),
      (Some(Order::Done), None) => {
        self.done = Some(self.looks);
        self.news = true;
      }
      (Some(Order::Done), Some(_)) => {}
      _ => self.done = None,
    }

    match order {
      Some(Order::Act { action, holds }) => {
        if self.sent as usize + self.queued.len() >= ACTS_MOST as usize {
          return self.settled().then(|| format!("the goal was not reached in {ACTS_MOST} orders"));
        }

        let stroke = action["kind"] == "stroke";

        let act = Act {
          seq: said.seq,
          begun: said.begun,
          line: said.line.clone(),
          action,
          holds,
        };

        let waiting = self.queued.front().map(|next| next.seq);

        if waiting == Some(said.seq)
          || waiting.is_none() && stroke && self.drawing.is_some_and(|(_, seq)| seq == said.seq)
        {
          self.queued.push_back(act);
        } else if waiting.is_some() && stroke && !holds {
          // The strokes one look ordered are drawn to the end before another look's finished stroke.
        } else {
          self.queued.clear();
          self.due = None;
          self.send(act, said.frame);
        }
      }
      Some(Order::Stop) => self.stop(),
      Some(Order::Wait | Order::Done) => {}
      Some(Order::Stuck(why)) => return Some(format!("stuck: {why}")),
      None => {
        self.remember(&said.line, Some("this line was not understood".to_owned()), false);
      }
    }

    None
  }

  /// The screen as it now is, with where the mouse stands and what came of the orders.
  fn look(&self) -> Option<Value> {
    let size = self.canvas.size()?;
    let [x, y] = [0, 1].map(|axis| i64::from(self.pointer[axis]) * 1000 / i64::from(size[axis].max(1)));
    let button = if self.held { "held down" } else { "up" };
    let mut state = format!("Mouse: {x} {y}, button {button}\n");

    if let Some(front) = &self.front {
      state.push_str(&format!("Front window: {} ({}, {})\n", front.title, front.program, front.id));
    }

    if !self.given.is_empty() {
      state.push_str("Last orders:\n");
    }

    for given in &self.given {
      let came = given.came.as_deref().unwrap_or("running");

      state.push_str(&format!("- {}: {came}\n", given.line));
    }

    for waiting in &self.queued {
      state.push_str(&format!("- {}: running\n", waiting.line));
    }

    Some(turn(Some(&state), &self.canvas.jpeg()?))
  }

  fn orders_given(&self) -> String {
    if self.given.is_empty() {
      return String::new();
    }

    let given: Vec<String> = self
      .given
      .iter()
      .map(|given| format!("{} ({})", given.line, given.came.as_deref().unwrap_or("not told")))
      .collect();

    format!(" The last orders given while watching, which may have run: {}.", given.join("; "))
  }
}

/// The windows of the answer `listed`, as the model is told of them.
fn listed(listed: &Value) -> String {
  let windows = listed.as_array().into_iter().flatten().take(WINDOWS_MOST);
  let lines: String = windows
    .filter_map(|window| Some((window["id"].as_str()?, window["title"].as_str()?)))
    .map(|(id, title)| format!("- {id}: {title}\n"))
    .collect();

  if lines.is_empty() { lines } else { format!("Windows:\n{lines}") }
}

fn lost(why: Unanswered) -> String {
  match why {
    Unanswered::Unreached(why) | Unanswered::Ended(why) => why,
    Unanswered::NotOffered | Unanswered::Absent => "the PC could not be reached".to_owned(),
  }
}

/// The PC's last answer read, or why it says the screen was not watched.
fn last_answer(line: &str) -> Result<Map<String, Value>, String> {
  match serde_json::from_str::<Value>(line) {
    Ok(Value::Object(answer)) => Ok(answer),
    _ => Err("the PC's last answer does not read".to_owned()),
  }
}

/// Watch the screen over `talk` for `goal`, the model asked under `key`, until something ends it.
pub(crate) async fn watch(
  mut talk: Talk,
  watcher: &Watcher,
  key: &str,
  goal: &str,
  windows: &Value,
) -> Watched {
  let pace = watcher.pace;
  // What never changes stands first, so the model server reads it once.
  let told = format!("{TOLD}\n\nGoal: {goal}\n{}", listed(windows));
  let mut conversation = Conversation::new(told, PICTURES);
  let mut answer_before = String::new();
  let mut watching = Watching {
    talk: &mut talk,
    canvas: Canvas::default(),
    frame: 0,
    pointer: [0, 0],
    front: None,
    held: false,
    given: VecDeque::new(),
    orders: 0,
    looks: 1,
    running: HashSet::new(),
    sent: 0,
    ordered: false,
    quiet: 0,
    drawing: None,
    queued: VecDeque::new(),
    due: None,
    done: None,
    refused: None,
    news: false,
    answered: false,
  };
  let (lines, mut said) = mpsc::unbounded_channel::<Said>();
  let mut looking: FuturesUnordered<BoxFuture<'_, Looked>> = FuturesUnordered::new();
  let mut spent: Vec<Duration> = Vec::new();
  let started = Instant::now();
  let (mut looked, mut told, mut timely) = (started, started, started);
  let mut late = 0;
  let mut tick = interval(pace.gap.div_f32(4.0).max(Duration::from_millis(1)));
  tick.set_missed_tick_behavior(MissedTickBehavior::Delay);

  // What the tool ends the watching for, or what the PC ended it with.
  let ended: Result<String, Result<String, String>> = loop {
    tokio::select! {
      biased;
      line = watching.talk.hear() => match line {
        Ok(line) if is_last(&line) => break Err(Ok(line)),
        Ok(line) => {
          if let Err(why) = watching.heard(&line, pace.settle) {
            break Ok(why);
          }
        }
        Err(why) => break Err(Err(lost(why))),
      },
      Some(line) = said.recv() => {
        watching.answered = true;

        if line.begun.elapsed() <= pace.stale {
          timely = Instant::now();
        }

        if let Some(why) = watching.follow(&line, pace.stale) {
          break Ok(why);
        }
      }
      Some((took, answer)) = looking.next(), if !looking.is_empty() => {
        match answer {
          Ok((asked, words)) => {
            conversation.answered(asked, &words);
            answer_before = words;
            watching.answered = true;
            spent.push(took);

            if took > pace.stale {
              late += 1;
              watching.let_go();

              if late >= LATE_MOST {
                break Ok(format!(
                  "the watching model answered too late to steer by {LATE_MOST} times running, so go on with actions, \
                   picture by picture"
                ));
              }
            } else {
              (late, timely) = (0, Instant::now());
            }

            watching.quiet = match std::mem::take(&mut watching.ordered) {
              true => 0,
              false => watching.quiet + 1,
            };

            if watching.quiet >= QUIET_MOST {
              break Ok(format!("{QUIET_MOST} looks running ordered nothing"));
            }
          }
          Err(why) => break Ok(why),
        }
      }
      _ = tick.tick() => {
        if watching.frame == 0 && started.elapsed() >= pace.last {
          break Ok("the PC sent no picture".to_owned());
        }

        if watching.looks > 1 && timely.elapsed() >= pace.late {
          break Ok(format!(
            "the watching model gave no answer in time for {} seconds, so go on with actions, picture by picture",
            pace.late.as_secs()
          ));
        }

        if told.elapsed() >= pace.seen && watching.frame > 0 {
          told = Instant::now();
          watching.say(json!({ "live": "seen", "frame": watching.frame }));
        }

        if watching.due.is_some_and(|due| Instant::now() >= due) {
          watching.go_on(pace.stale);
        }

        watching.news |= looking.is_empty() && looked.elapsed() >= pace.idle;

        if watching.news
          && looking.is_empty()
          && (watching.looks == 1 || looked.elapsed() >= pace.gap)
          && let Some(look) = watching.look()
        {
          (looked, watching.news) = (Instant::now(), false);

          if watching.looks == 1 {
            timely = looked;
          }

          let (seq, frame, begun, lines) = (watching.looks, watching.frame, looked, lines.clone());
          let messages = conversation.asking(&look, &answer_before);
          watching.looks += 1;
          looking.push(Box::pin(async move {
            let say = |line: &str| {
              let line = line.trim().to_owned();
              let _ = lines.send(Said { seq, begun, frame, line });
            };
            let mut part = String::new();
            let reply = watcher
              .send(key, messages, |piece| {
                part.push_str(piece);

                while let Some(end) = part.find('\n') {
                  say(&part[..end]);
                  part.drain(..=end);
                }
              })
              .await;
            let answer = reply.map(|reply| {
              // A line the length limit cut off is not the order the model meant.
              if !reply.cut {
                say(&part);
              }

              (look, reply.words)
            });

            (begun.elapsed(), answer.map_err(|refused| refused.why))
          }));
        }
      }
    }
  };
  let answered = watching.answered;
  let (why, last) = match ended {
    // The tool ends it, and the PC still sends its last answer.
    Ok(why) => {
      watching.say(json!({ "live": "end" }));
      let last = tokio::time::timeout(pace.last, async {
        loop {
          match watching.talk.hear().await {
            Ok(line) if is_last(&line) => return last_answer(&line),
            Ok(_) => {}
            Err(why) => return Err(lost(why)),
          }
        }
      })
      .await
      .unwrap_or_else(|_| Err("the PC sent no last answer".to_owned()));

      (why, last)
    }
    Err(line) => match line.and_then(|line| last_answer(&line)) {
      Ok(last) => {
        let said = last.get("message").and_then(Value::as_str);
        (said.unwrap_or("the PC ended it").to_owned(), Ok(last))
      }
      Err(why) => (why.clone(), Err(why)),
    },
  };
  // Without a first picture and a first answer of the model, the caller is answered as if it had not watched.
  let watched = watching.frame > 0 && answered;
  let note = if watched {
    format!("Watching ended: {}.{}", why.trim_end_matches('.'), watching.orders_given())
  } else if watching.frame == 0 && !answered {
    format!("The screen was not watched: {}.", why.trim_end_matches('.'))
  } else {
    format!("The screen was not watched: {}.{}", why.trim_end_matches('.'), watching.orders_given())
  };
  spent.sort_unstable();

  Watched {
    last: last.ok().filter(|_| watched),
    note,
    looks: watching.looks - 1,
    look_ms: spent.get(spent.len() / 2).copied().map_or(0, millis),
  }
}
