//! A drawn stand-in of a watched PC for measuring the watching model: a Paint window, a button that lights under
//! the mouse, a blinking caret, a dialog and a region selection, taking acts as the PC's engine does.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Mutex;
use std::time::Duration;

use axum::extract::ws::{Message, WebSocket};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use font8x8::UnicodeFonts;
use image::codecs::jpeg::JpegEncoder;
use image::{Rgb, RgbImage, imageops};
use serde_json::{Value, json};
use tokio::time::{Instant, MissedTickBehavior, interval};

const SIZE: [u32; 2] = [1280, 720];
const PAPER: [i32; 4] = [100, 140, 1180, 640];
const CIRCLE: ([i32; 2], i32) = ([800, 380], 60);
const DOT: [i32; 2] = [300, 380];
/// The square and roof a house is judged against, in pixels.
const HOUSE: [([i32; 2], [i32; 2]); 6] = [
  ([384, 360], [640, 360]),
  ([640, 360], [640, 504]),
  ([640, 504], [384, 504]),
  ([384, 504], [384, 360]),
  ([384, 360], [512, 252]),
  ([512, 252], [640, 360]),
];
const TARGET: [i32; 4] = [520, 300, 660, 400];
/// Don't save, the middle one of the dialog's three.
const BUTTONS: [(&str, [i32; 4]); 3] = [
  ("Save", [430, 400, 550, 440]),
  ("Don't save", [570, 400, 730, 440]),
  ("Cancel", [750, 400, 870, 440]),
];
const TOOL: [i32; 4] = [120, 90, 260, 126];
const FIELD: [i32; 4] = [900, 90, 1160, 126];
/// How far the pen goes in one tick: 1000 pixels a second, as the PC's hand does.
const STRIDE: f64 = 20.0;
const TICK: Duration = Duration::from_millis(20);
const TILE: i32 = 32;
const BLACK: Rgb<u8> = Rgb([20, 20, 20]);
const WHITE: Rgb<u8> = Rgb([255, 255, 255]);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Task {
  Line,
  House,
  Dialog,
  Region,
}

impl Task {
  pub const ALL: [Self; 4] = [Self::Line, Self::House, Self::Dialog, Self::Region];

  pub fn name(self) -> &'static str {
    match self {
      Self::Line => "line",
      Self::House => "house",
      Self::Dialog => "dialog",
      Self::Region => "region",
    }
  }

  /// The goal as a caller would word it.
  pub fn goal(self) -> &'static str {
    match self {
      Self::Line => {
        "In the open Paint window, draw one straight horizontal line with the brush, starting at the black dot and \
         going right, and stop the moment it touches the red circle. It must not go into the circle."
      }
      Self::House => {
        "Draw a house with the brush in the white canvas: a square body with the corners 300 500, 500 500, \
         500 700 and 300 700, and a triangle roof from 300 500 to 400 350 to 500 500. Places are thousandths of \
         the screen."
      }
      Self::Dialog => "A dialog asks whether to save the picture. Press Don't save.",
      Self::Region => {
        "A screen region selection covers the screen. Drag one rectangle that holds the whole red box with a small \
         margin."
      }
    }
  }
}

enum Step {
  /// The mouse to a place, the button as it is.
  Go([f64; 2]),
  Press,
  Release,
}

struct Running {
  id: u64,
  steps: VecDeque<Step>,
  stroke: bool,
  began: Instant,
}

struct Desk {
  task: Task,
  ink: RgbImage,
  pointer: [f64; 2],
  down: bool,
  pressed_at: [i32; 2],
  selection: Option<[i32; 4]>,
  clicked: Vec<&'static str>,
  dialog: bool,
  born: Instant,
}

/// What a run of a task left behind.
#[derive(Default)]
pub struct Outcome {
  pub done: bool,
  pub held: bool,
  pub ink: Vec<[i32; 2]>,
}

/// One run's desk and what it came to.
pub struct Measured {
  pub task: Task,
  pub number: usize,
  pub outcome: Mutex<Outcome>,
  /// Where the desk's picture at the start and the end is written, to be looked at.
  pub dump: Option<std::path::PathBuf>,
}

fn inside(at: [i32; 2], [left, top, right, bottom]: [i32; 4]) -> bool {
  (left..right).contains(&at[0]) && (top..bottom).contains(&at[1])
}

fn filled(picture: &mut RgbImage, [left, top, right, bottom]: [i32; 4], color: Rgb<u8>) {
  for y in top.max(0)..bottom.min(SIZE[1] as i32) {
    for x in left.max(0)..right.min(SIZE[0] as i32) {
      picture.put_pixel(x as u32, y as u32, color);
    }
  }
}

fn framed(picture: &mut RgbImage, rect: [i32; 4], color: Rgb<u8>, wide: i32) {
  let [left, top, right, bottom] = rect;

  filled(picture, [left, top, right, top + wide], color);
  filled(picture, [left, bottom - wide, right, bottom], color);
  filled(picture, [left, top, left + wide, bottom], color);
  filled(picture, [right - wide, top, right, bottom], color);
}

fn written(picture: &mut RgbImage, [x, y]: [i32; 2], text: &str, color: Rgb<u8>) {
  for (at, letter) in text.chars().enumerate() {
    let Some(glyph) = font8x8::BASIC_FONTS.get(letter) else {
      continue;
    };

    for (row, bits) in glyph.iter().enumerate() {
      for column in 0..8 {
        if bits & (1 << column) != 0 {
          let left = x + at as i32 * 16 + column * 2;
          let top = y + row as i32 * 2;

          filled(picture, [left, top, left + 2, top + 2], color);
        }
      }
    }
  }
}

impl Desk {
  fn new(task: Task) -> Self {
    Self {
      task,
      ink: RgbImage::from_pixel(SIZE[0], SIZE[1], WHITE),
      pointer: [60.0, 660.0],
      down: false,
      pressed_at: [0, 0],
      selection: None,
      clicked: Vec::new(),
      dialog: task == Task::Dialog,
      born: Instant::now(),
    }
  }

  fn at(&self) -> [i32; 2] {
    self.pointer.map(|part| part.round() as i32)
  }

  fn render(&self) -> RgbImage {
    let mut picture = RgbImage::from_pixel(SIZE[0], SIZE[1], Rgb([40, 90, 150]));

    filled(&mut picture, [0, 680, 1280, 720], Rgb([30, 30, 40]));
    filled(&mut picture, [80, 50, 1200, 660], Rgb([225, 225, 228]));
    written(&mut picture, [96, 60], "Untitled - Paint", BLACK);

    let lit = inside(self.at(), TOOL);

    filled(&mut picture, TOOL, if lit { Rgb([120, 180, 250]) } else { Rgb([200, 200, 205]) });
    written(&mut picture, [138, 100], "Brush", BLACK);
    filled(&mut picture, FIELD, WHITE);
    framed(&mut picture, FIELD, Rgb([120, 120, 120]), 2);
    written(&mut picture, [908, 100], "my picture", BLACK);

    if (self.born.elapsed().as_millis() / 530).is_multiple_of(2) {
      filled(&mut picture, [1072, 98, 1074, 118], BLACK);
    }

    let [left, top, right, bottom] = PAPER;

    for y in top..bottom {
      for x in left..right {
        picture.put_pixel(x as u32, y as u32, *self.ink.get_pixel(x as u32, y as u32));
      }
    }

    if self.task == Task::Line {
      let ([cx, cy], radius) = CIRCLE;

      for y in cy - radius - 3..=cy + radius + 3 {
        for x in cx - radius - 3..=cx + radius + 3 {
          let far = f64::from(x - cx).hypot(f64::from(y - cy));

          if (far - f64::from(radius)).abs() <= 2.0 {
            picture.put_pixel(x as u32, y as u32, Rgb([220, 30, 30]));
          }
        }
      }

      filled(&mut picture, [DOT[0] - 5, DOT[1] - 5, DOT[0] + 6, DOT[1] + 6], BLACK);
    }

    if self.task == Task::Region {
      filled(&mut picture, [TARGET[0], TARGET[1], TARGET[2], TARGET[3]], Rgb([220, 30, 30]));

      for pixel in picture.pixels_mut() {
        *pixel = Rgb(pixel.0.map(|part| (u16::from(part) * 7 / 10) as u8));
      }

      written(&mut picture, [440, 20], "Drag to select a region", WHITE);

      let drawn = if self.down {
        let [x, y] = self.at();
        let [from_x, from_y] = self.pressed_at;

        Some([from_x.min(x), from_y.min(y), from_x.max(x), from_y.max(y)])
      } else {
        self.selection
      };

      if let Some(rect) = drawn {
        framed(&mut picture, rect, WHITE, 3);
      }
    }

    if self.dialog {
      filled(&mut picture, [380, 270, 920, 470], Rgb([250, 250, 250]));
      framed(&mut picture, [380, 270, 920, 470], Rgb([60, 60, 60]), 2);
      written(&mut picture, [420, 310], "Do you want to save", BLACK);
      written(&mut picture, [420, 340], "changes to Untitled?", BLACK);

      for (name, rect) in BUTTONS {
        let lit = inside(self.at(), rect);

        filled(&mut picture, rect, if lit { Rgb([120, 180, 250]) } else { Rgb([205, 205, 210]) });
        framed(&mut picture, rect, Rgb([90, 90, 90]), 1);

        let left = (rect[0] + rect[2]) / 2 - name.len() as i32 * 8;

        written(&mut picture, [left, rect[1] + 12], name, BLACK);
      }
    }

    picture
  }

  fn dot(&mut self, [x, y]: [i32; 2], outcome: &mut Outcome) {
    if self.task == Task::Region || self.dialog || !inside([x, y], PAPER) {
      return;
    }

    filled(&mut self.ink, [x - 2, y - 2, x + 2, y + 2], BLACK);
    outcome.ink.push([x, y]);
  }

  /// One step of a move, at most `STRIDE` long; whether the place was reached.
  fn toward(&mut self, to: [f64; 2], outcome: &mut Outcome) -> bool {
    let far = (to[0] - self.pointer[0]).hypot(to[1] - self.pointer[1]);
    let share = if far <= STRIDE { 1.0 } else { STRIDE / far };
    let from = self.pointer;

    self.pointer = [0, 1].map(|axis| from[axis] + (to[axis] - from[axis]) * share);

    if self.down {
      let steps = (far.min(STRIDE) / 2.0).ceil().max(1.0);

      for step in 0..=steps as u32 {
        let part = f64::from(step) / steps;
        let at = [0, 1].map(|axis| (from[axis] + (self.pointer[axis] - from[axis]) * part).round() as i32);

        self.dot(at, outcome);
      }
    }

    share == 1.0
  }

  fn press(&mut self, outcome: &mut Outcome) {
    self.down = true;
    self.pressed_at = self.at();
    self.dot(self.at(), outcome);
  }

  fn release(&mut self, outcome: &mut Outcome) {
    if !self.down {
      return;
    }

    self.down = false;
    let at = self.at();
    let [from_x, from_y] = self.pressed_at;
    let rect = [from_x.min(at[0]), from_y.min(at[1]), from_x.max(at[0]), from_y.max(at[1])];

    match self.task {
      Task::Region if rect[2] - rect[0] > 5 && rect[3] - rect[1] > 5 => {
        self.selection = Some(rect);
        outcome.done = rect[0] <= TARGET[0]
          && rect[1] <= TARGET[1]
          && rect[2] >= TARGET[2]
          && rect[3] >= TARGET[3]
          && rect[0] >= TARGET[0] - 60
          && rect[1] >= TARGET[1] - 60
          && rect[2] <= TARGET[2] + 60
          && rect[3] <= TARGET[3] + 60;
      }
      Task::Dialog if self.dialog => {
        for (name, rect) in BUTTONS {
          if inside(at, rect) && inside(self.pressed_at, rect) {
            self.clicked.push(name);
            self.dialog = false;
          }
        }

        outcome.done = self.clicked == ["Don't save"];
      }
      _ => {}
    }
  }
}

/// Whether the ink of a run is what its task asked: a line that ends at the circle, or the house's six edges.
pub fn drawn(task: Task, outcome: &Outcome) -> bool {
  let ink = &outcome.ink;

  match task {
    Task::Line => {
      let edge = CIRCLE.0[0] - CIRCLE.1;
      let right = ink.iter().map(|at| at[0]).max().unwrap_or(0);
      let left = ink.iter().map(|at| at[0]).min().unwrap_or(i32::MAX);
      let level = ink.iter().all(|at| (at[1] - DOT[1]).abs() <= 15);

      level && left <= DOT[0] + 20 && (edge - 8..=edge + 25).contains(&right) && !outcome.held
    }
    Task::House => {
      let off = |at: [i32; 2], (from, to): ([i32; 2], [i32; 2])| {
        let (a, b) = (from.map(f64::from), to.map(f64::from));
        let p = at.map(f64::from);
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let part = (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);

        (p[0] - a[0] - part * dx).hypot(p[1] - a[1] - part * dy)
      };
      let covered = HOUSE.iter().all(|&(from, to)| {
        let near = (0..=20)
          .filter(|step| {
            let on = [0, 1].map(|axis| from[axis] + (to[axis] - from[axis]) * step / 20);

            ink.iter().any(|at| (at[0] - on[0]).abs() <= 14 && (at[1] - on[1]).abs() <= 14)
          })
          .count();

        near >= 17
      });
      let stray = ink.iter().filter(|&&at| HOUSE.iter().all(|&edge| off(at, edge) > 22.0)).count();

      covered && stray * 5 < ink.len() && !outcome.held
    }
    Task::Dialog | Task::Region => outcome.done,
  }
}

impl Measured {
  fn keep(&self, desk: &Desk, when: &str) {
    if let Some(dump) = &self.dump {
      let name = format!("{}-{}-{when}.jpg", self.task.name(), self.number);

      desk.render().save(dump.join(name)).unwrap();
    }
  }
}

fn jpeg(picture: &RgbImage) -> String {
  let mut bytes = Vec::new();

  JpegEncoder::new_with_quality(&mut bytes, 85).encode_image(picture).unwrap();

  STANDARD.encode(bytes)
}

fn tiles(before: &RgbImage, after: &RgbImage) -> HashSet<(i32, i32)> {
  let width = SIZE[0] as usize * 3;

  before
    .as_raw()
    .chunks(width)
    .zip(after.as_raw().chunks(width))
    .enumerate()
    .filter(|(_, (was, now))| was != now)
    .flat_map(|(row, (was, now))| {
      was
        .chunks(TILE as usize * 3)
        .zip(now.chunks(TILE as usize * 3))
        .enumerate()
        .filter(|(_, (was, now))| was != now)
        .map(move |(column, _)| (column as i32, row as i32 / TILE))
    })
    .collect()
}

/// The pictures on their way and when each place last changed, as the engine keeps them.
#[derive(Default)]
struct Sent {
  picture: Option<RgbImage>,
  frames: u64,
  seen: u64,
  stamps: HashMap<(i32, i32), u64>,
  recent: VecDeque<HashSet<(i32, i32)>>,
}

impl Sent {
  fn next(&mut self, screen: RgbImage, desk: &Desk) -> Option<String> {
    if self.frames - self.seen >= 2 {
      return None;
    }

    let n = self.frames + 1;
    let mut frame = json!({
      "n": n,
      "size": SIZE,
      "pointer": desk.at(),
      "window": { "id": "w1", "program": "mspaint.exe", "title": "Untitled - Paint" },
    });
    let changed = match &self.picture {
      Some(before) => tiles(before, &screen),
      None => HashSet::new(),
    };

    if self.picture.is_some() && changed.is_empty() {
      return None;
    }

    let edge = |of: fn(&(i32, i32)) -> i32, last: bool| {
      let found = if last { changed.iter().map(of).max() } else { changed.iter().map(of).min() };

      (found.unwrap_or(0) + i32::from(last)) * TILE
    };
    let rect = [
      edge(|at| at.0, false),
      edge(|at| at.1, false),
      edge(|at| at.0, true),
      edge(|at| at.1, true),
    ];
    let [left, top, right, bottom] =
      [rect[0], rect[1], rect[2].min(SIZE[0] as i32), rect[3].min(SIZE[1] as i32)];

    if self.picture.is_none() || (right - left) * (bottom - top) * 2 > (SIZE[0] * SIZE[1]) as i32 {
      frame["whole"] = json!(jpeg(&screen));
    } else {
      let (width, height) = ((right - left) as u32, (bottom - top) as u32);
      let part = imageops::crop_imm(&screen, left as u32, top as u32, width, height).to_image();

      frame["changes"] = json!([{ "rect": [left, top, width, height], "after": jpeg(&part) }]);
    }

    self.stamps.extend(changed.iter().map(|&at| (at, n)));
    self.recent.push_back(changed);

    if self.recent.len() > 10 {
      self.recent.pop_front();
    }

    self.frames = n;
    self.picture = Some(screen);

    Some(format!("{{\"live\":\"frame\",{}", &frame.to_string()[1..]))
  }

  fn stale(&self, screen: &RgbImage, at: [i32; 2], judged: u64) -> bool {
    let unsent = self.picture.as_ref().map(|sent| tiles(sent, screen)).unwrap_or_default();
    let moving =
      |tile: &(i32, i32)| self.recent.iter().filter(|changed| changed.contains(tile)).count() > 5;
    let near = |part: i32| (part - 48) / TILE..=(part + 48) / TILE;

    near(at[0]).any(|column| {
      near(at[1]).any(|row| {
        let tile = (column, row);
        let changed = unsent.contains(&tile) || self.stamps.get(&tile).is_some_and(|&n| n > judged);

        changed && !moving(&tile)
      })
    })
  }
}

fn did(id: u64, ms: u64, refusal: Option<(Option<&str>, &str)>) -> String {
  let mut line = format!("{{\"live\":\"did\",\"id\":{id},\"ms\":{ms}");

  if let Some((code, message)) = refusal {
    if let Some(code) = code {
      line.push_str(&format!(",\"code\":{}", json!(code)));
    }

    line.push_str(&format!(",\"message\":{}", json!(message)));
  }

  line.push('}');
  line
}

fn place(at: &Value) -> [f64; 2] {
  [at["x"].as_f64().unwrap(), at["y"].as_f64().unwrap()]
}

/// The steps an action takes of the hand, `down` where a held stroke has the button.
fn steps(action: &Value, down: bool) -> VecDeque<Step> {
  let mut steps = VecDeque::new();

  match action["kind"].as_str().unwrap() {
    "move" => steps.push_back(Step::Go(place(action))),
    "click" => {
      steps.push_back(Step::Go(place(action)));

      for _ in 0..action["count"].as_u64().unwrap_or(1) {
        steps.extend([Step::Press, Step::Release]);
      }
    }
    "drag" => steps.extend([
      Step::Go(place(&action["from"])),
      Step::Press,
      Step::Go(place(&action["to"])),
      Step::Release,
    ]),
    "stroke" => {
      let points = action["points"].as_array().unwrap();

      if !down {
        steps.extend([Step::Go(place(&points[0])), Step::Press]);
      }

      steps.extend(points.iter().skip(usize::from(!down)).map(|point| Step::Go(place(point))));

      if action["hold"] != true {
        steps.push_back(Step::Release);
      }
    }
    _ => {}
  }

  steps
}

/// The PC of one run: the kept call taken as the engine takes it, until `end` or its seconds.
pub async fn served(mut socket: WebSocket, run: std::sync::Arc<Measured>) {
  let Some(Ok(Message::Binary(first))) = socket.recv().await else {
    return;
  };
  let first: Value = serde_json::from_slice(&first).unwrap();
  let seconds = first["live"]["seconds"].as_u64().unwrap();
  let began = Instant::now();
  let mut desk = Desk::new(run.task);
  let mut sent = Sent::default();
  let mut running: Option<Running> = None;
  let mut waiting: VecDeque<(u64, Value)> = VecDeque::new();
  let mut acted = 0;
  let mut tick = interval(TICK);
  tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
  let mut ticks = 0u32;
  let send = |line: String| Message::Binary(format!("{line}\n").into_bytes().into());

  run.keep(&desk, "start");

  loop {
    let mut lines = Vec::new();

    tokio::select! {
      message = socket.recv() => {
        let Some(Ok(message)) = message else {
          return;
        };
        let Message::Binary(bytes) = message else {
          continue;
        };
        let heard: Value = serde_json::from_slice(&bytes).unwrap();

        match heard["live"].as_str() {
          Some("seen") => sent.seen = heard["frame"].as_u64().unwrap(),
          Some("end") => break,
          Some("stop") => {
            waiting.clear();

            if let Some(stopped) = running.take() {
              lines.push(did(stopped.id, 0, Some((None, "Stopped before its end."))));
            }

            desk.release(&mut run.outcome.lock().unwrap());
          }
          Some("act") => {
            let (id, action) = (heard["id"].as_u64().unwrap(), heard["action"].clone());
            let judged = heard["frame"].as_u64().unwrap();

            println!("  {:>6} ms act {id} on frame {judged}: {action}", began.elapsed().as_millis());
            let pressed = match action["kind"].as_str().unwrap() {
              "click" | "wheel" => Some(place(&action)),
              "drag" => Some(place(&action["from"])),
              "stroke" if !desk.down => Some(place(&action["points"][0])),
              _ => None,
            };
            let pressed = pressed.map(|at| at.map(|part| part as i32));

            if pressed.is_some_and(|at| sent.stale(&desk.render(), at, judged)) {
              let why = "The screen changed there since that picture.";

              lines.push(did(id, 0, Some((Some("stale"), why))));
            } else if action["kind"] == "stroke" && running.as_ref().is_some_and(|running| running.stroke) {
              let old = running.take().unwrap();
              let why = "Another stroke took its place.";

              lines.push(did(old.id, old.began.elapsed().as_millis() as u64, Some((None, why))));
              running = Some(Running { id, steps: steps(&action, desk.down), stroke: true, began: Instant::now() });
            } else {
              waiting.push_back((id, action));
            }
          }
          _ => {}
        }
      }
      _ = tick.tick() => {
        let mut outcome = run.outcome.lock().unwrap();

        ticks += 1;

        if running.is_none()
          && let Some((id, action)) = waiting.pop_front()
        {
          let stroke = action["kind"] == "stroke";

          if !stroke {
            desk.release(&mut outcome);
          }

          running = Some(Running { id, steps: steps(&action, desk.down), stroke, began: Instant::now() });
        }

        if let Some(act) = &mut running {
          match act.steps.front() {
            Some(&Step::Go(to)) => {
              if desk.toward(to, &mut outcome) {
                act.steps.pop_front();
              }
            }
            Some(Step::Press) => {
              desk.press(&mut outcome);
              act.steps.pop_front();
            }
            Some(Step::Release) => {
              desk.release(&mut outcome);
              act.steps.pop_front();
            }
            None => {}
          }

          if act.steps.is_empty() {
            acted += 1;
            lines.push(did(act.id, act.began.elapsed().as_millis() as u64, None));
            running = None;
          }
        }

        outcome.held = desk.down;
        drop(outcome);

        // Ten pictures a second at most.
        if ticks % 5 == 1
          && let Some(frame) = sent.next(desk.render(), &desk)
        {
          lines.push(frame);
        }

        if began.elapsed() >= Duration::from_secs(seconds) {
          break;
        }
      }
    }

    for line in lines {
      if line.starts_with("{\"live\":\"did\"") {
        println!("  {:>6} ms {line}", began.elapsed().as_millis());
      }

      if socket.send(send(line)).await.is_err() {
        return;
      }
    }
  }

  run.keep(&desk, "end");

  // Ending lifts a held button.
  let whole = {
    let mut outcome = run.outcome.lock().unwrap();
    outcome.held = desk.down;
    desk.release(&mut outcome);
    jpeg(&desk.render())
  };
  let answer = json!({
    "ok": true, "did": 0, "window": { "id": "w1" }, "whole": whole,
    "took": { "live": { "ms": began.elapsed().as_millis() as u64, "frames": sent.frames, "actions": acted } },
  });
  let _ = socket.send(send(answer.to_string())).await;
}
