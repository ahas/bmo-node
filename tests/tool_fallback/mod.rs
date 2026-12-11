//! A call a unit still on a release without keys refuses: the hosted tools send the key first and, on a 401 or 403,
//! the same request once more under the old token the deployment names, for the node service, agency and the job
//! service alike, and never a third time (docs/tools.md, 「The node tools」).

use std::sync::{Arc, Mutex};

use axum::extract::State;
use axum::http::{HeaderMap, Method, StatusCode, Uri};
use axum::{Json, Router};
use bmo_node_client::NodeClient;
use node_exec_tool::approval::Asked;
use node_exec_tool::caller::Agency;
use serde_json::{Value, json};
use tokio::net::TcpListener;

use crate::tool_keys::{KEY, data_root};

const SERVICE_TOKEN: &str = "service-token";
const CONTROL_TOKEN: &str = "control-token";
const JOB_TOKEN: &str = "job-token";
const OLD: [&str; 3] = [SERVICE_TOKEN, CONTROL_TOKEN, JOB_TOKEN];

/// What the stand-in admits, how it refuses, and each call it was made: route, bearer and the body's length.
#[derive(Clone)]
struct Callee {
  admits: Arc<Vec<&'static str>>,
  refuses_with: StatusCode,
  seen: Arc<Mutex<Vec<(String, String, usize)>>>,
}

/// A stand-in answering for every unit, admitting the bearers named and refusing every other with `refuses_with`.
async fn stand_in(
  admits: &[&'static str],
  refuses_with: StatusCode,
) -> (String, Callee, tokio::task::JoinHandle<()>) {
  async fn answer(
    State(callee): State<Callee>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: axum::body::Bytes,
  ) -> (StatusCode, Json<Value>) {
    let bearer = headers
      .get("authorization")
      .and_then(|value| value.to_str().ok())
      .and_then(|value| value.strip_prefix("Bearer "))
      .unwrap_or_default()
      .to_owned();
    let admitted = callee.admits.contains(&bearer.as_str());

    callee
      .seen
      .lock()
      .unwrap()
      .push((format!("{method} {}", uri.path()), bearer, body.len()));

    if !admitted {
      return (callee.refuses_with, Json(json!({ "error": "refused" })));
    }

    (
      StatusCode::OK,
      Json(match uri.path() {
        "/person-nodes" => json!({ "items": [] }),
        "/questions/1" => json!({ "text": "a question", "state": "open" }),
        _ => json!({}),
      }),
    )
  }

  let callee = Callee {
    admits: Arc::new(admits.to_vec()),
    refuses_with,
    seen: Arc::default(),
  };
  let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
  let base = format!("http://{}", listener.local_addr().unwrap());
  let app = Router::new().fallback(answer).with_state(callee.clone());

  (base, callee, tokio::spawn(async move { axum::serve(listener, app).await.unwrap() }))
}

/// The bearers each route was called with, in the order made.
fn bearers(callee: &Callee, route: &str) -> Vec<String> {
  callee
    .seen
    .lock()
    .unwrap()
    .iter()
    .filter(|(called, _, _)| called == route)
    .map(|(_, bearer, _)| bearer.clone())
    .collect()
}

/// One call to each of the three callees, each of a different route class: the node service, agency's control
/// port, and the job service's question read and write. What each answers is what the caller makes of it, and the
/// words they fail with are returned.
async fn call_each(root: &std::path::Path) -> Vec<String> {
  let ground = nodes_tool::Ground::read_in(root, Vec::new());
  let mut said = Vec::new();

  said.extend(ground.nodes.unwrap().node("desk").await.err().map(|why| why.to_string()));
  said.extend(ground.agency.unwrap().node_of("4").await.err());

  let questions = ground.questions.unwrap();
  let asked = Asked {
    asker: "agent-a",
    answerer: Some("4"),
    text: "a question",
  };

  said.extend(questions.chosen(1, "a question", "yes").await.err());
  said.extend(questions.ask_choosing(asked, ["yes", "no"], "yes", "why").await.err());
  said
}

const ROUTES: [&str; 4] = ["GET /nodes/desk", "GET /person-nodes", "GET /questions/1", "POST /questions"];

#[tokio::test]
async fn a_callee_on_an_old_release_is_called_under_the_key_and_once_more_under_its_old_token() {
  for refusal in [StatusCode::UNAUTHORIZED, StatusCode::FORBIDDEN] {
    let (base, callee, serving) = stand_in(&OLD, refusal).await;
    let root = data_root(&base, Some(KEY), true);

    call_each(root.path()).await;

    let old = |route: &str| match route {
      "GET /nodes/desk" => SERVICE_TOKEN,
      "GET /person-nodes" => CONTROL_TOKEN,
      _ => JOB_TOKEN,
    };

    for route in ROUTES {
      assert_eq!(bearers(&callee, route), [KEY, old(route)], "{route}");
    }

    // The question put is sent whole under both tries.
    let seen = callee.seen.lock().unwrap().clone();
    let sizes: Vec<usize> = seen
      .iter()
      .filter(|(route, _, _)| route == "POST /questions")
      .map(|(_, _, size)| *size)
      .collect();

    assert_eq!(sizes.len(), 2, "{seen:?}");
    assert!(sizes[0] > 0 && sizes[0] == sizes[1], "{sizes:?}");
    serving.abort();
  }
}

#[tokio::test]
async fn a_callee_taking_the_key_is_called_once_and_never_under_the_old_token() {
  let (base, callee, serving) = stand_in(&[KEY], StatusCode::FORBIDDEN).await;
  let root = data_root(&base, Some(KEY), true);

  call_each(root.path()).await;

  for route in ROUTES {
    assert_eq!(bearers(&callee, route), [KEY], "{route}");
  }
  serving.abort();
}

#[tokio::test]
async fn a_callee_refusing_both_is_asked_twice_and_the_refusal_stands_without_a_credential_in_it() {
  let (base, callee, serving) = stand_in(&[], StatusCode::FORBIDDEN).await;
  let root = data_root(&base, Some(KEY), true);

  let said = call_each(root.path()).await;

  assert_eq!(said.len(), 4, "{said:?}");
  assert!(said.iter().all(|why| why.contains("403")), "{said:?}");
  for why in &said {
    for credential in [KEY, SERVICE_TOKEN, CONTROL_TOKEN, JOB_TOKEN] {
      assert!(!why.contains(credential), "{why}");
    }
  }
  for route in ROUTES {
    assert_eq!(bearers(&callee, route).len(), 2, "{route}");
  }
  serving.abort();
}

#[tokio::test]
async fn no_old_token_named_leaves_a_refusal_after_one_try() {
  let (base, callee, serving) = stand_in(&OLD, StatusCode::UNAUTHORIZED).await;
  let root = data_root(&base, Some(KEY), false);
  let ground = nodes_tool::Ground::read_in(root.path(), Vec::new());

  let agency = ground.agency.unwrap().node_of("4").await.unwrap_err();
  let job = ground.questions.unwrap().chosen(1, "a question", "yes").await.unwrap_err();

  assert!(agency.contains("401") && job.contains("401"), "{agency} / {job}");
  assert_eq!(bearers(&callee, "GET /person-nodes"), [KEY]);
  assert_eq!(bearers(&callee, "GET /questions/1"), [KEY]);
  serving.abort();
}

#[tokio::test]
async fn a_node_client_with_no_old_token_is_refused_after_one_try() {
  let (base, callee, serving) = stand_in(&OLD, StatusCode::UNAUTHORIZED).await;

  for fallback in [None, Some(String::new())] {
    let client = NodeClient::new(&base, KEY).unwrap().with_fallback(fallback);

    assert!(client.node("desk").await.unwrap_err().to_string().contains("401"));
  }

  assert_eq!(bearers(&callee, "GET /nodes/desk"), [KEY, KEY]);
  serving.abort();
}

#[tokio::test]
async fn a_data_root_holding_no_key_calls_once_under_the_old_token() {
  let (base, callee, serving) = stand_in(&[], StatusCode::FORBIDDEN).await;
  let root = data_root(&base, None, true);

  call_each(root.path()).await;

  assert_eq!(bearers(&callee, "GET /nodes/desk"), [SERVICE_TOKEN]);
  assert_eq!(bearers(&callee, "GET /person-nodes"), [CONTROL_TOKEN]);
  assert_eq!(bearers(&callee, "GET /questions/1"), [JOB_TOKEN]);
  assert_eq!(bearers(&callee, "POST /questions"), [JOB_TOKEN]);
  serving.abort();
}

#[tokio::test]
async fn the_agency_token_file_is_the_old_token_where_no_variable_names_one() {
  let (base, callee, serving) = stand_in(&["from-file"], StatusCode::FORBIDDEN).await;
  let root = data_root(&base, Some(KEY), false);
  let file = root.path().join("env/control.token");

  std::fs::write(&file, "from-file\n").unwrap();

  let agency = Agency::read_in(
    root.path(),
    vec![("AGENCY_CONTROL_TOKEN_FILE".to_owned(), file.display().to_string())],
  )
  .unwrap();

  agency.node_of("4").await.unwrap();

  assert_eq!(bearers(&callee, "GET /person-nodes"), [KEY, "from-file"]);
  serving.abort();
}
