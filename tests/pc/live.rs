//! A call that asks to watch the screen (docs/tools.md, 「The PC tool」): a stand-in model that answers by a
//! script, and a stand-in PC behind the hub.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::Router;
use axum::extract::State;
use axum::extract::ws::{Message, WebSocket};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::IntoResponse;
use axum::routing::{get, post};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use image::codecs::jpeg::JpegEncoder;
use image::{Rgb, RgbImage};
use pc_tool::Answer;
use serde_json::{Value, json};
use tokio::net::TcpListener;
use watching::watcher::{ADDRESS, MODEL, Pace, Watcher};

use super::desk::{self, Measured, Task};
use super::{Hub, Stage, Stream, answering};
use crate::support::ssh::PATIENCE;
use crate::support::watch::{Model, until};

/// What the stand-in model and the stand-in PC tell each other.
#[derive(Default)]
pub struct Screen {
  /// The code the gateway refuses the agent with.
  refused: Option<&'static str>,
  /// The key and body of each look.
  asked: Mutex<Vec<(String, Value)>>,
  /// One answer of two strokes.
  two: bool,
  slow: Option<Slow>,
  /// The answer to every look, where one order is all the model knows.
  always: Option<&'static str>,
  /// The PC never says what came of an act.
  mute: bool,
  /// The answer to the first look, where the model goes on with `always`.
  first: Option<&'static str>,
  /// When the one late answer was sent.
  late_sent: Mutex<Option<Instant>>,
}

/// How a stand-in model that misses the age limit does so.
#[derive(Clone, Copy)]
enum Slow {
  /// Every answer after the first comes this late.
  AfterFirst(Duration),
  /// The second answer alone comes this late.
  Once(Duration),
  Never,
}

fn said(pieces: &[&str]) -> ([(header::HeaderName, &'static str); 1], String) {
  let events: String = pieces
    .iter()
    .map(|piece| format!("data: {}\n\n", json!({ "choices": [{ "delta": { "content": piece } }] })))
    .collect();

  ([(header::CONTENT_TYPE, "text/event-stream")], format!("{events}data: [DONE]\n\n"))
}

async fn slow_answer(screen: &Screen, slow: Slow, number: usize) -> &'static str {
  match (slow, number) {
    (Slow::Never, _) => std::future::pending().await,
    (_, 1) => "hold 100,100 500,500",
    (Slow::AfterFirst(delay), _) => {
      tokio::time::sleep(delay).await;
      "click 10 10"
    }
    (Slow::Once(delay), 2) => {
      tokio::time::sleep(delay).await;
      *screen.late_sent.lock().unwrap() = Some(Instant::now());
      "click 10 10"
    }
    (Slow::Once(_), _) => match *screen.late_sent.lock().unwrap() {
      Some(sent) if sent.elapsed() > Duration::from_millis(200) => "done",
      _ => "wait",
    },
  }
}

fn picture(shade: u8) -> String {
  let mut bytes = Vec::new();

  JpegEncoder::new(&mut bytes)
    .encode_image(&RgbImage::from_pixel(100, 100, Rgb([shade; 3])))
    .unwrap();

  STANDARD.encode(bytes)
}

/// A line that goes on: a PC writes `live` first, which is all the road reads of it.
fn line(kind: &str, rest: Value) -> String {
  format!("{{\"live\":\"{kind}\",{}", &rest.to_string()[1..])
}

fn frame(n: u64) -> String {
  let mut frame = json!({
    "n": n, "size": [100, 100], "pointer": [0, 0],
    "window": { "id": "w1", "program": "mspaint.exe", "title": "Paint" },
  });

  if n == 1 {
    frame["whole"] = json!(picture(255));
  } else {
    frame["changes"] = json!([{ "rect": [40, 40, 16, 16], "after": picture(0) }]);
  }

  line("frame", frame)
}

fn first_answer() -> Value {
  json!({ "ok": true, "did": 1, "windows": [], "window": { "id": "w1" }, "took": { "windows": 2 } })
}

/// Whether the agent would answer, as the gateway tells it.
async fn standing(State(screen): State<Arc<Screen>>) -> axum::response::Response {
  let Some(code) = screen.refused else {
    return axum::Json(json!({ "object": "model" })).into_response();
  };
  let error = json!({ "error": { "message": format!("the agent rests: {code}."), "code": code } });

  (StatusCode::CONFLICT, axum::Json(error)).into_response()
}

async fn completions(
  State(screen): State<Arc<Screen>>,
  headers: HeaderMap,
  body: axum::Json<Value>,
) -> impl IntoResponse {
  let key = headers.get("authorization").and_then(|value| value.to_str().ok()).unwrap_or_default();
  let number = {
    let mut asked = screen.asked.lock().unwrap();
    asked.push((key.to_owned(), body.0));
    asked.len()
  };

  if let Some(slow) = screen.slow {
    return said(&[slow_answer(&screen, slow, number).await]);
  }

  if let Some(always) = screen.always {
    return said(&[screen.first.filter(|_| number == 1).unwrap_or(always)]);
  }

  let pieces: &[&str] = match number {
    1 if screen.two => &["stroke 100,100 500,500\nstroke 500 500 900 100\n"],
    _ if screen.two => &["done"],
    1 => &["hold 100,100 ", "500,500\n"],
    2 => &["release"],
    _ => &["done"],
  };
  said(pieces)
}

/// The stand-in PC: a first picture, a second once the slow look is under way, and each act answered.
pub async fn watched(hub: Hub, mut socket: WebSocket, screen: Arc<Screen>) {
  let mut lines = 0;
  let send = |said: String| Message::Binary(format!("{said}\n").into_bytes().into());

  while let Some(Ok(message)) = socket.recv().await {
    let Message::Binary(bytes) = message else {
      continue;
    };
    let heard: Value = serde_json::from_slice(&bytes).unwrap();

    hub.requests.lock().unwrap().push(heard.clone());
    lines += 1;

    let said = match heard["live"].as_str() {
      _ if lines == 1 => Some(frame(1)),
      Some("act") => match screen.two && heard["id"] == 1 {
        true => Some(frame(2)),
        false => (!screen.mute).then(|| line("did", json!({ "id": heard["id"], "ms": 3 }))),
      },
      Some("end") => Some(
        json!({
          "ok": true, "did": 0, "window": { "id": "w1" }, "whole": picture(0),
          "took": { "live": { "ms": 9, "frames": 2, "actions": 2 } },
        })
        .to_string(),
      ),
      _ => None,
    };

    if let Some(said) = said {
      let _ = socket.send(send(said)).await;
    }

    // The first stroke ends only once the tool has seen the next picture, so what it sent meanwhile is read first.
    if screen.two && heard["live"] == "seen" && heard["frame"] == 2 {
      let _ = socket.send(send(line("did", json!({ "id": 1, "ms": 3 })))).await;
    }

    if screen.slow.is_none() && heard["action"]["hold"] == true {
      let _ = socket.send(send(frame(2))).await;
    }
  }
}

/// The watching agent of the gateway at `address`, under its key of `home` where `keyed`.
fn watcher(home: &std::path::Path, address: &str, keyed: bool) -> Watcher {
  if keyed {
    Model::key(home);
  }

  let mut watcher = Watcher::screen(address, home);
  let long = Duration::from_secs(10);

  watcher.pace = Pace {
    gap: Duration::from_millis(20),
    idle: long,
    stale: long,
    late: long,
    seen: long,
    settle: Duration::from_millis(20),
    last: long,
  };
  watcher
}

async fn model(screen: Arc<Screen>) -> String {
  let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
  let address = format!("http://{}", listener.local_addr().unwrap());
  let app = Router::new()
    .route("/v1/chat/completions", post(completions))
    .route("/v1/models/{name}", get(standing))
    .with_state(screen);

  tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

  address
}

fn asked() -> Value {
  json!({
    "node": "pc-four",
    "actions": [{ "kind": "view" }],
    "live": { "goal": "Draw a line to the circle." },
  })
}

#[tokio::test]
async fn a_goal_is_worked_in_one_conversation_while_the_standing_watching_waits() {
  let screen = Arc::new(Screen::default());
  let home = tempfile::tempdir().unwrap();
  let address = model(screen.clone()).await;
  let mut stage = Stage::new(Stream::Watching(screen.clone())).await;

  stage.ground.watcher = Ok(watcher(home.path(), &address, true));
  stage.hub.first.lock().unwrap().push_back(answering(first_answer()));

  let answered = stage.call("pc-agent", "chat", asked()).await;

  assert!(!answered.is_error, "{}", answered.text());

  let requests = stage.hub.requests.lock().unwrap().clone();

  assert_eq!(requests[1]["actions"], json!([]));
  assert_eq!(requests[1]["live"], json!({ "width": 1280 }));

  let acts: Vec<&Value> = requests.iter().filter(|line| line["live"] == "act").collect();
  let kinds: Vec<&Value> = acts.iter().map(|act| &act["action"]["kind"]).collect();

  assert_eq!(kinds, ["stroke", "release"], "{requests:?}");
  assert_eq!(acts[0]["action"]["points"], json!([{ "x": 10, "y": 10 }, { "x": 50, "y": 50 }]));

  {
    let looked = screen.asked.lock().unwrap();

    assert!(looked.iter().all(|(key, _)| key == "Bearer gateway-key"));
    // The model and whether it thinks are the agent's settings.
    assert_eq!(
      (&looked[0].1["model"], &looked[0].1["chat_template_kwargs"]),
      (&json!(MODEL), &Value::Null)
    );

    let said = answered.structured.unwrap();

    assert_eq!((&said["did"], &said["took"]["live"]["actions"]), (&json!(1), &json!(2)), "{said}");
    assert!(said["took"]["live"]["looks"].as_u64().unwrap() >= 4, "{said}");
    assert!(said["notes"].to_string().contains("Watching ended: done"), "{said}");

    // Each look adds to the one before: the instruction, the goal among it, and every turn stand as they were.
    let first = looked[0].1["messages"].as_array().unwrap();
    let second = looked[1].1["messages"].as_array().unwrap();

    assert!(first[0]["content"].as_str().unwrap().contains("Draw a line to the circle."));
    assert_eq!(second[..first.len()], first[..]);
  }

  until("the pause let go", || stage.world.watchings.asked().contains(&"resume".to_owned())).await;
  assert_eq!(
    stage.world.watchings.asked(),
    ["pause pc-four pc-agent", "resume", "open pc-four pc-agent"]
  );
}

#[tokio::test]
async fn the_second_stroke_of_one_answer_is_sent_once_the_first_is_drawn() {
  let screen = Arc::new(Screen {
    two: true,
    ..Screen::default()
  });
  let home = tempfile::tempdir().unwrap();
  let address = model(screen.clone()).await;
  let mut stage = Stage::new(Stream::Watching(screen.clone())).await;

  stage.ground.watcher = Ok(watcher(home.path(), &address, true));
  stage.hub.first.lock().unwrap().push_back(answering(first_answer()));

  let answered = stage.call("pc-agent", "chat", asked()).await;
  let requests = stage.hub.requests.lock().unwrap();
  let order: Vec<String> = requests
    .iter()
    .filter(|line| line["live"] == "act" || line["live"] == "seen" && line["frame"] == 2)
    .map(|line| line["live"].as_str().unwrap().to_owned())
    .collect();

  assert!(!answered.is_error, "{}", answered.text());
  assert_eq!(order[..3], ["act", "seen", "act"], "{requests:?}");
}

#[tokio::test]
async fn a_screen_that_cannot_be_watched_leaves_the_actions_sent_once_and_answered_as_before() {
  // The first line a PC that cannot go on answers the kept call with.
  let old_engine = answering(first_answer());
  let old_agent = Stream::Answering(vec![format!("{}\n", frame(1))]);

  for (name, keyed, refused, live, reason) in [
    ("no key", false, None, None, "not set up"),
    ("switched off", true, Some("function-off"), None, "the agent rests: function-off."),
    ("resting", true, Some("no-road"), None, "the agent rests: no-road."),
    ("old engine", true, None, Some(old_engine), "was not watched"),
    ("old agent", true, None, Some(old_agent), "was not watched"),
  ] {
    let screen = Arc::new(Screen {
      refused,
      ..Screen::default()
    });
    let home = tempfile::tempdir().unwrap();
    let address = model(screen.clone()).await;
    let calls = if live.is_some() { 2 } else { 1 };
    let mut stage = Stage::new(live.unwrap_or_else(|| answering(first_answer()))).await;

    stage.ground.watcher = Ok(watcher(home.path(), &address, keyed));
    stage.hub.first.lock().unwrap().push_back(answering(first_answer()));

    let answered = stage.call("pc-agent", "chat", asked()).await;
    let said = answered.structured.clone().unwrap();
    let requests = stage.hub.requests.lock().unwrap();
    let acting = requests.iter().filter(|line| line["actions"] == json!([{ "kind": "view" }])).count();

    assert!(!answered.is_error, "{name}: {}", answered.text());
    assert_eq!((acting, requests.len()), (1, calls), "{name}: {requests:?}");
    assert_eq!(said["did"], 1, "{name}: {said}");
    assert!(said["notes"].to_string().contains(reason), "{name}: {said}");

    if !keyed || refused.is_some() {
      assert!(screen.asked.lock().unwrap().is_empty(), "{name}");
    }
  }
}

/// Watches with a model that answers `always` to every look: the kinds of what the PC was told to do, and the
/// answer's notes.
async fn answered_always(
  first: Option<&'static str>,
  always: &'static str,
  mute: bool,
) -> (Vec<String>, String) {
  let screen = Arc::new(Screen {
    first,
    always: Some(always),
    mute,
    ..Screen::default()
  });
  let home = tempfile::tempdir().unwrap();
  let address = model(screen.clone()).await;
  let mut stage = Stage::new(Stream::Watching(screen)).await;
  let mut watcher = watcher(home.path(), &address, true);

  watcher.pace.idle = Duration::from_millis(30);
  watcher.pace.last = Duration::from_secs(1);
  stage.ground.watcher = Ok(watcher);
  stage.hub.first.lock().unwrap().push_back(answering(first_answer()));

  let answered = tokio::time::timeout(PATIENCE, stage.call("pc-agent", "chat", asked())).await.unwrap();

  told(&stage, answered)
}

#[tokio::test]
async fn a_goal_that_orders_nothing_or_too_much_goes_back_to_the_caller() {
  let (sent, notes) = answered_always(None, "wait", false).await;

  assert!(
    sent.is_empty() && notes.contains("20 looks running ordered nothing"),
    "{sent:?} {notes}"
  );

  let (sent, notes) = answered_always(None, "click 10 10", false).await;

  assert_eq!(sent.len(), 8, "{notes}");
  assert!(notes.contains("not reached in 8 orders"), "{notes}");

  // A PC that says nothing of what came of an order holds neither end back.
  for (first, always) in [(None, "click 10 10"), (Some("click 10 10"), "done")] {
    let (_, notes) = answered_always(first, always, true).await;

    assert!(notes.contains("20 looks running ordered nothing"), "{always}: {notes}");
  }
}

/// Watches with a `slow` model, an answer older than 500 ms being late: what was sent to the PC to act on, and the
/// answer's notes.
async fn watched_slowly(slow: Slow, late: Duration) -> (Vec<String>, String) {
  let screen = Arc::new(Screen {
    slow: Some(slow),
    ..Screen::default()
  });
  let home = tempfile::tempdir().unwrap();
  let address = model(screen.clone()).await;
  let mut stage = Stage::new(Stream::Watching(screen)).await;
  let mut watcher = watcher(home.path(), &address, true);

  watcher.pace.idle = Duration::from_millis(50);
  watcher.pace.stale = Duration::from_millis(500);
  watcher.pace.late = late;
  stage.ground.watcher = Ok(watcher);
  stage.hub.first.lock().unwrap().push_back(answering(first_answer()));

  let answered = stage.call("pc-agent", "chat", asked()).await;

  told(&stage, answered)
}

/// The kinds of what the PC was told to do, and the answer's notes.
fn told(stage: &Stage, answered: Answer) -> (Vec<String>, String) {
  assert!(!answered.is_error, "{}", answered.text());

  let sent = stage
    .hub
    .requests
    .lock()
    .unwrap()
    .iter()
    .filter_map(|line| match line["live"].as_str()? {
      "act" => line["action"]["kind"].as_str().map(str::to_owned),
      "stop" => Some("stop".to_owned()),
      _ => None,
    })
    .collect();

  (sent, answered.structured.unwrap()["notes"].to_string())
}

#[tokio::test]
async fn late_answers_move_nothing_let_the_button_go_and_end_the_watching() {
  // With the shorter bound the third late answer is still to come: the late ones before it did not start it again.
  for (late, reason) in [(10_000, "too late to steer by 3 times running"), (1_200, "no answer in time")] {
    let slow = Slow::AfterFirst(Duration::from_millis(800));
    let (sent, notes) = watched_slowly(slow, Duration::from_millis(late)).await;

    assert_eq!(sent, ["stroke", "stop"], "{notes}");
    assert!(notes.contains(reason) && notes.contains("hold 100,100 500,500"), "{notes}");
  }
}

#[tokio::test]
async fn one_late_answer_between_timely_ones_does_not_end_the_watching() {
  let (sent, notes) = watched_slowly(Slow::Once(Duration::from_millis(800)), Duration::from_secs(10)).await;

  assert_eq!(sent, ["stroke", "stop"], "{notes}");
  assert!(notes.contains("Watching ended: done"), "{notes}");
}

#[tokio::test]
async fn a_model_that_stays_silent_ends_the_watching() {
  let (sent, notes) = watched_slowly(Slow::Never, Duration::from_millis(600)).await;

  assert!(sent.is_empty(), "{sent:?}");
  assert!(notes.contains("was not watched") && notes.contains("no answer in time"), "{notes}");
}

/// How often each task of the measurement runs, and the longest one run watches.
const RUNS: usize = 5;
pub const RUN_SECONDS: u64 = 60;

fn median(mut values: Vec<u64>) -> u64 {
  values.sort_unstable();
  values.get(values.len() / 2).copied().unwrap_or_default()
}

/// The least of the four tasks' 20 runs that must pass.
const PASSED_LEAST: usize = 18;

/// The deployment's own watching agent: `BMO_PC_LIVE_KEY_FILE` names the gateway's key, `BMO_PC_LIVE_ADDRESS`
/// the gateway where it is not the machine's own and `BMO_PC_LIVE_MODEL` another model than the agent.
pub fn real_watcher() -> Watcher {
  let key_file = std::env::var_os("BMO_PC_LIVE_KEY_FILE").expect("BMO_PC_LIVE_KEY_FILE names a key file");
  let address = std::env::var("BMO_PC_LIVE_ADDRESS").unwrap_or_else(|_| ADDRESS.to_owned());
  let model = std::env::var("BMO_PC_LIVE_MODEL").unwrap_or_else(|_| MODEL.to_owned());

  Watcher::new(&address, &model, key_file.into())
}

/// The deployment's own watching model on the drawn desk. `BMO_PC_LIVE_TASKS`, `BMO_PC_LIVE_RUNS`,
/// `BMO_PC_LIVE_GAP_MS` and `BMO_PC_LIVE_DUMP` narrow the tasks and runs, change the gap between looks and keep a
/// picture of each desk; `BMO_PC_LIVE_SWAYS` puts the desk under swaying light.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "measures a real model for many minutes; run with BMO_PC_LIVE_KEY_FILE"]
async fn measure_the_watching_model_on_a_drawn_desk() {
  let wanted = std::env::var("BMO_PC_LIVE_TASKS").ok();
  let mut watcher = real_watcher();

  if let Ok(gap) = std::env::var("BMO_PC_LIVE_GAP_MS") {
    watcher.pace.gap = Duration::from_millis(gap.parse().unwrap());
  }

  let runs = std::env::var("BMO_PC_LIVE_RUNS").map_or(RUNS, |runs| runs.parse().unwrap());
  let mut summary = Vec::new();
  let mut passed_all = 0;

  for task in Task::ALL {
    if wanted.as_deref().is_some_and(|wanted| !wanted.contains(task.name())) {
      continue;
    }

    let (mut done, mut took, mut looks) = (0, Vec::new(), Vec::new());

    for number in 1..=runs {
      let run = Arc::new(Measured {
        task,
        number,
        sways: std::env::var_os("BMO_PC_LIVE_SWAYS").is_some(),
        outcome: Mutex::default(),
        dump: std::env::var_os("BMO_PC_LIVE_DUMP").map(Into::into),
      });
      let mut stage = Stage::new(Stream::Measured(run.clone())).await;

      stage.ground.watcher = Ok(watcher.clone());
      stage.hub.first.lock().unwrap().push_back(answering(first_answer()));

      let arguments = json!({
        "node": "pc-four",
        "actions": [{ "kind": "view" }],
        "live": { "goal": task.goal() },
      });
      let said = stage.call("pc-agent", "chat", arguments).await.structured.unwrap_or_default();
      let passed = desk::drawn(task, &run.outcome.lock().unwrap());
      let live = &said["took"]["live"];
      // A run the model never looked at is the harness's failure, not the model's.
      let looked = live["looks"].as_u64().is_some_and(|looks| looks > 0);

      println!(
        "run {} {number}: {} ms={} lookMs={} looks={} actions={} notes={}",
        task.name(),
        match (looked, passed) {
          (false, _) => "unwatched",
          (true, true) => "passed",
          (true, false) => "failed",
        },
        live["ms"],
        live["lookMs"],
        live["looks"],
        live["actions"],
        said["notes"],
      );

      if passed {
        done += 1;
        took.extend(live["ms"].as_u64());
      }

      looks.extend(live["lookMs"].as_u64());
    }

    passed_all += done;
    summary.push(format!(
      "summary {}: {done}/{runs} passed, median {} ms of the passed, median look {} ms",
      task.name(),
      if took.is_empty() { "none".to_owned() } else { median(took).to_string() },
      median(looks),
    ));
  }

  println!("{}", summary.join("\n"));

  if wanted.is_none() && runs == RUNS {
    assert!(passed_all >= PASSED_LEAST, "{passed_all} of {} runs passed", RUNS * Task::ALL.len());
  }
}
