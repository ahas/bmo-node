//! The bearer the hosted tools present to the node service, agency, the job service and the account service: the
//! unit's key where the data root holds one, else the token each is configured with (docs/tools.md, 「The node
//! tools」).

use std::path::Path;
use std::sync::{Arc, Mutex};

use axum::extract::State;
use axum::http::{HeaderMap, Method, Uri};
use axum::{Json, Router};
use bmo_node_client::NodeClient;
use node_exec_tool::approval::Questions;
use node_exec_tool::caller::{Agency, Owners};
use serde_json::{Value, json};
use tokio::net::TcpListener;

pub(crate) const KEY: &str = "key-unit-a";

/// What a call carried: its route, its bearer and the key header beside it.
#[derive(Clone, Debug)]
struct Call {
  route: String,
  bearer: String,
  caller_key: Option<String>,
}

type Calls = Arc<Mutex<Vec<Call>>>;

/// A stand-in answering the routes the tools read, one for every unit, keeping each call it was made.
async fn stand_in() -> (String, Calls, tokio::task::JoinHandle<()>) {
  async fn answer(State(calls): State<Calls>, method: Method, uri: Uri, headers: HeaderMap) -> Json<Value> {
    let text = |name: &str| headers.get(name).and_then(|value| value.to_str().ok()).map(str::to_owned);
    let route = format!("{method} {}", uri.path());

    calls.lock().unwrap().push(Call {
      route: route.clone(),
      bearer: text("authorization")
        .and_then(|value| value.strip_prefix("Bearer ").map(str::to_owned))
        .unwrap_or_default(),
      caller_key: text("caller-key"),
    });

    Json(match route.as_str() {
      "GET /person-nodes" => json!({ "items": [] }),
      "POST /relations/check" => json!({ "allowed": true }),
      "GET /questions/1" => json!({ "text": "a question", "state": "open" }),
      _ => json!({}),
    })
  }

  let calls = Calls::default();
  let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
  let base = format!("http://{}", listener.local_addr().unwrap());
  let app = Router::new().fallback(answer).with_state(calls.clone());

  (base, calls, tokio::spawn(async move { axum::serve(listener, app).await.unwrap() }))
}

/// A data root whose configuration names `base` for every unit, holding the unit's key where one is given, and the
/// tokens beside it where `tokens` says so.
pub(crate) fn data_root(base: &str, key: Option<&str>, tokens: bool) -> tempfile::TempDir {
  let root = tempfile::tempdir().unwrap();
  let env = root.path().join("env");
  let address = base.trim_start_matches("http://");
  let port = address.rsplit_once(':').unwrap().1;

  std::fs::create_dir_all(env.join("identity")).unwrap();
  std::fs::write(env.join("relations.token"), "account-token\n").unwrap();
  std::fs::write(
    env.join("node.toml"),
    format!(
      "listen = \"{address}\"\ntoken = \"service-token\"\ndata_root = \"{}\"\n\n[relations]\nurl = \"{base}\"\n\
       token_file = \"{}\"\n",
      root.path().display(),
      env.join("relations.token").display()
    ),
  )
  .unwrap();

  let tokens = if tokens {
    "AGENCY_CONTROL_TOKEN=control-token\nBMO_JOB_TOKEN=job-token\n"
  } else {
    ""
  };

  std::fs::write(
    env.join("agency.env"),
    format!("AGENCY_CONTROL_PORT={port}\nBMO_JOB_URL={base}\n{tokens}"),
  )
  .unwrap();

  if let Some(key) = key {
    std::fs::write(env.join("identity/agency.token"), format!("{key}\n")).unwrap();
  }

  root
}

/// One call to each unit a tool reaches, whatever each answers.
async fn call_each(
  nodes: Result<NodeClient, String>,
  agency: Result<Agency, String>,
  owners: Result<Owners, String>,
  questions: Option<Result<Questions, String>>,
) {
  let _ = nodes.unwrap().node("desk").await;
  agency.unwrap().node_of("4").await.unwrap();
  assert!(owners.unwrap().holds("4", "owner", "agency/node:desk").await.unwrap());
  if let Some(questions) = questions {
    assert!(!questions.unwrap().chosen(1, "a question", "yes").await.unwrap());
  }
}

/// The bearer each call carried, by route, in the order made.
fn bearers(calls: &Calls) -> Vec<(String, String)> {
  calls
    .lock()
    .unwrap()
    .iter()
    .map(|call| (call.route.clone(), call.bearer.clone()))
    .collect()
}

async fn both_grounds(root: &Path) {
  let node = nodes_tool::Ground::read_in(root, Vec::new());
  let exec = node_exec_tool::Ground::read_in(root, Vec::new());

  call_each(node.nodes, node.agency, node.owners, Some(node.questions)).await;
  call_each(exec.nodes, exec.agency, exec.owners, None).await;
}

#[tokio::test]
async fn a_data_root_holding_the_units_key_has_every_call_under_it_whatever_tokens_it_names() {
  for tokens in [false, true] {
    let (base, calls, serving) = stand_in().await;
    let root = data_root(&base, Some(KEY), tokens);

    both_grounds(root.path()).await;

    let seen = calls.lock().unwrap().clone();

    // The node service, agency and the account service for each tool, the job service for the nodes tool alone. The
    // account service is asked under its own token, with the key beside it.
    let (asked, others): (Vec<_>, Vec<_>) =
      seen.iter().partition(|call| call.route == "POST /relations/check");

    assert_eq!(seen.len(), 7, "{seen:?}");
    assert_eq!(others.len(), 5, "{seen:?}");
    assert!(others.iter().all(|call| call.bearer == KEY && call.caller_key.is_none()), "{seen:?}");
    assert!(
      asked
        .iter()
        .all(|call| call.bearer == "account-token" && call.caller_key.as_deref() == Some(KEY)),
      "{seen:?}"
    );
    serving.abort();
  }
}

#[tokio::test]
async fn a_data_root_holding_no_key_has_each_call_under_the_token_it_names() {
  let (base, calls, serving) = stand_in().await;
  let root = data_root(&base, None, true);

  both_grounds(root.path()).await;

  let seen = bearers(&calls);
  let under = |route: &str, bearer: &str| {
    seen.iter().filter(|(called, _)| called == route).all(|(_, carried)| carried == bearer)
  };

  assert_eq!(seen.len(), 7, "{seen:?}");
  assert!(under("GET /nodes/desk", "service-token"), "{seen:?}");
  assert!(under("GET /person-nodes", "control-token"), "{seen:?}");
  assert!(under("POST /relations/check", "account-token"), "{seen:?}");
  assert!(under("GET /questions/1", "job-token"), "{seen:?}");
  assert!(calls.lock().unwrap().iter().all(|call| call.caller_key.is_none()));
  serving.abort();
}
