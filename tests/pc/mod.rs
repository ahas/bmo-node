//! The hosted tool `pc` (docs/tools.md): who reaches a PC, who the PC is told is calling, and the one request
//! carried over the hub's byte stream, against the stand-ins `node_exec` uses and a hub's `GET /connect`.

mod desk;
mod engine;
mod live;
mod news;
mod sight;
pub mod standing;

use std::collections::VecDeque;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use axum::Router;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use bmo_app_attach::Account;
use bmo_node_client::nodes::LoginShell;
use futures_util::{SinkExt, StreamExt};
use node_exec_tool::receiver::Receiver;
use pc_tool::look::Eye;
use pc_tool::road::Road;
use pc_tool::{Answer, ENTRY, Ground, Handed, answer};
use serde_json::{Value, json};
use watching::PORT;
use watching::watcher::Watcher;

use crate::node_exec::{HUB_TOKEN, World, hub_target, registration, stood};
use crate::support::ssh::PATIENCE;

/// How the stand-in hub takes a stream.
#[derive(Clone)]
enum Stream {
  /// Refused before it opens, with this status and code.
  Refused(u16, &'static str),
  /// Opened; the request's line read, then these pieces sent, the stream closed after the last.
  Answering(Vec<String>),
  /// Opened and kept: a live line for every line read, and the last one for `end`.
  Talking,
  /// Opened and kept as a watched screen is.
  Watching(Arc<live::Screen>),
  /// Opened and kept as the drawn desk of a measurement.
  Measured(Arc<desk::Measured>),
}

#[derive(Clone)]
struct Hub {
  stream: Arc<Mutex<Stream>>,
  /// Streams taken once each before `stream` is.
  first: Arc<Mutex<VecDeque<Stream>>>,
  engine: engine::Held,
  /// The agent, port and bearer of every stream asked for, and the request each carried.
  asked: Arc<Mutex<Vec<(String, String, String)>>>,
  requests: Arc<Mutex<Vec<Value>>>,
}

async fn connect(
  State(hub): State<Hub>,
  Query(query): Query<std::collections::HashMap<String, String>>,
  headers: HeaderMap,
  upgrade: WebSocketUpgrade,
) -> Response {
  let bearer = headers.get("authorization").and_then(|value| value.to_str().ok()).unwrap_or_default();

  hub
    .asked
    .lock()
    .unwrap()
    .push((query["agent"].clone(), query["port"].clone(), bearer.to_owned()));

  let first = hub.first.lock().unwrap().pop_front();
  let stream = first.unwrap_or_else(|| hub.stream.lock().unwrap().clone());

  match stream {
    Stream::Refused(status, code) => (
      StatusCode::from_u16(status).unwrap(),
      axum::Json(json!({ "code": code, "error": "refused" })),
    )
      .into_response(),
    Stream::Answering(pieces) => upgrade.on_upgrade(move |socket| carry(hub, socket, pieces)),
    Stream::Talking => upgrade.on_upgrade(move |socket| converse(hub, socket)),
    Stream::Watching(screen) => upgrade.on_upgrade(move |socket| live::watched(hub, socket, screen)),
    Stream::Measured(run) => upgrade.on_upgrade(move |socket| desk::served(socket, run)),
  }
}

async fn converse(hub: Hub, mut socket: WebSocket) {
  let mut heard = 0;

  while let Some(Ok(message)) = socket.recv().await {
    let Message::Binary(bytes) = message else {
      continue;
    };
    let line: Value = serde_json::from_slice(&bytes).unwrap();
    let over = line["live"] == "end";

    hub.requests.lock().unwrap().push(line);
    heard += 1;

    let said = if over {
      "{\"ok\":true}\n".to_owned()
    } else {
      format!("{{\"live\":\"did\",\"id\":{heard}}}\n")
    };

    if socket.send(Message::Binary(said.into_bytes().into())).await.is_err() || over {
      break;
    }
  }
}

/// The receiver's messages: 70 the person's own under their sender, 71 an agent's under that number, 72 another
/// person's, each sent a second ago.
async fn said(Path((_, message)): Path<(i64, i64)>) -> Response {
  let sent = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() - 1000;
  let (sender, agent) = match message {
    70 => (44, None),
    71 => (44, Some("pc-agent")),
    _ => (45, None),
  };

  axum::Json(json!({ "senderId": sender, "agentName": agent, "sentAt": sent })).into_response()
}

/// Carries the stream as the hub does: it is over once either side ends, the caller's closing among them.
async fn carry(hub: Hub, socket: WebSocket, pieces: Vec<String>) {
  let (mut sink, mut source) = socket.split();
  let (line, heard) = tokio::sync::oneshot::channel();
  let upstream = async move {
    let mut request = Vec::new();
    let mut line = Some(line);

    while let Some(Ok(message)) = source.next().await {
      match message {
        Message::Binary(bytes) => request.extend_from_slice(&bytes),
        Message::Close(_) => break,
        _ => continue,
      }

      if request.ends_with(b"\n")
        && let Some(line) = line.take()
      {
        let _ = line.send(request.clone());
      }
    }
  };
  let downstream = async {
    let Ok(request) = heard.await else {
      return;
    };

    hub.requests.lock().unwrap().push(serde_json::from_slice(&request).unwrap());

    for piece in pieces {
      tokio::task::yield_now().await;

      if sink.send(Message::Binary(piece.into_bytes().into())).await.is_err() {
        return;
      }
    }

    let _ = sink.close().await;
  };

  tokio::select! {
    () = upstream => (),
    () = downstream => (),
  }
}

/// The node `pc-four` of account 4 behind the stand-in hub, the supervisor `pc-agent` of that account and the
/// supervisor `other` of account 9.
struct Stage {
  world: World,
  hub: Hub,
  /// The stand-in hub's address.
  url: String,
  ground: Ground,
  vision: sight::Vision,
  served: tokio::task::JoinHandle<()>,
  _stood: crate::node_exec::Stood,
}

impl Drop for Stage {
  fn drop(&mut self) {
    self.served.abort();
  }
}

impl Stage {
  async fn new(stream: Stream) -> Self {
    let hub = Hub {
      stream: Arc::new(Mutex::new(stream)),
      first: Arc::default(),
      engine: engine::Held::default(),
      asked: Arc::default(),
      requests: Arc::default(),
    };
    let listener = tokio::net::TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let app = Router::new()
      .route("/connect", get(connect))
      .route("/rooms/{room}/messages/{message}", get(said))
      .with_state(hub.clone())
      .merge(engine::routes(hub.engine.clone()));
    let served = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let mut stood = stood().await;
    let world = stood.world.clone();
    let target = hub_target("pc-four", &url, "agent_w", LoginShell::Powershell);

    world.targets.lock().unwrap().insert("pc-four".into(), target);
    world
      .supervisors
      .lock()
      .unwrap()
      .extend([("pc-agent".into(), json!(4)), ("other".into(), json!(9))]);
    world
      .person_nodes
      .lock()
      .unwrap()
      .push(json!({ "ownerAccount": "4", "node": "pc-four", "setAt": 1 }));

    let vision = sight::Vision::up().await;
    let eye = Eye::new(Account::new(&vision.url, "web-token", "node-key"), "node-key");
    let ground = Ground {
      eye: Ok(eye),
      receiver: Ok(Receiver::new(&url, "receiver-token")),
      // A machine with no gateway key, which watches nothing.
      watcher: Ok(Watcher::screen("http://127.0.0.1:1", std::path::Path::new("no-data-root"))),
      nodes: std::mem::replace(&mut stood.ground.nodes, Err(String::new())),
      agency: std::mem::replace(&mut stood.ground.agency, Err(String::new())),
      owners: std::mem::replace(&mut stood.ground.owners, Err(String::new())),
      machine: stood.ground.machine.clone(),
    };

    Self {
      world,
      hub,
      url,
      ground,
      vision,
      served,
      _stood: stood,
    }
  }

  async fn call(&self, holder: &str, line: &str, arguments: Value) -> Answer {
    self
      .handed(json!({ "holderName": holder, "labels": { "line": line } }), arguments)
      .await
  }

  /// A call under the session record `session`.
  async fn handed(&self, session: Value, arguments: Value) -> Answer {
    let session = serde_json::from_value(session).unwrap();

    answer(
      &Handed {
        entry: ENTRY.into(),
        arguments,
        session,
      },
      &self.ground,
    )
    .await
  }

  /// A look at the PC by the supervisor who owns it.
  async fn look(&self) -> Answer {
    self
      .call("pc-agent", "chat", json!({ "node": "pc-four", "actions": [{ "kind": "view" }] }))
      .await
  }
}

fn answering(answer: Value) -> Stream {
  Stream::Answering(vec![format!("{answer}\n")])
}

#[test]
fn the_put_allows_every_capability_the_manifest_asks_for() {
  registration::every_capability_is_allowed("pc");
}

#[test]
fn the_bundle_form_shows_every_argument_of_the_entry() {
  registration::the_form_shows_every_argument("pc");
}

#[tokio::test]
async fn an_account_that_does_not_own_the_pc_is_refused_before_the_hub_is_asked() {
  let stage = Stage::new(answering(json!({ "ok": true }))).await;
  let refused = stage
    .call("other", "chat", json!({ "node": "pc-four", "actions": [{ "kind": "view" }] }))
    .await;

  assert!(refused.is_error);
  assert!(refused.text().starts_with("The node pc-four is not account 9's:"), "{}", refused.text());
  assert!(stage.hub.asked.lock().unwrap().is_empty());
}

#[tokio::test]
async fn an_answer_in_many_pieces_is_read_whole_and_hands_its_pictures_to_a_caller_that_reads_them() {
  let answer = json!({
    "ok": true,
    "did": 1,
    "whole": "cGljdHVyZQ==",
    "changes": [{ "rect": [0, 0, 4, 4], "before": "YQ==", "after": "Yg==" }],
  });
  let line = format!("{answer}\n");
  let (head, tail) = line.split_at(10);
  let stage = Stage::new(Stream::Answering(vec![head.to_owned(), tail.to_owned()])).await;
  let session = json!({ "holderName": "pc-agent", "labels": { "line": "chat", "reads": ["image"] } });
  let answered = stage
    .handed(session, json!({ "node": "pc-four", "actions": [{ "kind": "view" }] }))
    .await;

  assert!(!answered.is_error, "{}", answered.text());

  let pictures: Vec<&Value> = answered
    .content
    .iter()
    .filter(|piece| piece["type"] == "image")
    .map(|piece| &piece["data"])
    .collect();

  assert_eq!(pictures, [&json!("cGljdHVyZQ=="), &json!("YQ=="), &json!("Yg==")]);
  assert!(stage.vision.taken().uploads.is_empty());
  let mut structured = answered.structured.clone().unwrap();

  structured.as_object_mut().unwrap().remove("took");
  assert_eq!(structured, json!({ "ok": true, "did": 1, "changes": [{ "rect": [0, 0, 4, 4] }] }));
  assert_eq!(
    *stage.hub.asked.lock().unwrap(),
    [("agent_w".to_owned(), PORT.to_string(), format!("Bearer {HUB_TOKEN}"))]
  );
  assert_eq!(
    *stage.hub.requests.lock().unwrap(),
    [json!({
      "version": 1,
      "controller": { "key": "pc-agent", "label": "The pc-agent", "role": "supervisor" },
      "actions": [{ "kind": "view" }],
      "waitMs": 30000,
    })]
  );
}

#[tokio::test]
async fn a_kept_call_over_a_hub_takes_lines_to_the_pc_and_brings_its_lines_back_in_order() {
  let stage = Stage::new(Stream::Talking).await;
  let target = stage.world.targets.lock().unwrap()["pc-four"].clone();
  let road = Road::of("pc-four", target).unwrap();
  let nodes = stage.ground.nodes.as_ref().unwrap();
  let mut talk = road.open(&stage.ground.machine, nodes, "pc-four", r#"{"version":1}"#).await.unwrap();

  talk.say(json!({ "live": "seen" }).to_string());
  talk.say(json!({ "live": "end" }).to_string());

  for line in [r#"{"live":"did","id":1}"#, r#"{"live":"did","id":2}"#, r#"{"ok":true}"#] {
    let heard = tokio::time::timeout(PATIENCE, talk.hear()).await.expect("a line");

    assert_eq!(heard, Ok(line.to_owned()));
  }

  assert_eq!(
    *stage.hub.requests.lock().unwrap(),
    [json!({ "version": 1 }), json!({ "live": "seen" }), json!({ "live": "end" })]
  );
}

#[tokio::test]
async fn the_pcs_milliseconds_stand_beside_the_tools_own() {
  let stage = Stage::new(answering(json!({ "ok": true, "took": { "windows": 7 } }))).await;
  let said = stage.look().await.structured.unwrap();

  assert_eq!(said["took"]["windows"], 7);
  assert!(said["took"]["before"].is_u64() && said["took"]["pc"].is_u64(), "{said}");
  assert!(said["took"].get("sight").is_none(), "{said}");
}

#[tokio::test]
async fn an_app_that_is_old_a_pc_that_is_off_and_a_stream_with_no_answer_are_told_apart() {
  let stage = Stage::new(Stream::Refused(403, "port-not-offered")).await;
  let old = stage.look().await.text();

  *stage.hub.stream.lock().unwrap() = Stream::Refused(404, "unknown-agent");

  let off = stage.look().await.text();

  *stage.hub.stream.lock().unwrap() = Stream::Answering(Vec::new());

  let cut = stage.look().await.text();

  assert!(old.contains("older version"), "{old}");
  assert!(off.contains("is off or its desktop app is closed"), "{off}");
  assert!(cut.contains("Whether any action ran is not known"), "{cut}");
  assert!([old, off, cut].iter().all(|said| !said.contains(HUB_TOKEN)));
}

#[tokio::test]
async fn a_job_is_one_controller_across_its_checkouts_named_by_its_orderer_and_item() {
  let stage = Stage::new(answering(json!({ "ok": true }))).await;

  for checkout in ["pc-w1", "pc-w2"] {
    stage.world.supervisors.lock().unwrap().insert(checkout.into(), json!(4));
    stage.world.jobs.lock().unwrap().push(json!({
      "workerName": checkout, "state": "running", "itemId": 12, "holderName": "seat-01", "orderedBy": "pc-agent",
    }));

    let answered = stage
      .call(checkout, "worker", json!({ "node": "pc-four", "actions": [{ "kind": "view" }] }))
      .await;

    assert!(!answered.is_error, "{}", answered.text());
  }

  let controller = json!({ "key": "item:12", "label": "The pc-agent · Job#12", "role": "worker" });

  assert!(
    stage
      .hub
      .requests
      .lock()
      .unwrap()
      .iter()
      .all(|request| request["controller"] == controller)
  );
}

#[tokio::test]
async fn a_caller_that_cannot_be_named_and_a_name_the_call_gives_itself_are_refused() {
  let stage = Stage::new(answering(json!({ "ok": true }))).await;

  stage.world.supervisors.lock().unwrap().insert("idle-w1".into(), json!(4));

  let jobless = stage
    .call("idle-w1", "worker", json!({ "node": "pc-four", "actions": [{ "kind": "view" }] }))
    .await;
  let claimed = stage
    .call(
      "pc-agent",
      "chat",
      json!({ "node": "pc-four", "actions": [{ "kind": "view" }], "controller": { "key": "other" } }),
    )
    .await;

  assert!(jobless.is_error && jobless.text().starts_with("Who is calling could not be read"));
  assert!(claimed.is_error && claimed.text().starts_with("the arguments are not the shape"));
  assert!(stage.hub.asked.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_yes_from_a_room_reaches_the_pc_only_as_the_persons_own_message_carried_by_a_supervisor() {
  let stage = Stage::new(answering(json!({ "ok": true }))).await;

  stage.world.senders.lock().unwrap().insert("4".into(), vec![44]);
  stage.world.supervisors.lock().unwrap().insert("pc-w1".into(), json!(4));
  stage
    .world
    .jobs
    .lock()
    .unwrap()
    .push(json!({ "workerName": "pc-w1", "state": "running", "itemId": 12 }));

  let approve = |message: i64, agoed: bool| {
    let mut action = json!({ "kind": "approve", "check": "check-1", "room": 9, "message": message });

    if agoed {
      action["agoMs"] = json!(0);
    }

    json!({ "node": "pc-four", "actions": [action] })
  };

  for (holder, line, arguments) in [
    ("pc-w1", "worker", approve(70, false)),
    ("pc-agent", "chat", approve(71, false)),
    ("pc-agent", "chat", approve(72, false)),
    ("pc-agent", "chat", approve(70, true)),
  ] {
    let refused = stage.call(holder, line, arguments.clone()).await;

    assert!(refused.is_error, "{arguments}: {}", refused.text());
  }

  assert!(stage.hub.requests.lock().unwrap().is_empty());

  let answered = stage.call("pc-agent", "chat", approve(70, false)).await;

  assert!(!answered.is_error, "{}", answered.text());

  let sent = stage.hub.requests.lock().unwrap()[0]["actions"][0].clone();

  assert_eq!((&sent["check"], &sent["message"]), (&json!("check-1"), &json!("9/70")));
  assert!(sent["agoMs"].as_u64().unwrap() >= 1000, "{sent}");
}
