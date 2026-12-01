//! The hosted tool `nodes` (docs/tools.md, 「The node tools」): the node list read and changed for the owner's
//! supervisors alone, against the node service stood up and a stand-in of the job service the owner is asked
//! through, a removal running only once the owner chose it.

use std::net::{Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use bmo_node_client::NodeClient;
use node_exec_tool::approval::Questions;
use nodes_tool::{
  Answer, CAPABILITY, Ground, Handed, KEEP, NOT_THE_OWNERS, REMOVE, Session, answer, removal_text,
};
use serde_json::{Value, json};
use store::nodes::SshLogin;

use crate::server::support::{Stand, Stood, TOKEN};

/// The job service's questions as asked, by number from 1, and the replies each holds.
type Asked = Arc<Mutex<Vec<(Value, Vec<Value>)>>>;

async fn ask(State(asked): State<Asked>, axum::Json(body): axum::Json<Value>) -> Response {
  let mut questions = asked.lock().unwrap();
  let mut question = body;

  question["id"] = json!(questions.len() + 1);
  question["state"] = json!("open");
  questions.push((question.clone(), vec![]));

  (StatusCode::CREATED, axum::Json(question)).into_response()
}

async fn question(State(asked): State<Asked>, Path(id): Path<usize>) -> Response {
  match asked.lock().unwrap().get(id - 1) {
    Some((question, _)) => axum::Json(question.clone()).into_response(),
    None => StatusCode::NOT_FOUND.into_response(),
  }
}

async fn replies(State(asked): State<Asked>, Path(id): Path<usize>) -> Response {
  match asked.lock().unwrap().get(id - 1) {
    Some((_, replies)) => axum::Json(json!({ "items": replies, "more": false })).into_response(),
    None => StatusCode::NOT_FOUND.into_response(),
  }
}

/// The node service stood up, the job service stood in for, and the ground a call reaches them over.
struct World {
  stood: Stood,
  asked: Asked,
  ground: Ground,
}

impl World {
  async fn new() -> Self {
    let stood = Stand::default().up().await;
    let asked: Asked = Arc::default();
    let app = Router::new()
      .route("/questions", post(ask))
      .route("/questions/{id}", get(question))
      .route("/questions/{id}/replies", get(replies))
      .with_state(asked.clone());
    let listener = tokio::net::TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).await.unwrap();
    let jobs = format!("http://{}", listener.local_addr().unwrap());

    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

    let ground = Ground {
      nodes: NodeClient::new(&stood.base, TOKEN),
      questions: Ok(Questions::new(&jobs, "job-token")),
    };

    Self {
      stood,
      asked,
      ground,
    }
  }

  async fn call(&self, entry: &str, arguments: Value) -> Answer {
    answer(&owners(entry, arguments), &self.ground).await
  }

  /// The owner's own reply to question `id`, settling it with `choice`.
  fn reply(&self, id: usize, choice: &str) {
    let mut asked = self.asked.lock().unwrap();
    let (question, replies) = &mut asked[id - 1];

    question["state"] = json!("answered");
    replies.push(json!({ "settles": true, "source": "person", "choice": choice }));
  }
}

/// A call of the owner's supervisor, whose record holds the capability.
fn owners(entry: &str, arguments: Value) -> Handed {
  Handed {
    entry: format!("bmo/{entry}"),
    arguments,
    session: Session {
      holder_name: "bmo".into(),
      capabilities: [CAPABILITY.to_owned()].into(),
    },
  }
}

#[tokio::test]
async fn a_session_that_is_none_of_the_owner_s_supervisors_is_refused_before_the_service_is_asked() {
  let world = World::new().await;

  for session in [
    Session::default(),
    Session {
      holder_name: "coder-01".into(),
      capabilities: ["room.tools".to_owned()].into(),
    },
  ] {
    let handed = Handed {
      session,
      ..owners("node_list", json!({}))
    };
    let refused = answer(&handed, &world.ground).await;

    assert!(refused.is_error);
    assert_eq!(refused.text(), NOT_THE_OWNERS);
  }
}

#[tokio::test]
async fn the_owner_s_supervisor_lists_shows_adds_and_renames_a_node_by_its_label_keeping_its_name() {
  let world = World::new().await;

  let added = world
    .call("node_add", json!({ "name": "desk", "host": "192.0.2.5", "user": "someone" }))
    .await;

  assert!(!added.is_error, "{}", added.text());

  let renamed = world
    .call("node_set", json!({ "name": "desk", "fields": { "label": "Front desk" } }))
    .await;

  assert!(!renamed.is_error, "{}", renamed.text());
  assert_eq!(renamed.structured.as_ref().unwrap()["name"], "desk");
  assert_eq!(world.stood.store().node("desk").unwrap().unwrap().label, "Front desk");

  let shown = world.call("node_show", json!({ "name": "desk" })).await;

  assert!(shown.text().starts_with("desk \"Front desk\" [ssh]"), "{}", shown.text());

  let listed = world.call("node_list", json!({})).await;

  assert_eq!(listed.structured.as_ref().unwrap()["items"].as_array().unwrap().len(), 1);
  assert!(listed.text().contains("desk \"Front desk\""), "{}", listed.text());
}

#[tokio::test]
async fn a_change_naming_the_key_the_callers_or_nothing_and_a_refusal_of_the_service_say_the_step_past_them()
 {
  let world = World::new().await;

  world
    .stood
    .store()
    .add_node("lab", Some("Lab"), None, SshLogin::new("192.0.2.4", "someone"))
    .unwrap();
  world
    .stood
    .store()
    .add_node("desk", None, None, SshLogin::new("192.0.2.5", "someone"))
    .unwrap();

  for (fields, said) in [
    (json!({ "name": "bench" }), "rename desk by setting its label"),
    (json!({ "callers": "desk-driver" }), "--callers"),
    (json!({}), "at least one field"),
    (json!({ "colour": "red" }), "colour is not a field"),
  ] {
    let refused = world.call("node_set", json!({ "name": "desk", "fields": fields })).await;

    assert!(refused.is_error && refused.text().contains(said), "{}", refused.text());
  }

  let taken = world.call("node_set", json!({ "name": "desk", "fields": { "label": "lab" } })).await;

  assert!(taken.is_error && taken.text().contains("label-taken"), "{}", taken.text());
  assert!(taken.text().contains("node set lab --label"), "{}", taken.text());

  let missing = world.call("node_show", json!({ "name": "gone" })).await;

  assert!(
    missing.is_error && missing.text().contains("shows the nodes there are"),
    "{}",
    missing.text()
  );
}

#[tokio::test]
async fn a_node_is_removed_only_once_the_owner_himself_chose_to_remove_that_very_node() {
  let world = World::new().await;
  let store = world.stood.store();

  store.add_node("desk", None, None, SshLogin::new("192.0.2.5", "someone")).unwrap();
  store.add_node("lab", None, None, SshLogin::new("192.0.2.4", "someone")).unwrap();

  let first = world.call("node_remove", json!({ "name": "desk" })).await;

  assert!(first.is_error && first.text().contains("question #1") && first.text().contains("approval 1"));
  {
    let asked = world.asked.lock().unwrap();

    assert_eq!(asked[0].0["text"], removal_text("desk"));
    assert_eq!(asked[0].0["choices"], json!([REMOVE, KEEP]));
    assert_eq!(asked[0].0["recommendation"]["answer"], KEEP);
    assert_eq!(asked[0].0["askerName"], "bmo");
  }

  let open = world.call("node_remove", json!({ "name": "desk", "approval": 1 })).await;

  assert!(open.is_error && open.text().contains("has not approved"), "{}", open.text());
  world.reply(1, KEEP);
  assert!(world.call("node_remove", json!({ "name": "desk", "approval": 1 })).await.is_error);

  world.call("node_remove", json!({ "name": "desk" })).await;
  world.reply(2, REMOVE);

  let other = world.call("node_remove", json!({ "name": "lab", "approval": 2 })).await;

  assert!(other.is_error, "an approval of another node removes nothing");
  assert!(store.node("lab").unwrap().is_some() && store.node("desk").unwrap().is_some());

  let leave = world.call("node_remove", json!({ "name": "desk", "approval": 2, "leave": true })).await;

  assert!(leave.is_error && leave.text().contains("takes no leave"), "{}", leave.text());

  let removed = world.call("node_remove", json!({ "name": "desk", "approval": 2 })).await;

  assert!(!removed.is_error, "{}", removed.text());
  assert_eq!(removed.structured.unwrap(), json!({ "name": "desk", "removed": true, "left": false }));
  assert!(store.node("desk").unwrap().is_none());
}

#[tokio::test]
async fn a_hub_node_is_removed_with_its_agent_sent_a_leave_unless_the_call_says_otherwise() {
  let world = World::new().await;
  let store = world.stood.store();

  store.add_agent(store::HUB_SEED.0, "box").unwrap();
  world.call("node_remove", json!({ "name": "box" })).await;
  world.reply(1, REMOVE);

  // The seed hub has no hub behind it, so the leave cannot be sent and the node stays.
  let unsent = world.call("node_remove", json!({ "name": "box", "approval": 1 })).await;

  assert!(unsent.is_error && unsent.text().contains("409"), "{}", unsent.text());
  assert!(store.node("box").unwrap().is_some());

  let alone = world.call("node_remove", json!({ "name": "box", "approval": 1, "leave": false })).await;

  assert!(alone.text().contains("stays attached to its hub unlisted"), "{}", alone.text());
  assert!(store.node("box").unwrap().is_none());
}
