//! The units that call under a key (docs/api.md, 「Who may call」) against a stand-in of the account service: a key
//! it says holds nothing is refused, a key it says holds the relation is let through, a run is judged on the node's
//! own object for the person it is made for, the relations of the design stand inside this service's namespace and
//! are declared under its key, and the owner of each node is written on the node's object.

use crate::support::sse::frame;
use std::collections::{BTreeMap, HashMap};
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};

use axum::extract::State;
use axum::http::{HeaderMap, Method as HttpMethod};
use axum::routing::{any, post};
use axum::{Json, Router};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use node_server::keys::{self, Keys};
use node_server::relations::Relations;
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

use super::support::{Stand, Stood, TOKEN};

const KEY: &str = "key-unit-a";
const AGENT: &str = "pc-four";
const OWN_KEY: &str = "the-node-key";

/// One relation a key holds: the relation, the object and the person it is held for.
type Held = (String, String, Option<String>);

/// What the stand-in answers and what it was asked.
#[derive(Default)]
struct Account {
  /// Each key's unit and the `(relation, object, for)` triples it holds.
  keys: HashMap<String, (String, Vec<Held>)>,
  checks: Vec<Value>,
  /// The `Caller-Key` each check carried.
  checked_under: Vec<Option<String>>,
  /// The written owners of each object.
  owners: BTreeMap<String, Vec<String>>,
  /// The `Caller-Key` each reading of owners carried.
  listed_under: Vec<Option<String>>,
  /// Each write: the method, the body and the key it carried.
  writes: Vec<(String, Value, Option<String>)>,
  designed: Vec<(Value, Option<String>)>,
  execs: usize,
  /// The object whose owner the stand-in refuses to write, where one is set.
  refused_object: Option<String>,
  /// Whether the check of an owner agency files finds the account service failing.
  owner_check_down: bool,
}

type Shared = Arc<Mutex<Account>>;

async fn callers_check(
  State(account): State<Shared>,
  headers: HeaderMap,
  Json(body): Json<Value>,
) -> Json<Value> {
  let mut account = account.lock().unwrap();

  account.checks.push(body.clone());
  account
    .checked_under
    .push(headers.get("caller-key").and_then(|value| value.to_str().ok()).map(str::to_owned));

  let held = account.keys.get(body["key"].as_str().unwrap_or_default()).map(|(unit, held)| {
    let asked = (
      body["relation"].as_str().unwrap_or_default().to_owned(),
      body["object"].as_str().unwrap_or_default().to_owned(),
      body["for"].as_str().map(str::to_owned),
    );

    (unit.clone(), held.contains(&asked))
  });

  Json(match held {
    Some((unit, holds)) => json!({ "caller": unit, "holds": holds }),
    None => json!({ "caller": null, "holds": false }),
  })
}

async fn subjects(
  State(account): State<Shared>,
  headers: HeaderMap,
  Json(body): Json<Value>,
) -> Json<Value> {
  let mut account = account.lock().unwrap();
  let key = headers.get("caller-key").and_then(|value| value.to_str().ok()).map(str::to_owned);
  account.listed_under.push(key);
  let object = body["object"].as_str().unwrap_or_default();

  Json(json!({ "subjects": account.owners.get(object).cloned().unwrap_or_default() }))
}

async fn owned_by(State(account): State<Shared>, Json(body): Json<Value>) -> (StatusCode, Json<Value>) {
  let account = account.lock().unwrap();

  if account.owner_check_down {
    return (StatusCode::SERVICE_UNAVAILABLE, Json(json!({ "error": "the store is down" })));
  }

  let object = body["object"].as_str().unwrap_or_default();
  let subject = body["subject"].as_str().unwrap_or_default();
  let allowed = account
    .owners
    .get(object)
    .is_some_and(|owners| owners.iter().any(|owner| owner == subject));

  (StatusCode::OK, Json(json!({ "allowed": allowed })))
}

async fn owned_by_each(
  State(account): State<Shared>,
  Json(body): Json<Value>,
) -> (StatusCode, Json<Value>) {
  let account = account.lock().unwrap();

  if account.owner_check_down {
    return (StatusCode::SERVICE_UNAVAILABLE, Json(json!({ "error": "the store is down" })));
  }

  let allowed: Vec<bool> = body["checks"]
    .as_array()
    .into_iter()
    .flatten()
    .map(|check| {
      let subject = check["subject"].as_str().unwrap_or_default();

      check["relation"] == "owner"
        && account
          .owners
          .get(check["object"].as_str().unwrap_or_default())
          .is_some_and(|owners| owners.iter().any(|owner| owner == subject))
    })
    .collect();

  (StatusCode::OK, Json(json!({ "allowed": allowed })))
}

async fn relation(
  State(account): State<Shared>,
  method: HttpMethod,
  headers: HeaderMap,
  Json(body): Json<Value>,
) -> (StatusCode, Json<Value>) {
  let mut account = account.lock().unwrap();

  if account.refused_object.as_deref() == body["object"].as_str() {
    return (StatusCode::NOT_FOUND, Json(json!({ "error": "no user 4" })));
  }

  let key = headers.get("caller-key").and_then(|value| value.to_str().ok()).map(str::to_owned);
  let owners = account
    .owners
    .entry(body["object"].as_str().unwrap_or_default().to_owned())
    .or_default();
  let subject = body["subject"].as_str().unwrap_or_default().to_owned();

  if method == HttpMethod::PUT {
    owners.push(subject);
  } else {
    owners.retain(|owner| *owner != subject);
  }

  account.writes.push((method.to_string(), body, key));
  (StatusCode::OK, Json(json!({})))
}

async fn designed(
  State(account): State<Shared>,
  headers: HeaderMap,
  Json(body): Json<Value>,
) -> Json<Value> {
  let key = headers.get("caller-key").and_then(|value| value.to_str().ok()).map(str::to_owned);

  account.lock().unwrap().designed.push((body, key));
  Json(json!({}))
}

async fn exec(State(account): State<Shared>) -> axum::response::Response {
  use axum::response::IntoResponse;

  account.lock().unwrap().execs += 1;

  let stream = [
    frame("started", json!({ "id": "run-1" })),
    frame("stdout", json!({ "seq": 1, "chunk": { "base64": STANDARD.encode(b"hello\n") } })),
    frame("exit", json!({ "code": 0 })),
  ]
  .concat();

  ([("content-type", "text/event-stream")], axum::body::Body::from(stream)).into_response()
}

struct Stage {
  stood: Stood,
  account: Shared,
  url: String,
  _files: tempfile::TempDir,
}

async fn stage() -> Stage {
  let account: Shared = Shared::default();
  let app = Router::new()
    .route("/callers/check", post(callers_check))
    .route("/relations/subjects", post(subjects))
    .route("/relations/check", post(owned_by))
    .route("/relations/checks", post(owned_by_each))
    .route("/relations", any(relation))
    .route("/relations/designed", axum::routing::put(designed))
    .route("/exec", post(exec))
    .with_state(account.clone());
  let listener = tokio::net::TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).await.unwrap();
  let url = format!("http://{}", listener.local_addr().unwrap());

  tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

  let files = tempfile::tempdir().unwrap();
  let token_file = files.path().join("relations.token");

  std::fs::write(&token_file, "relations-token\n").unwrap();

  let stood = Stand {
    relations: Some(Relations {
      url: url.clone(),
      token_file,
      key: None,
    }),
    ..Stand::default()
  }
  .up()
  .await;
  let identity = stood.dir.path().join("data/env/identity");

  std::fs::create_dir_all(&identity).unwrap();
  std::fs::write(identity.join("node.token"), format!("{OWN_KEY}\n")).unwrap();
  std::fs::write(stood.dir.path().join("hub.env"), "JAKE_CONTROL_TOKEN=hub-token\n").unwrap();

  let store = &stood.service.store;

  store.add_hub(&url, "~/hub.env", None).unwrap();
  store.add_agent(&url, AGENT).unwrap();
  store.add_agent(&url, "u4-desk").unwrap();

  Stage {
    stood,
    account,
    url,
    _files: files,
  }
}

fn knows(stage: &Stage, key: &str, held: &[(&str, &str, Option<&str>)]) {
  stage.account.lock().unwrap().keys.insert(
    key.to_owned(),
    (
      "unit-a".to_owned(),
      held
        .iter()
        .map(|(relation, object, person)| ((*relation).into(), (*object).into(), person.map(Into::into)))
        .collect(),
    ),
  );
}

async fn run(stage: &Stage, bearer: &str, node: &str, account: &str) -> (StatusCode, Value) {
  let body = json!({ "account": account, "command": "echo hello" });

  stage
    .stood
    .ask_with(Some(bearer), Method::POST, &format!("/nodes/{node}/runs"), Some(body))
    .await
}

#[tokio::test]
async fn a_key_the_account_service_says_holds_nothing_is_refused() {
  let stage = stage().await;

  knows(&stage, KEY, &[]);

  let (status, body) = run(&stage, KEY, AGENT, "4").await;

  assert_eq!((status, body["code"].clone()), (StatusCode::FORBIDDEN, json!("forbidden")), "{body}");

  let (status, _) = run(&stage, "key-unknown", AGENT, "4").await;

  assert_eq!(status, StatusCode::FORBIDDEN);

  for (method, path) in [(Method::GET, "/nodes"), (Method::GET, "/health"), (Method::GET, "/machines")] {
    let (status, body) = stage.stood.ask_with(Some(KEY), method, path, None).await;

    assert_eq!(status, StatusCode::FORBIDDEN, "{path}: {body}");
  }

  assert_eq!(stage.account.lock().unwrap().execs, 0, "no hub was asked");

  let under = &stage.account.lock().unwrap().checked_under;

  assert!(!under.is_empty());
  assert!(
    under.iter().all(|key| key.as_deref() == Some(OWN_KEY)),
    "each check carries the key: {under:?}"
  );
}

#[tokio::test]
async fn a_key_that_holds_the_relation_is_let_through_on_the_route_of_its_kind() {
  let stage = stage().await;

  knows(
    &stage,
    KEY,
    &[("viewer", "node/list:nodes", None), ("viewer", "node/health:root", None)],
  );

  let (status, body) = stage.stood.ask_with(Some(KEY), Method::GET, "/nodes", None).await;

  assert_eq!(status, StatusCode::OK, "{body}");

  let (status, body) = stage.stood.ask_with(Some(KEY), Method::GET, "/health", None).await;

  assert_eq!(status, StatusCode::OK, "{body}");

  // A write asks the editor, which the key does not hold.
  let (status, _) = stage
    .stood
    .ask_with(Some(KEY), Method::POST, "/node-checks", Some(json!({ "nodeNames": [] })))
    .await;

  assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn a_run_is_judged_on_the_node_s_own_object_for_the_person_it_is_made_for() {
  let stage = stage().await;

  knows(&stage, KEY, &[("editor", &format!("node/node:{AGENT}"), Some("user:4"))]);

  let (status, body) = run(&stage, KEY, AGENT, "4").await;

  assert_eq!(status, StatusCode::FORBIDDEN, "a node nobody owns: {body}");
  stage
    .account
    .lock()
    .unwrap()
    .owners
    .insert(format!("agency/node:{AGENT}"), vec!["user:4".into()]);

  let (status, body) = run(&stage, KEY, AGENT, "4").await;

  assert_eq!(status, StatusCode::OK, "{body}");
  assert_eq!(stage.account.lock().unwrap().execs, 1);

  let (status, body) = run(&stage, KEY, AGENT, "5").await;

  assert_eq!(status, StatusCode::FORBIDDEN, "{body}");

  let (status, body) = run(&stage, KEY, AGENT, "tester").await;

  assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
  assert_eq!(stage.account.lock().unwrap().execs, 1, "only the first run reached the hub");
  assert!(
    stage.account.lock().unwrap().checks.iter().any(|check| check["for"] == "user:4"
      && check["object"] == format!("node/node:{AGENT}")
      && check["relation"] == "editor"),
    "the check named the person and the node's own object"
  );
}

#[tokio::test]
async fn an_owner_the_agency_records_passes_where_the_unit_holds_the_node_and_acts_for_them() {
  let stage = stage().await;
  let node = format!("node/node:{AGENT}");

  stage
    .account
    .lock()
    .unwrap()
    .owners
    .insert(format!("agency/node:{AGENT}"), vec!["user:5".into()]);
  knows(
    &stage,
    KEY,
    &[
      ("editor", &node, None),
      ("act_for", "node/user:5", None),
      ("act_for", "node/user:6", None),
    ],
  );

  let (status, body) = run(&stage, KEY, AGENT, "5").await;

  assert_eq!(status, StatusCode::OK, "{body}");

  let (status, body) = run(&stage, KEY, AGENT, "6").await;

  assert_eq!(status, StatusCode::FORBIDDEN, "no owner: {body}");

  knows(&stage, KEY, &[("editor", &node, None)]);

  let (status, body) = run(&stage, KEY, AGENT, "5").await;

  assert_eq!(status, StatusCode::FORBIDDEN, "no act_for: {body}");

  // An account service that does not answer the owner agency files is told as that, never as no one's node.
  knows(&stage, KEY, &[("editor", &node, None), ("act_for", "node/user:5", None)]);
  stage.account.lock().unwrap().owner_check_down = true;

  let (status, body) = run(&stage, KEY, AGENT, "5").await;

  assert_eq!(
    (status, body["code"].clone()),
    (StatusCode::BAD_GATEWAY, json!("upstream-failed")),
    "{body}"
  );
  assert_eq!(stage.account.lock().unwrap().execs, 1);
}

#[tokio::test]
async fn the_service_token_and_a_caller_s_token_still_stand() {
  let stage = stage().await;
  let (status, body) = stage.stood.ask_with(Some(TOKEN), Method::GET, "/nodes", None).await;

  assert_eq!(status, StatusCode::OK, "{body}");
  assert!(
    stage.account.lock().unwrap().checks.is_empty(),
    "a token asks the account service nothing"
  );
}

/// A unit's key holding what the lines opened to the slot facets it asked for give, as the account service answers it
/// on the stand's hub node: a kind covers its objects, an editor views, and a unit acting for people edits the node
/// its owner, account 4, does.
fn asked_for(stage: &Stage, asked: &[(&str, &str)]) {
  let node = format!("node/node:{AGENT}");
  let mut held: Vec<(&str, String, Option<&str>)> = Vec::new();

  for (facet, relation) in asked {
    let line = Keys::designed()
      .unwrap()
      .into_iter()
      .find(|line| line.subject.trim_start_matches("approved:") == *facet && line.relation == *relation)
      .unwrap_or_else(|| panic!("no line opens {relation} to {facet}"));
    let object = line.object.replace("node:*", &format!("node:{AGENT}")).replace("user:*", "user:4");

    if *relation == "act_for" {
      held.push(("act_for", object, None));
      held.push(("editor", node.clone(), Some("user:4")));
    } else {
      if *relation == "editor" {
        held.push(("editor", object.clone(), None));
      }
      held.push(("viewer", object, None));
    }
  }

  let held: Vec<_> = held
    .iter()
    .map(|(relation, object, person)| (*relation, object.as_str(), *person))
    .collect();

  knows(stage, KEY, &held);
}

#[tokio::test]
async fn a_key_holding_the_list_and_the_login_reads_and_runs_nothing() {
  let stage = stage().await;
  let status = async |method: Method, path: &str, body: Option<Value>| {
    stage.stood.ask_with(Some(KEY), method, path, body).await.0
  };
  let target = format!("/nodes/{AGENT}/target");
  let named = json!({ "name": "box", "host": "box.local", "user": "tester" });

  stage
    .account
    .lock()
    .unwrap()
    .owners
    .insert(format!("agency/node:{AGENT}"), vec!["user:4".into()]);
  asked_for(&stage, &[("agency/machines:list", "viewer"), ("agency/machines:login", "viewer")]);

  assert_eq!(status(Method::GET, "/nodes", None).await, StatusCode::OK);
  assert_eq!(status(Method::GET, &target, None).await, StatusCode::OK);
  assert_eq!(status(Method::POST, "/nodes", Some(named)).await, StatusCode::FORBIDDEN);
  assert_eq!(run(&stage, KEY, AGENT, "4").await.0, StatusCode::FORBIDDEN);
  assert_eq!(stage.account.lock().unwrap().execs, 0);
}

#[tokio::test]
async fn a_key_allowed_to_run_runs_on_that_person_s_node_alone() {
  let stage = stage().await;

  stage
    .account
    .lock()
    .unwrap()
    .owners
    .insert(format!("agency/node:{AGENT}"), vec!["user:4".into()]);
  asked_for(&stage, &[("agency/machines:run", "editor"), ("agency/machines:person", "act_for")]);

  let (status, body) = run(&stage, KEY, AGENT, "4").await;

  assert_eq!(status, StatusCode::OK, "{body}");

  let (status, body) = run(&stage, KEY, AGENT, "5").await;

  assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
  assert_eq!(stage.account.lock().unwrap().execs, 1);
}

#[tokio::test]
async fn the_relations_of_the_design_stand_inside_this_service_s_namespace() {
  let lines = Keys::designed().expect("relations.toml reads");
  let relations = ["owner", "editor", "viewer", "member", "admin", "act_for"];

  assert!(!lines.is_empty());

  for line in &lines {
    // What it asks on another's object the account service judges (bmo-app-sdk's docs/attach.md).
    if !line.object.starts_with("node/") {
      assert_eq!(line.subject, "service:node", "{}", line.object);
      continue;
    }
    // A line opened to a slot names the slot's facet as its subject.
    if ["common/", "agency/", "receiver/", "approved:"]
      .iter()
      .any(|slot| line.subject.starts_with(slot))
    {
      continue;
    }
    assert!(line.object.starts_with("node/"), "{} is outside the namespace", line.object);
    assert!(relations.contains(&line.relation.as_str()), "{} is no relation", line.relation);
    assert!(!line.why.trim().is_empty(), "{} has no why", line.object);

    let subject_ok = line.subject == "system:root"
      || line.subject == "public:anyone"
      || line.subject == "user:*"
      || line.subject.strip_prefix("service:").is_some_and(|unit| {
        !unit.is_empty()
          && unit
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'-' | b'_'))
      })
      || line.subject.contains('/');

    assert!(subject_ok, "{} is no subject a declaration takes", line.subject);
  }
}

#[tokio::test]
async fn each_route_asks_the_object_of_its_kind() {
  use axum::http::Method as Verb;

  let asks = [
    (Verb::GET, "/health", "/health", "viewer", "node/health:root"),
    (Verb::GET, "/events", "/events", "viewer", "node/stream:events"),
    (Verb::GET, "/nodes", "/nodes", "viewer", "node/list:nodes"),
    (Verb::PATCH, "/nodes/{nodeName}", "/nodes/pc-four", "editor", "node/list:nodes"),
    (
      Verb::GET,
      "/nodes/{nodeName}/target",
      "/nodes/pc-four/target",
      "viewer",
      "node/node:pc-four",
    ),
    (
      Verb::POST,
      "/nodes/{nodeName}/control",
      "/nodes/pc-four/control",
      "editor",
      "node/node:pc-four",
    ),
    (
      Verb::POST,
      "/nodes/{nodeName}/control/live",
      "/nodes/pc-four/control/live",
      "editor",
      "node/node:pc-four",
    ),
    (
      Verb::POST,
      "/nodes/{nodeName}/control/live/{talk}",
      "/nodes/pc-four/control/live/0a1b",
      "editor",
      "node/node:pc-four",
    ),
    (
      Verb::POST,
      "/nodes/{nodeName}/watchings",
      "/nodes/pc-four/watchings",
      "editor",
      "node/node:pc-four",
    ),
    (
      Verb::GET,
      "/nodes/{nodeName}/watchings/{controller}/news",
      "/nodes/pc-four/watchings/item:3/news",
      "editor",
      "node/node:pc-four",
    ),
    (
      Verb::POST,
      "/nodes/{nodeName}/watchings/{controller}/pause",
      "/nodes/pc-four/watchings/item:3/pause",
      "editor",
      "node/node:pc-four",
    ),
    (
      Verb::DELETE,
      "/nodes/{nodeName}/watchings/{controller}",
      "/nodes/pc-four/watchings/item:3",
      "editor",
      "node/node:pc-four",
    ),
    (Verb::GET, "/watchings", "/watchings", "viewer", "node/list:nodes"),
    (Verb::POST, "/node-checks", "/node-checks", "editor", "node/list:nodes"),
    (Verb::DELETE, "/hubs/{hubId}", "/hubs/3", "editor", "node/list:nodes"),
    (Verb::GET, "/machines", "/machines", "viewer", "node/machine:*"),
    (
      Verb::GET,
      "/machines/{machineName}/readings",
      "/machines/box/readings",
      "viewer",
      "node/machine:box",
    ),
  ];

  for (method, route, path, relation, object) in asks {
    let got = keys::asked(&method, route, path);

    assert_eq!((got.relation, got.object.as_str()), (relation, object), "{method} {path}");
  }
}

#[tokio::test]
async fn the_relations_are_declared_under_the_service_s_key() {
  let stage = stage().await;
  let keys = stage.stood.service.keys.clone().expect("the service has an account service");

  assert!(keys.declare().await.contains("are declared"));

  let account = stage.account.lock().unwrap();

  assert_eq!(account.designed.len(), 1);
  assert_eq!(account.designed[0].1.as_deref(), Some(OWN_KEY));
  assert_eq!(
    account.designed[0].0["relations"].as_array().unwrap().len(),
    Keys::designed().unwrap().len()
  );
}

#[tokio::test]
async fn the_owner_of_each_node_is_written_on_its_object_and_a_stale_one_taken_away() {
  let stage = stage().await;
  let keys = stage.stood.service.keys.clone().unwrap();
  let nodes = stage.stood.service.store.nodes().unwrap();

  assert_eq!(nodes.len(), 2, "{}", stage.url);

  keys.keep_owners(&nodes).await.unwrap();

  {
    let account = stage.account.lock().unwrap();

    assert_eq!(account.owners["node/node:u4-desk"], ["user:4"]);
    assert_eq!(account.owners[&format!("node/node:{AGENT}")], ["system:root"]);
    assert!(
      account.writes.iter().all(|(_, _, key)| key.as_deref() == Some(OWN_KEY)),
      "each write carries the key"
    );
    assert!(
      account.listed_under.iter().all(|key| key.as_deref() == Some(OWN_KEY)),
      "and so does each reading of the owners"
    );
  }

  // Another owner stands on a node, and one on a node no longer listed: both go, the right owners stay.
  {
    let mut account = stage.account.lock().unwrap();

    account.owners.get_mut("node/node:u4-desk").unwrap().push("user:9".to_owned());
  }

  let before = stage.account.lock().unwrap().writes.len();

  keys.keep_owners(&nodes).await.unwrap();

  {
    let account = stage.account.lock().unwrap();

    assert_eq!(account.owners["node/node:u4-desk"], ["user:4"]);
    assert_eq!(account.writes.len(), before + 1, "only the stale owner was taken away");
  }

  keys.keep_owners(&nodes[..1]).await.unwrap();

  let account = stage.account.lock().unwrap();
  let gone = nodes[1].name.clone();

  assert!(
    account.owners[&format!("node/node:{gone}")].is_empty(),
    "the unlisted node's owner is taken away"
  );
}

#[tokio::test]
async fn a_node_whose_owner_is_refused_keeps_no_other_node_from_its_own() {
  let stage = stage().await;
  let keys = stage.stood.service.keys.clone().unwrap();
  let nodes = stage.stood.service.store.nodes().unwrap();
  let refused = keys::own_node_object(&nodes[0].name);
  let other = keys::own_node_object(&nodes[1].name);

  stage.account.lock().unwrap().refused_object = Some(refused.clone());

  let failed = keys.keep_owners(&nodes).await.unwrap_err();

  assert!(!failed.retry);
  assert!(failed.why.contains(&refused), "{}", failed.why);
  assert_eq!(stage.account.lock().unwrap().owners[&other].len(), 1);
}

#[tokio::test]
async fn a_screen_that_is_not_the_administrators_changes_no_node_and_removes_none() {
  let stand = Stand::default().up().await;
  let status = async |role: &str, method: Method, path: &str| {
    let call = stand.client.request(method, format!("{}{path}", stand.base));
    let call = call.bearer_auth(TOKEN).header("owner-role", role).json(&json!({ "label": "renamed" }));
    call.send().await.unwrap().status()
  };

  for method in [Method::PATCH, Method::DELETE] {
    assert_eq!(status("member", method.clone(), "/nodes/pc-four").await, StatusCode::FORBIDDEN);
    assert_ne!(status("administrator", method, "/nodes/pc-four").await, StatusCode::FORBIDDEN);
  }
  assert_eq!(status("administrator", Method::POST, "/node-checks").await, StatusCode::FORBIDDEN);

  let ssh = json!({ "name": "lab", "host": "lab.invalid", "user": "tester" });
  stand.create("/nodes", ssh).await;
  let call = stand
    .client
    .get(format!("{}/nodes", stand.base))
    .bearer_auth(TOKEN)
    .header("owner-role", "member");
  let page: Value = call.send().await.unwrap().json().await.unwrap();
  assert!(page["items"].as_array().unwrap().iter().all(|node| node["address"] == ""), "{page}");

  let reach = stand
    .client
    .patch(format!("{}/nodes/lab", stand.base))
    .bearer_auth(TOKEN)
    .header("owner-role", "administrator");
  let refused = reach.json(&json!({ "host": "other.invalid" })).send().await.unwrap();
  assert_eq!(refused.status(), StatusCode::FORBIDDEN);

  let call = stand
    .client
    .get(format!("{}/machines", stand.base))
    .bearer_auth(TOKEN)
    .header("owner-role", "member");
  let machines: Value = call.send().await.unwrap().json().await.unwrap();
  assert!(
    machines["items"]
      .as_array()
      .unwrap()
      .iter()
      .all(|machine| machine["standing"].is_null()),
    "{machines}"
  );
}

#[tokio::test]
async fn a_pc_is_worked_under_a_key_that_edits_its_node_and_no_viewer_s() {
  let stage = stage().await;
  let object = format!("node/node:{AGENT}");
  let path = format!("/nodes/{AGENT}/control");
  let body = || json!({ "request": "{}", "waitMs": 1000 });

  knows(&stage, KEY, &[("viewer", &object, None)]);

  let (status, answer) = stage.stood.ask_with(Some(KEY), Method::POST, &path, Some(body())).await;

  assert_eq!(status, StatusCode::FORBIDDEN, "{answer}");

  knows(&stage, KEY, &[("editor", &object, None)]);

  // Past the key, the hub node is refused for its kind: its PC is reached through its hub.
  let (status, answer) = stage.stood.ask_with(Some(KEY), Method::POST, &path, Some(body())).await;

  assert_eq!(
    (status, &answer["code"]),
    (StatusCode::UNPROCESSABLE_ENTITY, &json!("bad-field")),
    "{answer}"
  );
}
