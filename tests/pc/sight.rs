//! The pictures of a PC read for a caller that reads none, against a stand-in of the account service's list of
//! attachments and of the vision unit that fills `common/looks`.

use std::net::{Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex, MutexGuard};

use axum::Router;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use bmo_app_attach::Account;
use pc_tool::Answer;
use pc_tool::look::Eye;
use serde_json::{Value, json};

use super::{Stage, Stream, answering};

/// What the stand-in of the vision unit was asked, and what it answers.
#[derive(Default)]
pub struct Taken {
  /// The bytes of every picture put up, by id from 1.
  pub uploads: Vec<Bytes>,
  pub deleted: Vec<i64>,
  pub looks: Vec<Value>,
  pub stopped: Vec<i64>,
  /// The bearer of every upload and look.
  bearers: Vec<String>,
  /// The look answered.
  answered: Value,
  /// The most uploads taken before one is refused.
  uploads_most: Option<usize>,
}

pub struct Vision {
  pub url: String,
  taken: Arc<Mutex<Taken>>,
  served: tokio::task::JoinHandle<()>,
}

impl Drop for Vision {
  fn drop(&mut self) {
    self.served.abort();
  }
}

impl Vision {
  pub async fn up() -> Self {
    let listener = tokio::net::TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let taken = Arc::new(Mutex::new(Taken::default()));
    let app = Router::new()
      .route("/attachments", get(attachments))
      .route("/uploads", post(upload))
      .route("/uploads/{id}", delete(delete_upload))
      .route("/looks", post(look))
      .route("/looks/{id}", delete(stop))
      .with_state((url.clone(), taken.clone()));
    let served = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

    Self { url, taken, served }
  }

  pub fn taken(&self) -> MutexGuard<'_, Taken> {
    self.taken.lock().unwrap()
  }

  /// Every look from now answers `look`.
  fn answers(&self, look: Value) {
    self.taken().answered = look;
  }
}

type Stood = State<(String, Arc<Mutex<Taken>>)>;

fn bearer(headers: &HeaderMap) -> String {
  headers
    .get("authorization")
    .and_then(|value| value.to_str().ok())
    .unwrap_or_default()
    .to_owned()
}

async fn attachments(State((url, _)): Stood) -> Response {
  let filler = json!({
    "service": "eye", "address": url, "name": {}, "icon": "", "fills": [{ "slot": "common/looks" }],
  });

  axum::Json(json!({ "attachments": [filler] })).into_response()
}

async fn upload(State((_, taken)): Stood, headers: HeaderMap, body: Bytes) -> Response {
  let mut taken = taken.lock().unwrap();

  taken.bearers.push(bearer(&headers));

  if taken.uploads_most.is_some_and(|most| taken.uploads.len() >= most) {
    return (StatusCode::PAYLOAD_TOO_LARGE, axum::Json(json!({ "error": "too large" }))).into_response();
  }

  taken.uploads.push(body);

  (StatusCode::CREATED, axum::Json(json!({ "id": taken.uploads.len() }))).into_response()
}

async fn delete_upload(State((_, taken)): Stood, Path(id): Path<i64>) -> StatusCode {
  taken.lock().unwrap().deleted.push(id);
  StatusCode::NO_CONTENT
}

async fn look(
  State((_, taken)): Stood,
  headers: HeaderMap,
  axum::Json(body): axum::Json<Value>,
) -> Response {
  let mut taken = taken.lock().unwrap();

  taken.bearers.push(bearer(&headers));
  taken.looks.push(body);

  (StatusCode::CREATED, axum::Json(taken.answered.clone())).into_response()
}

async fn stop(State((_, taken)): Stood, Path(id): Path<i64>) -> StatusCode {
  taken.lock().unwrap().stopped.push(id);
  StatusCode::NO_CONTENT
}

fn done(text: &str) -> Value {
  json!({
    "id": 7, "state": "done", "answer": { "text": text, "format": "text" },
    "sources": [{ "kind": "upload", "bytes": 1, "width": 800, "height": 600 }],
  })
}

/// An answer with one change, its cuts the bytes `a` and `b`.
fn changed() -> Stream {
  answering(json!({
    "ok": true,
    "did": 1,
    "changes": [{ "rect": [0, 0, 4, 4], "before": "YQ==", "after": "Yg==" }],
  }))
}

fn structured(answered: &Answer) -> Value {
  answered.structured.clone().unwrap()
}

fn holds_no_picture(answered: &Answer) -> bool {
  answered.content.iter().all(|piece| piece["type"] == "text")
    && !["YQ==", "Yg=="].iter().any(|picture| answered.text().contains(picture))
}

#[tokio::test]
async fn a_caller_that_reads_no_picture_is_told_what_changed_and_the_pictures_are_deleted() {
  let stage = Stage::new(changed()).await;

  stage.vision.answers(done("A dialog opened."));

  let answered = stage.look().await;
  let taken = stage.vision.taken();

  assert_eq!(structured(&answered)["seen"], "A dialog opened.");
  assert!(structured(&answered)["took"]["sight"].is_u64());
  assert!(holds_no_picture(&answered));
  assert_eq!(taken.uploads, ["a", "b"]);
  assert_eq!(taken.deleted, [1, 2]);
  assert!(taken.bearers.iter().all(|bearer| bearer == "Bearer node-key"));
}

#[tokio::test]
async fn a_whole_window_is_read_beside_the_changes_in_one_look() {
  let stage = Stage::new(answering(json!({
    "ok": true,
    "did": 1,
    "whole": "dw==",
    "changes": [{ "rect": [0, 0, 4, 4], "before": "YQ==", "after": "Yg==" }],
  })))
  .await;

  stage.vision.answers(done("A window with a dialog."));
  stage.look().await;

  let taken = stage.vision.taken();

  assert_eq!(taken.uploads, ["w", "a", "b"]);
  assert_eq!(taken.looks.len(), 1);
  assert_eq!(taken.looks[0]["sources"].as_array().unwrap().len(), 3);
  assert_eq!(taken.deleted, [1, 2, 3]);
}

#[tokio::test]
async fn pictures_put_up_are_deleted_however_the_reading_ends_and_the_rest_of_the_answer_stands() {
  for (look, uploads_most, stopped) in [
    (json!({ "id": 7, "state": "failed", "error": "no backend answered" }), None, vec![]),
    (json!({ "id": 7, "state": "running" }), None, vec![7]),
    (done("unreached"), Some(1), vec![]),
  ] {
    let stage = Stage::new(changed()).await;

    stage.vision.answers(look);
    stage.vision.taken().uploads_most = uploads_most;

    let answered = stage.look().await;
    let taken = stage.vision.taken();
    let said = structured(&answered);

    assert!(!answered.is_error, "{}", answered.text());
    assert_eq!(said["did"], 1);
    assert!(said.get("seen").is_none());
    assert!(said["notes"][0].as_str().unwrap().starts_with("The pictures were not read"), "{said}");
    assert_eq!(taken.deleted.len(), taken.uploads.len());
    assert!(!taken.deleted.is_empty());
    assert_eq!(taken.stopped, stopped);
  }
}

#[tokio::test]
async fn a_vision_unit_that_does_not_answer_leaves_the_rest_of_the_answer_as_it_is() {
  let mut stage = Stage::new(changed()).await;
  let gone = "http://127.0.0.1:1";

  stage.ground.eye = Ok(Eye::new(Account::new(gone, "web-token", "node-key"), "node-key"));

  let answered = stage.look().await;
  let said = structured(&answered);

  assert!(!answered.is_error, "{}", answered.text());
  assert_eq!(said["changes"], json!([{ "rect": [0, 0, 4, 4] }]));
  assert!(said["notes"][0].as_str().unwrap().starts_with("The pictures were not read"), "{said}");
  assert!(holds_no_picture(&answered));
}

#[tokio::test]
async fn a_thing_asked_for_in_a_window_with_no_controls_is_placed_in_the_picture_s_pixels() {
  let stage = Stage::new(answering(json!({ "ok": true, "did": 1, "whole": "YQ==", "controls": [] }))).await;
  let arguments =
    json!({ "node": "pc-four", "actions": [{ "kind": "view" }], "question": "the start button" });

  stage.vision.answers(done(r#"{"found": true, "x": 500, "y": 1000}"#));

  let found = stage.call("pc-agent", "chat", arguments.clone()).await;

  stage.vision.answers(done(r#"{"found": true, "x": 1200, "y": 10}"#));

  let outside = stage.call("pc-agent", "chat", arguments).await;

  assert_eq!(structured(&found)["found"], json!({ "x": 400, "y": 599 }));
  assert!(structured(&outside).get("found").is_none());
  assert_eq!(stage.hub.requests.lock().unwrap()[0]["wholeIfNoControls"], true);
  assert_eq!(stage.vision.taken().looks.len(), 2);
}
