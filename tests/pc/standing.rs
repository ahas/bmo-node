//! The watching a use of the PC keeps standing and its news (docs/tools.md, 「Watching the screen」), against a
//! stand-in of the node service's routes.

use std::collections::HashMap;
use std::convert::Infallible;
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use futures_util::{StreamExt, stream};
use node_exec_tool::caller::Owners;
use node_server::relations::Relations;
use pc_tool::{Answer, Handed, NEWS_ENTRY, answer};
use serde_json::{Value, json};

use super::{Stage, answering};
use crate::support::watch::until;

/// The watchings the stand-in node service holds.
#[derive(Clone, Default)]
pub struct Watchings {
  /// What was asked of it, in order.
  asked: Arc<Mutex<Vec<String>>>,
  /// Each controller's key and node.
  standing: Arc<Mutex<Vec<(String, String)>>>,
  /// The news a controller has on a node, told once.
  news: Arc<Mutex<HashMap<(String, String), String>>>,
}

/// Records that the pause was let go.
struct Held(Watchings);

impl Drop for Held {
  fn drop(&mut self) {
    self.0.say("resume".to_owned());
  }
}

impl Watchings {
  fn say(&self, what: String) {
    self.asked.lock().unwrap().push(what);
  }

  pub fn asked(&self) -> Vec<String> {
    self.asked.lock().unwrap().clone()
  }

  fn lay(&self, controller: &str, news: &str) {
    let at = (controller.to_owned(), "pc-four".to_owned());

    self.news.lock().unwrap().insert(at, news.to_owned());
  }

  pub fn routes(&self) -> Router {
    Router::new()
      .route("/nodes/{node}/watchings", post(open))
      .route("/nodes/{node}/watchings/{controller}", delete(close))
      .route("/nodes/{node}/watchings/{controller}/news", get(news))
      .route("/nodes/{node}/watchings/{controller}/pause", post(pause))
      .route("/watchings", get(list))
      .with_state(self.clone())
  }
}

async fn open(
  State(held): State<Watchings>,
  Path(node): Path<String>,
  Json(asked): Json<Value>,
) -> Json<Value> {
  let key = asked["controller"]["key"].as_str().unwrap().to_owned();

  held.say(format!("open {node} {key} {}", asked["account"].as_str().unwrap()));

  let at = (key, node);
  let mut standing = held.standing.lock().unwrap();

  if !standing.contains(&at) {
    standing.push(at);
  }

  Json(json!({ "watching": true }))
}

async fn news(State(held): State<Watchings>, Path((node, key)): Path<(String, String)>) -> Json<Value> {
  held.say(format!("news {node} {key}"));

  let watching = held.standing.lock().unwrap().contains(&(key.clone(), node.clone()));
  let text = held.news.lock().unwrap().remove(&(key, node));

  Json(json!({ "watching": watching, "text": text }))
}

async fn close(State(held): State<Watchings>, Path((node, key)): Path<(String, String)>) -> Json<Value> {
  held.say(format!("close {node} {key}"));
  held.standing.lock().unwrap().retain(|at| *at != (key.clone(), node.clone()));

  let text = held.news.lock().unwrap().remove(&(key, node));

  Json(json!({ "watching": false, "text": text }))
}

async fn pause(State(held): State<Watchings>, Path((node, key)): Path<(String, String)>) -> Body {
  held.say(format!("pause {node} {key}"));

  let first = stream::iter([Ok::<_, Infallible>("{}\n")]);
  let rest = stream::once(async move {
    let _held = Held(held);

    std::future::pending::<()>().await;
  });

  Body::from_stream(first.chain(rest.filter_map(|()| async { None })))
}

async fn list(State(held): State<Watchings>, Query(query): Query<HashMap<String, String>>) -> Json<Value> {
  let items: Vec<Value> = held
    .standing
    .lock()
    .unwrap()
    .iter()
    .filter(|(key, _)| *key == query["controller"])
    .map(|(_, node)| json!({ "node": node }))
    .collect();

  Json(json!({ "items": items }))
}

async fn told(stage: &Stage, holder: &str, arguments: Value) -> Answer {
  let session =
    serde_json::from_value(json!({ "holderName": holder, "labels": { "line": "chat" } })).unwrap();
  let handed = Handed {
    entry: NEWS_ENTRY.into(),
    arguments,
    session,
  };

  answer(&handed, &stage.ground).await
}

fn view() -> Value {
  json!({ "node": "pc-four", "actions": [{ "kind": "view" }] })
}

#[tokio::test]
async fn a_chosen_window_opens_the_watching_and_done_closes_it_with_the_news_left() {
  let stage = Stage::new(answering(json!({ "ok": true, "window": { "id": "w1" } }))).await;
  let bare = answering(json!({ "ok": true, "windows": [] }));

  stage.hub.first.lock().unwrap().push_back(bare);
  stage.call("pc-agent", "chat", view()).await;
  assert!(stage.world.watchings.asked().is_empty());

  stage.call("pc-agent", "chat", view()).await;
  stage.world.watchings.lay("pc-agent", "a dialog opened");

  let done = stage
    .call("pc-agent", "chat", json!({ "node": "pc-four", "actions": [{ "kind": "done" }] }))
    .await;

  assert_eq!(done.structured.as_ref().unwrap()["news"], "a dialog opened");
  assert!(done.text().contains("a dialog opened"), "{}", done.text());
  assert_eq!(stage.world.watchings.asked(), ["open pc-four pc-agent 4", "close pc-four pc-agent"]);
}

#[tokio::test]
async fn news_is_handed_to_its_own_controller_alone_and_to_none_who_lost_the_node() {
  let mut stage = Stage::new(answering(json!({ "ok": true, "window": { "id": "w1" } }))).await;

  stage.call("pc-agent", "chat", view()).await;
  stage.world.watchings.lay("pc-agent", "a dialog opened");

  let other = told(&stage, "other", json!({})).await;

  assert_eq!(other.structured.unwrap(), json!({ "watching": false, "text": null }));

  let own = told(&stage, "pc-agent", json!({ "next": true })).await;

  assert_eq!(own.structured.unwrap(), json!({ "watching": true, "text": "a dialog opened" }));

  stage.world.watchings.lay("pc-agent", "a mail came");

  let unread = tempfile::tempdir().unwrap();
  let relations = Relations {
    url: "http://127.0.0.1:1".to_owned(),
    token_file: unread.path().join("none"),
    key: None,
  };
  let owners = std::mem::replace(&mut stage.ground.owners, Ok(Owners::new(relations)));

  assert!(told(&stage, "pc-agent", json!({})).await.is_error);
  assert!(!stage.world.watchings.asked().contains(&"close pc-four pc-agent".to_owned()));

  stage.ground.owners = owners;
  stage.world.person_nodes.lock().unwrap().clear();

  let lost = told(&stage, "pc-agent", json!({})).await;

  assert_eq!(lost.structured.unwrap(), json!({ "watching": false, "text": null }));
  until("the watching closed", || {
    stage.world.watchings.asked().contains(&"close pc-four pc-agent".to_owned())
  })
  .await;
}
