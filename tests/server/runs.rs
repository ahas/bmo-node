//! A run (docs/api.md, 「Runs」) against a stand-in of the hub and the account service's relation check on
//! one port: a caller the node lets on runs a command for the person whose node it is, and a caller the
//! node does not let on, a person whose node it is not and a node the service does not hold are refused
//! before the hub is asked.

use std::collections::HashMap;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Body;
use axum::extract::{Query, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use node_server::config::Caller;
use node_server::relations::Relations;
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};
use store::nodes::SshLogin;

use super::support::{Stand, Stood, TOKEN};

const HUB_TOKEN: &str = "hub-control-token";
const RELATIONS_TOKEN: &str = "relations-token";
const GRANTED: (&str, &str) = ("desk-driver", "desk-driver-token");
const OTHER: (&str, &str) = ("other-driver", "other-driver-token");
const AGENT: &str = "pc-four";

/// One exec the hub was asked: its agent, its bearer and its body.
type Exec = (Option<String>, Option<String>, Value);

/// One relation check: the node it named and its bearer.
type Read = (String, Option<String>);

/// What the stand-in was asked: each exec, and each relation check.
#[derive(Clone, Default)]
struct Asked {
  execs: Arc<Mutex<Vec<Exec>>>,
  reads: Arc<Mutex<Vec<Read>>>,
}

fn bearer(headers: &HeaderMap) -> Option<String> {
  headers.get("authorization").and_then(|value| value.to_str().ok()).map(str::to_owned)
}

fn frame(event: &str, data: Value) -> String {
  format!("event: {event}\ndata: {data}\n\n")
}

/// The hub's exec: the command started, said `hello` and ended 0.
async fn exec(
  State(asked): State<Asked>,
  Query(query): Query<HashMap<String, String>>,
  headers: HeaderMap,
  body: axum::Json<Value>,
) -> Response {
  asked
    .execs
    .lock()
    .unwrap()
    .push((query.get("agent").cloned(), bearer(&headers), body.0));

  let stream = [
    frame("started", json!({ "id": "run-1" })),
    frame("stdout", json!({ "seq": 1, "chunk": { "base64": STANDARD.encode(b"hello\n") } })),
    frame("exit", json!({ "code": 0 })),
  ]
  .concat();

  ([("content-type", "text/event-stream")], Body::from(stream)).into_response()
}

/// The account service's batched relation check: every node is account 4's and account 7's service user, and
/// the node a check named is kept.
async fn checks(State(asked): State<Asked>, headers: HeaderMap, body: axum::Json<Value>) -> Response {
  let asked_items = body["checks"].as_array().cloned().unwrap_or_default();
  let node = asked_items
    .first()
    .and_then(|one| one["object"].as_str())
    .and_then(|object| object.strip_prefix("agency/node:"))
    .unwrap_or_default()
    .to_owned();

  asked.reads.lock().unwrap().push((node, bearer(&headers)));

  let allowed: Vec<bool> = asked_items
    .iter()
    .map(|one| {
      (one["subject"] == "user:4" && one["relation"] == "owner")
        || (one["subject"] == "user:7" && one["relation"] == "member")
        || (one["subject"] == "user:1" && one["relation"] == "admin")
    })
    .collect();

  axum::Json(json!({ "allowed": allowed })).into_response()
}

/// The account service's subjects read: every node is account 4's, except the one nobody owns and the one the
/// platform owns.
async fn subjects(body: axum::Json<Value>) -> Response {
  let owners: Vec<&str> = match body["object"].as_str() {
    Some("agency/node:desk-ownerless") => vec![],
    Some("agency/node:desk-system") => vec!["system:root"],
    _ => vec!["user:4"],
  };

  axum::Json(json!({ "subjects": owners })).into_response()
}

struct Ran {
  stood: Stood,
  asked: Asked,
  node: String,
  /// The relation check's token file, read for each run, so it stands as long as the service does.
  _keys: tempfile::TempDir,
}

/// The service with two callers and the relation check, and the hub node `pc-four` letting the first caller on.
async fn stand() -> Ran {
  let asked = Asked::default();
  let app = Router::new()
    .route("/exec", post(exec))
    .route("/relations/checks", post(checks))
    .route("/relations/subjects", post(subjects))
    .route(
      "/callers/check",
      post(|| async { axum::Json(json!({ "caller": null, "holds": false })) }),
    )
    .with_state(asked.clone());
  let listener = tokio::net::TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).await.unwrap();
  let url = format!("http://{}", listener.local_addr().unwrap());

  tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

  let keys = tempfile::tempdir().unwrap();
  let relations_token = keys.path().join("relations.token");

  std::fs::write(&relations_token, format!("{RELATIONS_TOKEN}\n")).unwrap();

  let caller = |(name, token): (&str, &str)| Caller {
    name: name.into(),
    token: token.into(),
  };
  let stood = Stand {
    callers: vec![caller(GRANTED), caller(OTHER)],
    relations: Some(Relations {
      url: url.clone(),
      token_file: relations_token,
      key: None,
    }),
    ..Stand::default()
  }
  .up()
  .await;

  std::fs::write(stood.dir.path().join("hub.env"), format!("JAKE_CONTROL_TOKEN={HUB_TOKEN}\n")).unwrap();

  let store = &stood.service.store;

  store.add_hub(&url, "~/hub.env", None).unwrap();
  store.add_agent(&url, AGENT).unwrap();
  store.set_callers(AGENT, Some(GRANTED.0.into())).unwrap();

  Ran {
    stood,
    asked,
    node: AGENT.into(),
    _keys: keys,
  }
}

impl Ran {
  async fn run(&self, token: &str, node: &str, account: &str) -> (StatusCode, Value) {
    let body = json!({ "account": account, "command": "echo hello" });

    self
      .stood
      .ask_with(Some(token), Method::POST, &format!("/nodes/{node}/runs"), Some(body))
      .await
  }
}

#[tokio::test]
async fn a_caller_the_node_lets_on_runs_a_command_for_the_person_whose_node_it_is() {
  let ran = stand().await;
  let (status, body) = ran.run(GRANTED.1, &ran.node, "4").await;

  assert_eq!(status, StatusCode::OK, "{body}");
  assert_eq!(
    body,
    json!({
      "node": AGENT, "shell": "linux", "exitCode": 0, "signal": null, "stdout": "hello\n", "stderr": "",
      "stdoutCut": false, "stderrCut": false,
    })
  );
  assert_eq!(
    ran.asked.reads.lock().unwrap().clone(),
    [(AGENT.to_owned(), Some(format!("Bearer {RELATIONS_TOKEN}")))]
  );

  let execs = ran.asked.execs.lock().unwrap().clone();

  assert_eq!(execs.len(), 1);
  assert_eq!(execs[0].0.as_deref(), Some(AGENT));
  assert_eq!(execs[0].1, Some(format!("Bearer {HUB_TOKEN}")));
  assert_eq!(execs[0].2["command"], "echo hello");
  assert!(!body.to_string().contains(HUB_TOKEN));
}

#[tokio::test]
async fn a_caller_the_node_does_not_let_on_and_a_person_whose_node_it_is_not_are_refused() {
  let ran = stand().await;
  let (status, body) = ran.run(OTHER.1, &ran.node, "4").await;

  assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
  assert_eq!(body["code"], "forbidden");
  assert!(body["error"].as_str().unwrap().contains(OTHER.0), "{body}");
  assert!(ran.asked.reads.lock().unwrap().is_empty());

  let (status, body) = ran.run(GRANTED.1, &ran.node, "5").await;

  assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
  assert!(
    body["error"]
      .as_str()
      .unwrap()
      .contains("Account 5 neither owns the node pc-four nor stands among its service users"),
    "{body}"
  );
  assert!(ran.asked.execs.lock().unwrap().is_empty());
}

/// A run and a file transfer pass for a node's service users beside its owners: the assigned people use the
/// services that run on the node (docs/nodes.md, 「Who reaches a node」).
#[tokio::test]
async fn a_service_user_of_the_node_may_have_a_run_made_for_them() {
  let ran = stand().await;
  let (status, body) = ran.run(GRANTED.1, &ran.node, "7").await;

  assert_eq!(status, StatusCode::OK, "{body}");
  assert_eq!(body["stdout"], "hello\n");
}

/// A node nobody owns is reached by nobody, a service user standing on it included.
#[tokio::test]
async fn a_node_nobody_owns_has_no_run_made_on_it_even_for_a_service_user_standing_on_it() {
  let ran = stand().await;
  let store = ran.stood.store();

  store
    .add_node("desk-ownerless", None, None, SshLogin::new("127.0.0.1", own_user()))
    .unwrap();
  store.set_callers("desk-ownerless", Some(GRANTED.0.into())).unwrap();

  let (status, body) = ran.run(GRANTED.1, "desk-ownerless", "7").await;

  assert_eq!((status, body["code"].clone()), (StatusCode::FORBIDDEN, json!("forbidden")), "{body}");
  assert!(body["error"].as_str().unwrap().contains("has no owner"), "{body}");
  assert!(
    ran.asked.reads.lock().unwrap().is_empty(),
    "no relation is checked for a node with no owner"
  );
  assert!(ran.asked.execs.lock().unwrap().is_empty());
}

/// A node the platform owns is reached by its administrators and its service users, and by no account for the
/// owner it is not.
#[tokio::test]
async fn a_node_the_platform_owns_has_a_run_made_on_it_for_an_administrator_and_a_service_user_alone() {
  let ran = stand().await;
  let store = ran.stood.store();

  store
    .add_node("desk-system", None, None, SshLogin::new("127.0.0.1", own_user()))
    .unwrap();
  store.set_callers("desk-system", Some(GRANTED.0.into())).unwrap();

  let (status, body) = ran.run(GRANTED.1, "desk-system", "1").await;

  assert_eq!(status, StatusCode::OK, "{body}");

  let (status, body) = ran.run(GRANTED.1, "desk-system", "7").await;

  assert_eq!(status, StatusCode::OK, "{body}");

  let (status, body) = ran.run(GRANTED.1, "desk-system", "4").await;

  assert_eq!((status, body["code"].clone()), (StatusCode::FORBIDDEN, json!("forbidden")), "{body}");

  let error = body["error"].as_str().unwrap();

  assert!(error.contains("no member or admin relation"), "{body}");
  assert!(!error.contains("owner"), "{body}");
}

#[tokio::test]
async fn a_run_takes_a_caller_s_own_token_and_a_caller_s_token_takes_no_other_route() {
  let ran = stand().await;
  let (status, body) = ran.run(TOKEN, &ran.node, "4").await;

  assert_eq!((status, body["code"].clone()), (StatusCode::FORBIDDEN, json!("forbidden")), "{body}");

  let (status, body) = ran.run("no-such-token", &ran.node, "4").await;

  // A bearer that is no token is taken for a key, which the account service knows no unit by.
  assert_eq!(status, StatusCode::FORBIDDEN, "{body}");

  let (status, body) = ran.stood.ask_with(Some(GRANTED.1), Method::GET, "/nodes", None).await;

  assert_eq!((status, body["code"].clone()), (StatusCode::FORBIDDEN, json!("forbidden")), "{body}");
  assert!(ran.asked.execs.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_node_the_service_does_not_hold_is_not_found() {
  let ran = stand().await;
  let (status, body) = ran.run(GRANTED.1, "no-such-node", "4").await;

  assert_eq!((status, body["code"].clone()), (StatusCode::NOT_FOUND, json!("not-found")), "{body}");
  assert!(ran.asked.reads.lock().unwrap().is_empty());
  assert!(ran.asked.execs.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_relation_check_that_fails_names_what_it_answered_and_an_account_naming_no_user_holds_nothing() {
  let app = Router::new()
    .route(
      "/refused/relations/checks",
      post(|| async {
        (
          axum::http::StatusCode::BAD_REQUEST,
          axum::Json(json!({ "code": "invalid", "error": "a subject is required" })),
        )
      }),
    )
    .route(
      "/shapeless/relations/checks",
      post(|| async { axum::Json(json!({ "subject": "user:4" })) }),
    );
  let listener = tokio::net::TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).await.unwrap();
  let url = format!("http://{}", listener.local_addr().unwrap());
  let served = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
  let keys = tempfile::tempdir().unwrap();
  let token_file = keys.path().join("relations.token");

  std::fs::write(&token_file, RELATIONS_TOKEN).unwrap();

  let relations = |path: &str| Relations {
    url: format!("{url}/{path}/"),
    token_file: token_file.clone(),
    key: None,
  };
  let http = reqwest::Client::new();
  let refused = relations("refused").serves(&http, "4", AGENT, false).await;
  let shapeless = relations("shapeless").serves(&http, "4", AGENT, false).await;
  let nameless = relations("nowhere").serves(&http, "tester", AGENT, false).await;

  served.abort();
  assert_eq!(
    refused,
    Err("the account service answered the relation checks 400: a subject is required".to_owned())
  );
  assert_eq!(
    shapeless,
    Err(r#"the account service answered the relation checks no allowed: {"subject":"user:4"}"#.to_owned())
  );
  assert_eq!(nameless, Ok(false));
}

/// The user the service runs as, which a node that is this machine must log in as to be run on here.
fn own_user() -> String {
  std::env::var("USER").expect("the tests run under a named user")
}

#[tokio::test]
async fn a_run_on_the_node_that_is_this_machine_is_made_here_as_the_service_s_own_user() {
  let ran = stand().await;
  let store = ran.stood.store();

  store.add_node("desk-here", None, None, SshLogin::new("127.0.0.1", own_user())).unwrap();
  store.set_callers("desk-here", Some(GRANTED.0.into())).unwrap();

  let folder = tempfile::tempdir().unwrap();
  let body = json!({
    "account": "4",
    "command": "printf 'out %s' \"$PWD $HERE_WORD\"; printf 'err' >&2; exit 3",
    "cwd": folder.path(),
    "env": { "HERE_WORD": "said" },
  });
  let (status, body) = ran
    .stood
    .ask_with(Some(GRANTED.1), Method::POST, "/nodes/desk-here/runs", Some(body))
    .await;

  assert_eq!(status, StatusCode::OK, "{body}");
  assert_eq!(body["node"], "desk-here");
  assert_eq!(body["shell"], "linux");
  assert_eq!(body["exitCode"], 3);
  assert_eq!(body["signal"], Value::Null);
  assert_eq!(body["stdout"], format!("out {} said", folder.path().display()));
  assert_eq!(body["stderr"], "err");
  assert!(ran.asked.execs.lock().unwrap().is_empty(), "no hub is asked for this machine");
  assert_eq!(ran.asked.reads.lock().unwrap().len(), 1, "its owner is checked as any node's");
}

#[tokio::test]
async fn this_machine_s_node_logging_in_as_another_user_is_refused_as_an_ssh_node() {
  let ran = stand().await;
  let store = ran.stood.store();

  store
    .add_node("desk-other", None, None, SshLogin::new("127.0.0.1", "someone-else"))
    .unwrap();
  store.set_callers("desk-other", Some(GRANTED.0.into())).unwrap();

  let body = json!({ "account": "4", "command": "echo hello" });
  let (status, body) = ran
    .stood
    .ask_with(Some(GRANTED.1), Method::POST, "/nodes/desk-other/runs", Some(body))
    .await;

  assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
  assert_eq!(body["code"], "not-a-hub-node");
}

#[tokio::test]
async fn a_run_on_this_machine_s_node_for_a_person_whose_node_it_is_not_is_refused() {
  let ran = stand().await;
  let store = ran.stood.store();

  store.add_node("desk-here", None, None, SshLogin::new("127.0.0.1", own_user())).unwrap();
  store.set_callers("desk-here", Some(GRANTED.0.into())).unwrap();

  let body = json!({ "account": "9", "command": "echo hello" });
  let (status, body) = ran
    .stood
    .ask_with(Some(GRANTED.1), Method::POST, "/nodes/desk-here/runs", Some(body))
    .await;

  assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
}
