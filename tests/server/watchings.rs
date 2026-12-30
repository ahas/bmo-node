//! The watchings of PCs (docs/api.md, 「Watchings」) over a stand-in hub, its agent a stand-in PC that sends one
//! picture as it is asked to watch, and a stand-in of the watching model.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::extract::State;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::response::Response;
use axum::routing::get;
use bmo_node_client::NodeClient;
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
use tokio_util::sync::CancellationToken;
use watching::screen::Timing;
use watching::watcher::KEY_FILE;

use super::support::{Stand, Stood, TOKEN, stand_with_hub_node};
use crate::support::watch::{Model, frame, until};

const PC: &str = "pc-four";
const CONTROLLER: &str = "item:3";

/// The lines the stand-in PC heard, and how many of its calls were closed.
#[derive(Clone, Default)]
struct Pc {
  heard: Arc<Mutex<Vec<Value>>>,
  calls: Arc<Mutex<usize>>,
  /// Sends a further picture on the open call.
  screen: Arc<Mutex<Option<UnboundedSender<String>>>>,
}

impl Pc {
  fn heard(&self, live: &str) -> bool {
    self.heard.lock().unwrap().iter().any(|line| line["live"] == live)
  }

  fn calls(&self) -> usize {
    *self.calls.lock().unwrap()
  }
}

async fn connect(State(pc): State<Pc>, upgrade: WebSocketUpgrade) -> Response {
  upgrade.on_upgrade(move |socket| answer(pc, socket))
}

async fn answer(pc: Pc, mut socket: WebSocket) {
  *pc.calls.lock().unwrap() += 1;

  let mut first = true;
  let (screen, mut pictures) = unbounded_channel();
  let send = |said: String| Message::Binary(format!("{said}\n").into_bytes().into());

  *pc.screen.lock().unwrap() = Some(screen);

  loop {
    let message = tokio::select! {
      message = socket.recv() => message,
      Some(picture) = pictures.recv() => {
        let _ = socket.send(send(picture)).await;
        continue;
      }
    };
    let Some(Ok(message)) = message else {
      return;
    };
    let Message::Binary(bytes) = message else {
      continue;
    };
    let heard: Value = serde_json::from_slice(&bytes).unwrap();
    let ends = heard["live"] == "end";

    pc.heard.lock().unwrap().push(heard);

    let said = match () {
      () if ends => r#"{"ok":true}"#.to_owned(),
      () if std::mem::take(&mut first) => frame(1),
      () => continue,
    };
    let _ = socket.send(send(said)).await;
  }
}

struct Stage {
  stood: Stood,
  pc: Pc,
  model: Model,
  _keys: tempfile::TempDir,
}

async fn stage(timing: Timing) -> Stage {
  let pc = Pc::default();
  let model = Model::default();
  let hub = Router::new().route("/connect", get(connect)).with_state(pc.clone());
  let stand = Stand {
    watching: timing,
    gateway: Some(model.serve().await),
    ..Stand::default()
  };
  let (stood, keys) =
    stand_with_hub_node(stand, hub, Arc::default(), [("one", "t1"), ("two", "t2")], PC).await;
  Model::key(&stood.service.data_root);

  Stage {
    stood,
    pc,
    model,
    _keys: keys,
  }
}

fn timing() -> Timing {
  Timing {
    seen: Duration::from_millis(50),
    look: Duration::from_secs(10),
    pause: Duration::from_millis(10),
    light: Duration::from_secs(600),
    lapse: Duration::from_secs(600),
    hold: Duration::from_millis(100),
    last: Duration::from_secs(1),
  }
}

fn asked() -> Value {
  json!({ "controller": { "key": CONTROLLER, "label": "Job#3", "role": "worker" } })
}

impl Stage {
  async fn open(&self) -> Value {
    let path = format!("/nodes/{PC}/watchings");

    self.stood.answered(Method::POST, &path, Some(asked()), StatusCode::OK).await
  }

  async fn news(&self, next: bool) -> Value {
    self.stood.get(&format!("/nodes/{PC}/watchings/{CONTROLLER}/news?next={next}")).await
  }

  /// The first news with words in it, taken at once.
  async fn told(&self) -> Value {
    tokio::time::timeout(crate::support::ssh::PATIENCE, async {
      loop {
        let news = self.news(false).await;

        if !news["text"].is_null() {
          return news;
        }

        tokio::time::sleep(Duration::from_millis(5)).await;
      }
    })
    .await
    .expect("news came")
  }

  async fn watched_on(&self) -> Value {
    self.stood.get(&format!("/watchings?controller={CONTROLLER}")).await["items"].clone()
  }
}

#[tokio::test]
async fn a_watching_opens_once_tells_its_news_once_and_closes_with_the_pc_told() {
  let stage = stage(timing()).await;
  stage.model.lay("a sign that says open");

  assert_eq!(stage.open().await, json!({ "watching": true }));
  assert_eq!(stage.open().await, json!({ "watching": true }));

  let news = stage.told().await;
  let text = news["text"].as_str().unwrap();

  assert!(text.starts_with("PC: ") && text.contains("Now: a sign that says open"), "{text}");
  assert_eq!(
    (
      &news["watching"],
      &news["figures"]["waitedMs"],
      &news["figures"]["beside"],
      &news["figures"]["cachedTokens"]
    ),
    (&json!(true), &json!(12), &json!(3), &json!(900))
  );
  assert!(news["figures"]["answerMs"].is_u64(), "{news}");
  assert_eq!(stage.news(false).await["text"], Value::Null);
  assert_eq!(stage.watched_on().await, json!([{ "node": PC }]));

  {
    let asked = stage.model.asked.lock().unwrap();

    assert_eq!(asked[0].0["authorization"], "Bearer gateway-key");
    assert_eq!(asked[0].0["x-bmo-watch"], "1");
  }

  let request = stage.pc.heard.lock().unwrap()[0].clone();

  assert_eq!(request["live"], json!({ "width": 1280, "picturesOnly": true }));
  assert_eq!(request["actions"], json!([]));

  let closed = stage
    .stood
    .answered(Method::DELETE, &format!("/nodes/{PC}/watchings/{CONTROLLER}"), None, StatusCode::OK)
    .await;

  assert_eq!(closed["watching"], false);
  until("the PC was told the end", || stage.pc.heard("end")).await;
  assert_eq!(stage.watched_on().await, json!([]));
  assert_eq!(stage.pc.calls(), 1);
}

#[tokio::test]
async fn an_unknown_node_and_a_machine_with_no_gateway_key_are_watched_by_nobody() {
  let stage = stage(timing()).await;

  assert_eq!(
    stage.stood.refused(Method::POST, "/nodes/none/watchings", Some(asked())).await,
    "not-found"
  );

  std::fs::remove_file(stage.stood.service.data_root.join(KEY_FILE)).unwrap();

  assert_eq!(stage.open().await, json!({ "watching": false }));
  assert_eq!(stage.pc.calls(), 0);
}

#[tokio::test]
async fn a_feature_switched_off_or_resting_opens_no_call_to_the_pc() {
  let stage = stage(timing()).await;

  stage.model.refuse("function-off");
  assert_eq!(stage.open().await, json!({ "watching": false }));

  stage.model.refuse("no-road");
  assert_eq!(stage.open().await, json!({ "watching": false, "why": "the agent rests: no-road." }));
  assert_eq!(stage.pc.calls(), 0);
}

#[tokio::test]
async fn a_standing_watching_goes_on_while_the_gateway_refuses() {
  let stage = stage(timing()).await;

  stage.model.lay("a room");
  stage.open().await;
  // The first look is answered before the refusal, which would end the watching at once.
  stage.told().await;
  stage.model.refuse("road-closed");

  assert_eq!(stage.open().await, json!({ "watching": true }));
}

#[tokio::test]
async fn a_watching_no_call_of_the_pc_tool_comes_to_ends_and_says_so() {
  let stage = stage(Timing {
    lapse: Duration::from_millis(200),
    ..timing()
  })
  .await;

  stage.open().await;
  until("the PC was told the end", || stage.pc.heard("end")).await;

  let news = stage.news(false).await;

  assert_eq!(news["watching"], false, "{news}");
  assert!(news["text"].as_str().unwrap().contains("no call of the PC tool"), "{news}");
}

#[tokio::test]
async fn the_third_wake_with_no_use_of_the_pc_ends_the_watching_and_a_use_starts_the_count_again() {
  let stage = stage(timing()).await;

  stage.model.lay("an empty room");
  stage.open().await;

  // The first wake, which the use of the PC after it counts no more.
  assert_eq!(stage.news(true).await["watching"], true);
  stage.open().await;

  for (number, watching) in [(2, true), (3, true), (4, false)] {
    // Each new picture brings one change, and so one wake.
    stage.model.lay(&format!("change {number}\nnow: room {number}"));
    stage.pc.screen.lock().unwrap().as_ref().unwrap().send(frame(number)).unwrap();

    let news = stage.news(true).await;

    assert_eq!(news["watching"], watching, "{news}");
    assert!(news["text"].as_str().unwrap().contains(&format!("change {number}")), "{news}");
  }

  until("the PC was told the end", || stage.pc.heard("end")).await;
}

#[tokio::test]
async fn a_caller_that_leaves_its_wait_loses_no_news_and_a_stop_of_the_service_releases_the_wait() {
  let stage = stage(Timing {
    hold: Duration::from_secs(600),
    ..timing()
  })
  .await;

  stage.model.lay("a kitchen");
  stage.open().await;
  until("the look was made", || stage.model.asked() == 1).await;

  let waiting = tokio::time::timeout(Duration::from_millis(100), stage.news(true)).await;

  assert!(waiting.is_err(), "{waiting:?}");
  assert!(stage.told().await["text"].as_str().unwrap().contains("a kitchen"));

  let service = stage.stood.service.clone();
  let stopping = CancellationToken::new();
  let waiting = tokio::spawn({
    let stopping = stopping.clone();

    async move {
      let at = (PC.to_owned(), CONTROLLER.to_owned());

      service.watchings.next_news(&at, &stopping).await
    }
  });

  stopping.cancel();

  let news = tokio::time::timeout(crate::support::ssh::PATIENCE, waiting).await.unwrap().unwrap();

  assert!(!news.watching);
}

#[tokio::test]
async fn a_pause_holds_the_looks_back_until_its_caller_leaves() {
  let stage = stage(timing()).await;
  let path = format!("/nodes/{PC}/watchings/{CONTROLLER}/pause");

  assert_eq!(stage.stood.refused(Method::POST, &path, None).await, "not-found");

  stage.model.lay("an empty room");
  stage.open().await;
  stage.told().await;

  let held = NodeClient::new(&stage.stood.base, TOKEN).unwrap();
  let held = held.pause_watching(PC, CONTROLLER).await.unwrap();

  stage.pc.screen.lock().unwrap().as_ref().unwrap().send(frame(2)).unwrap();
  until("the picture was taken", || {
    stage
      .pc
      .heard
      .lock()
      .unwrap()
      .iter()
      .any(|line| line["live"] == "seen" && line["frame"] == 2)
  })
  .await;
  tokio::time::sleep(Duration::from_millis(100)).await;
  assert_eq!(stage.model.asked(), 1);

  drop(held);
  until("the picture was looked at", || stage.model.asked() == 2).await;
}
