//! A file transfer (docs/api.md, 「File transfer」) against a stand-in of the hub and the account service's
//! relation check on one port: a caller the node lets writes one file's bytes whole and reads them back
//! whole, under exactly the judgement a run gets, and what the hub or its agent refuses is answered in the
//! shape the document states.

use std::collections::HashMap;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::extract::{Query, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use bmo_node_client::NodeClient;
use bmo_node_client::files::{DownloadQuery, UploadQuery};
use futures_util::TryStreamExt;
use node_server::config::Caller;
use node_server::relations::Relations;
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};
use store::nodes::SshLogin;

use super::support::{Stand, Stood, TOKEN, holds_to_contract};

const HUB_TOKEN: &str = "hub-control-token";
const RELATIONS_TOKEN: &str = "relations-token";
const TESTER: (&str, &str) = ("tester", "tester-token");
const OTHER: (&str, &str) = ("other-tester", "other-tester-token");
const NODE: &str = "node-a";
const PATH: &str = "/srv/notes/notes.txt";
const CHECKSUM: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const FILE: &[u8] = b"first line\nsecond line\n";

/// One upload the stand-in hub was asked, as it was asked.
#[derive(Clone, Debug)]
struct Put {
  agent: Option<String>,
  path: String,
  total: Option<String>,
  checksum: Option<String>,
  bearer: Option<String>,
  bytes: Vec<u8>,
}

/// One download the stand-in hub was asked.
#[derive(Clone, Debug)]
struct Take {
  agent: Option<String>,
  path: String,
  bearer: Option<String>,
}

/// What the stand-in hub answers an upload with, as the hub and its agent answer.
#[derive(Clone, Debug)]
enum PutAnswer {
  /// The agent assembled the bytes, verified them and moved the file into place.
  Written,
  /// The agent refused the transfer, naming its own code and the line it said.
  Agent { code: String, message: String },
  /// The hub refused the request itself, before taking any of the body.
  Hub { status: u16, error: String },
}

/// What the stand-in hub answers a download with.
#[derive(Clone, Debug)]
enum TakeAnswer {
  /// The agent has the file and streams it, in two chunks as a whole file is streamed.
  Has(Vec<u8>),
  /// The agent refused the transfer, naming its own code and the line it said.
  Agent { code: String, message: String },
}

/// One relation check: the node it named and its bearer.
type Read = (String, Option<String>);

/// What the stand-in was asked, and how it answers.
#[derive(Clone)]
struct Asked {
  puts: Arc<Mutex<Vec<Put>>>,
  takes: Arc<Mutex<Vec<Take>>>,
  /// Each relation check.
  reads: Arc<Mutex<Vec<Read>>>,
  put: Arc<Mutex<PutAnswer>>,
  take: Arc<Mutex<TakeAnswer>>,
}

impl Default for Asked {
  fn default() -> Self {
    Self {
      puts: Arc::default(),
      takes: Arc::default(),
      reads: Arc::default(),
      put: Arc::new(Mutex::new(PutAnswer::Written)),
      take: Arc::new(Mutex::new(TakeAnswer::Has(FILE.to_vec()))),
    }
  }
}

fn bearer(headers: &HeaderMap) -> Option<String> {
  headers.get("authorization").and_then(|value| value.to_str().ok()).map(str::to_owned)
}

fn frame(event: &str, data: Value) -> String {
  format!("event: {event}\ndata: {data}\n\n")
}

fn sse(frames: String) -> Response {
  ([("content-type", "text/event-stream")], Body::from(frames)).into_response()
}

/// The stand-in hub's upload: it takes the body as the hub's own pump does and answers what the test said.
async fn upload(
  State(asked): State<Asked>,
  Query(query): Query<HashMap<String, String>>,
  headers: HeaderMap,
  body: axum::body::Bytes,
) -> Response {
  let one = Put {
    agent: query.get("agent").cloned(),
    path: query.get("path").cloned().unwrap_or_default(),
    total: query.get("total").cloned(),
    checksum: query.get("checksum").cloned(),
    bearer: bearer(&headers),
    bytes: body.to_vec(),
  };

  asked.puts.lock().unwrap().push(one.clone());

  match &*asked.put.lock().unwrap() {
    PutAnswer::Written => sse(
      [
        frame("started", json!({ "id": "u-1" })),
        frame("completed", json!({ "total": one.bytes.len(), "checksum": one.checksum })),
      ]
      .concat(),
    ),
    PutAnswer::Agent { code, message } => sse(
      [
        frame("started", json!({ "id": "u-1" })),
        frame("error", json!({ "code": code, "message": message })),
      ]
      .concat(),
    ),
    PutAnswer::Hub { status, error } => {
      (axum::http::StatusCode::from_u16(*status).unwrap(), Json(json!({ "error": error }))).into_response()
    }
  }
}

/// The stand-in hub's download: the agent's begin, chunks and end, or its refusal.
async fn download(
  State(asked): State<Asked>,
  Query(query): Query<HashMap<String, String>>,
  headers: HeaderMap,
) -> Response {
  asked.takes.lock().unwrap().push(Take {
    agent: query.get("agent").cloned(),
    path: query.get("path").cloned().unwrap_or_default(),
    bearer: bearer(&headers),
  });

  match &*asked.take.lock().unwrap() {
    TakeAnswer::Has(bytes) => {
      let (first, second) = bytes.split_at(bytes.len() / 2);
      let chunk = |seq: u64, piece: &[u8]| json!({ "seq": seq, "chunk": { "bytes": piece.len(), "base64": STANDARD.encode(piece) } });

      sse(
        [
          frame("started", json!({ "id": "d-1" })),
          frame("begin", json!({ "total": bytes.len(), "checksum": CHECKSUM })),
          frame("chunk", chunk(0, first)),
          frame("chunk", chunk(1, second)),
          frame("completed", json!({ "total": bytes.len(), "checksum": CHECKSUM })),
        ]
        .concat(),
      )
    }
    TakeAnswer::Agent { code, message } => sse(
      [
        frame("started", json!({ "id": "d-1" })),
        frame("error", json!({ "code": code, "message": message })),
      ]
      .concat(),
    ),
  }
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

struct Moved {
  stood: Stood,
  asked: Asked,
  /// The relation check's token file, read for each transfer, so it stands as long as the service does.
  _keys: tempfile::TempDir,
}

/// The service with two callers and the relation check, and the hub node `node-a` letting the first caller on.
async fn stand() -> Moved {
  let asked = Asked::default();
  let app = Router::new()
    .route("/upload", post(upload))
    .route("/download", post(download))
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
    callers: vec![caller(TESTER), caller(OTHER)],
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
  store.add_agent(&url, NODE).unwrap();
  store.set_callers(NODE, Some(TESTER.0.into())).unwrap();

  Moved {
    stood,
    asked,
    _keys: keys,
  }
}

impl Moved {
  /// `POST /nodes/{node}/file` with `bytes` as its body, asked with `token`.
  async fn put(
    &self,
    token: &str,
    node: &str,
    account: &str,
    path: &str,
    bytes: &[u8],
  ) -> (StatusCode, Value) {
    let answer = self
      .stood
      .client
      .post(format!("{}/nodes/{node}/file", self.stood.base))
      .bearer_auth(token)
      .query(&[
        ("account", account.to_owned()),
        ("path", path.to_owned()),
        ("total", bytes.len().to_string()),
        ("checksum", CHECKSUM.to_owned()),
      ])
      .body(bytes.to_vec())
      .send()
      .await
      .unwrap();
    let status = answer.status();
    let text = answer.text().await.unwrap();
    let body = serde_json::from_str(&text).unwrap_or(Value::String(text));

    holds_to_contract(&Method::POST, &format!("/nodes/{node}/file"), status, &body);
    (status, body)
  }

  /// `GET /nodes/{node}/file`, asked with `token`: the file's bytes, or the refusal naming its path.
  async fn take(
    &self,
    token: &str,
    node: &str,
    account: &str,
    path: &str,
  ) -> (StatusCode, HeaderMap, Vec<u8>) {
    let answer = self
      .stood
      .client
      .get(format!("{}/nodes/{node}/file", self.stood.base))
      .bearer_auth(token)
      .query(&[("account", account.to_owned()), ("path", path.to_owned())])
      .send()
      .await
      .unwrap();
    let status = answer.status();
    let headers = answer.headers().clone();
    let bytes = answer.bytes().await.unwrap().to_vec();
    // The answer is the file itself where it is not a refusal; only a refusal has a JSON body to hold to.
    let said = match headers.get("content-type").and_then(|value| value.to_str().ok()) {
      Some(kind) if kind.starts_with("application/json") => {
        let text = String::from_utf8_lossy(&bytes).to_string();

        serde_json::from_str(&text).unwrap_or(Value::String(text))
      }
      _ => json!(""),
    };

    holds_to_contract(&Method::GET, &format!("/nodes/{node}/file"), status, &said);
    (status, headers, bytes)
  }

  /// The refusal an answer carries, read as the error shape it is answered in.
  fn refusal(&self, bytes: &[u8]) -> Value {
    serde_json::from_slice(bytes).unwrap_or(Value::String(String::from_utf8_lossy(bytes).into_owned()))
  }

  /// The upload the stand-in hub was last asked for.
  fn put_asked(&self) -> Put {
    self
      .asked
      .puts
      .lock()
      .unwrap()
      .last()
      .unwrap_or_else(|| panic!("the hub was asked for no upload"))
      .clone()
  }

  fn refused_with(&self, answer: PutAnswer) {
    *self.asked.put.lock().unwrap() = answer;
  }

  fn answered_with(&self, answer: TakeAnswer) {
    *self.asked.take.lock().unwrap() = answer;
  }
}

/// The line jake's agent says for a path whose folder is not there, and for bytes that did not verify.
const MISSING: &str = "no such folder";
const UNVERIFIED: &str = "assembled 19 bytes did not match the declared transfer";
const NO_FILE: &str = "/srv/notes/notes.txt: No such file or directory (os error 2)";

#[tokio::test]
async fn a_caller_the_node_lets_writes_one_file_whole_and_is_told_what_stands_written() {
  let moved = stand().await;
  let (status, body) = moved.put(TESTER.1, NODE, "4", PATH, FILE).await;

  assert_eq!(status, StatusCode::OK, "{body}");
  assert_eq!(body, json!({ "node": NODE, "path": PATH, "total": FILE.len(), "checksum": CHECKSUM }));
  assert_eq!(
    moved.asked.reads.lock().unwrap().clone(),
    [(NODE.to_owned(), Some(format!("Bearer {RELATIONS_TOKEN}")))]
  );

  let asked = moved.put_asked();

  assert_eq!(asked.agent.as_deref(), Some(NODE));
  assert_eq!(asked.path, PATH);
  assert_eq!(asked.total.as_deref(), Some(FILE.len().to_string().as_str()));
  assert_eq!(asked.checksum.as_deref(), Some(CHECKSUM));
  assert_eq!(asked.bearer, Some(format!("Bearer {HUB_TOKEN}")));
  assert_eq!(asked.bytes, FILE);
  assert!(!body.to_string().contains(HUB_TOKEN));
}

#[tokio::test]
async fn a_caller_the_node_lets_reads_one_file_back_whole_at_the_length_the_agent_declared() {
  let moved = stand().await;
  let (status, headers, bytes) = moved.take(TESTER.1, NODE, "4", PATH).await;

  assert_eq!(status, StatusCode::OK, "{bytes:#?}");
  assert_eq!(headers["content-type"].to_str().unwrap(), "application/octet-stream");
  assert_eq!(headers["content-length"].to_str().unwrap(), FILE.len().to_string());
  assert_eq!(bytes, FILE);

  let asked = moved.asked.takes.lock().unwrap().last().cloned().unwrap();

  assert_eq!(asked.agent.as_deref(), Some(NODE));
  assert_eq!(asked.path, PATH);
  assert_eq!(asked.bearer, Some(format!("Bearer {HUB_TOKEN}")));
  assert_eq!(
    moved.asked.reads.lock().unwrap().clone(),
    [(NODE.to_owned(), Some(format!("Bearer {RELATIONS_TOKEN}")))]
  );
}

#[tokio::test]
async fn a_transfer_takes_a_caller_s_own_token_and_a_caller_s_token_takes_no_other_route() {
  let moved = stand().await;

  let (status, body) = moved.put(TOKEN, NODE, "4", PATH, FILE).await;

  assert_eq!((status, body["code"].clone()), (StatusCode::FORBIDDEN, json!("forbidden")), "{body}");
  assert!(body["error"].as_str().unwrap().contains("a caller's own token"), "{body}");

  let (status, _, bytes) = moved.take(TOKEN, NODE, "4", PATH).await;
  let body = moved.refusal(&bytes);

  assert_eq!((status, body["code"].clone()), (StatusCode::FORBIDDEN, json!("forbidden")), "{body}");
  assert!(body["error"].as_str().unwrap().contains("a caller's own token"), "{body}");

  let (status, body) = moved.put("no-such-token", NODE, "4", PATH, FILE).await;

  // A bearer that is no token is taken for a key, which the account service knows no unit by.
  assert_eq!(status, StatusCode::FORBIDDEN, "{body}");

  let (status, body) = moved.stood.ask_with(Some(TESTER.1), Method::GET, "/nodes", None).await;

  assert_eq!((status, body["code"].clone()), (StatusCode::FORBIDDEN, json!("forbidden")), "{body}");
  assert!(body["error"].as_str().unwrap().contains("no other route"), "{body}");
  assert!(moved.asked.puts.lock().unwrap().is_empty());
  assert!(moved.asked.takes.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_caller_the_node_does_not_let_on_and_a_person_whose_node_it_is_not_are_refused() {
  let moved = stand().await;
  let (status, body) = moved.put(OTHER.1, NODE, "4", PATH, FILE).await;

  assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
  assert_eq!(body["code"], "forbidden");
  assert!(body["error"].as_str().unwrap().contains(OTHER.0), "{body}");
  assert!(body["error"].as_str().unwrap().contains("move a file"), "{body}");

  let (status, _, bytes) = moved.take(TESTER.1, NODE, "5", PATH).await;
  let body = moved.refusal(&bytes);

  assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
  assert!(
    body["error"]
      .as_str()
      .unwrap()
      .contains("Account 5 neither owns the node node-a nor stands among its service users"),
    "{body}"
  );
  assert!(moved.asked.puts.lock().unwrap().is_empty());
  assert!(moved.asked.takes.lock().unwrap().is_empty());
}

/// A file transfer passes for a node's service users beside its owners (docs/nodes.md, 「Who reaches a
/// node」).
#[tokio::test]
async fn a_service_user_of_the_node_may_have_a_file_moved_for_them() {
  let moved = stand().await;
  let (status, body) = moved.put(TESTER.1, NODE, "7", PATH, FILE).await;

  assert_eq!(status, StatusCode::OK, "{body}");
}

/// A node nobody owns is reached by nobody, a service user standing on it included.
#[tokio::test]
async fn a_node_nobody_owns_has_no_file_moved_on_it_even_for_a_service_user_standing_on_it() {
  let moved = stand().await;
  let user = std::env::var("USER").expect("the tests run under a named user");

  moved
    .stood
    .store()
    .add_node("desk-ownerless", None, None, SshLogin::new("127.0.0.1", user.as_str()))
    .unwrap();
  moved.stood.store().set_callers("desk-ownerless", Some(TESTER.0.into())).unwrap();

  let folder = tempfile::tempdir().unwrap();
  let path = folder.path().join("notes.txt").display().to_string();
  let (status, body) = moved.put(TESTER.1, "desk-ownerless", "7", &path, FILE).await;

  assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
  assert!(body["error"].as_str().unwrap().contains("has no owner"), "{body}");

  let (status, _, bytes) = moved.take(TESTER.1, "desk-ownerless", "7", &path).await;
  let body = moved.refusal(&bytes);

  assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
  assert!(body["error"].as_str().unwrap().contains("has no owner"), "{body}");
  assert!(!std::path::Path::new(&path).exists());
  assert!(
    moved.asked.reads.lock().unwrap().is_empty(),
    "no relation is checked for a node with no owner"
  );
  assert!(moved.asked.puts.lock().unwrap().is_empty());
}

/// A node the platform owns is refused to an account that is neither an administrator nor a service user, the
/// error naming the relations that would have let it on.
#[tokio::test]
async fn a_node_the_platform_owns_refuses_a_transfer_for_an_account_that_is_no_administrator_nor_service_user()
 {
  let moved = stand().await;
  let user = std::env::var("USER").expect("the tests run under a named user");

  moved
    .stood
    .store()
    .add_node("desk-system", None, None, SshLogin::new("127.0.0.1", user.as_str()))
    .unwrap();
  moved.stood.store().set_callers("desk-system", Some(TESTER.0.into())).unwrap();

  let (status, body) = moved.put(TESTER.1, "desk-system", "4", PATH, FILE).await;
  let error = body["error"].as_str().unwrap();

  assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
  assert!(error.contains("no member or admin relation"), "{body}");
  assert!(!error.contains("owner"), "{body}");

  let (status, _, bytes) = moved.take(TESTER.1, "desk-system", "4", PATH).await;
  let body = moved.refusal(&bytes);

  assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
  assert!(body["error"].as_str().unwrap().contains("no member or admin relation"), "{body}");
  assert!(moved.asked.puts.lock().unwrap().is_empty());
  assert!(moved.asked.takes.lock().unwrap().is_empty());
}

#[tokio::test]
async fn an_ssh_node_is_refused_as_one_a_transfer_does_not_reach() {
  let moved = stand().await;

  moved
    .stood
    .store()
    .add_node("desk-a", None, None, SshLogin::new("192.0.2.9", "someone"))
    .unwrap();
  moved.stood.store().set_callers("desk-a", Some(TESTER.0.into())).unwrap();

  let (status, body) = moved.put(TESTER.1, "desk-a", "4", PATH, FILE).await;

  assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
  assert_eq!(body["code"], "not-a-hub-node");
  assert!(moved.asked.puts.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_node_the_service_does_not_hold_is_not_found_before_the_hub_is_asked() {
  let moved = stand().await;
  let (status, body) = moved.put(TESTER.1, "no-such-node", "4", PATH, FILE).await;

  assert_eq!((status, body["code"].clone()), (StatusCode::NOT_FOUND, json!("not-found")), "{body}");
  assert!(moved.asked.reads.lock().unwrap().is_empty());
  assert!(moved.asked.puts.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_path_the_node_will_not_take_is_the_caller_s_bad_request() {
  let moved = stand().await;

  moved.refused_with(PutAnswer::Agent {
    code: "not-found".into(),
    message: MISSING.into(),
  });

  let (status, body) = moved.put(TESTER.1, NODE, "4", PATH, FILE).await;

  assert_eq!(
    (status, body["code"].clone()),
    (StatusCode::BAD_REQUEST, json!("bad-request")),
    "{body}"
  );
  assert!(body["error"].as_str().unwrap().contains(PATH), "{body}");
  assert!(body["error"].as_str().unwrap().contains(MISSING), "{body}");
}

#[tokio::test]
async fn bytes_the_agent_could_not_verify_are_a_failed_upstream_naming_the_mismatch() {
  let moved = stand().await;

  moved.refused_with(PutAnswer::Agent {
    code: "integrity".into(),
    message: UNVERIFIED.into(),
  });

  let (status, body) = moved.put(TESTER.1, NODE, "4", PATH, FILE).await;

  assert_eq!(
    (status, body["code"].clone()),
    (StatusCode::BAD_GATEWAY, json!("upstream-failed")),
    "{body}"
  );
  assert!(body["error"].as_str().unwrap().contains(UNVERIFIED), "{body}");
}

#[tokio::test]
async fn a_hub_that_refuses_the_token_is_a_failed_upstream_naming_the_hub() {
  let moved = stand().await;

  moved.refused_with(PutAnswer::Hub {
    status: 401,
    error: "unauthorized".into(),
  });

  let (status, body) = moved.put(TESTER.1, NODE, "4", PATH, FILE).await;

  assert_eq!(
    (status, body["code"].clone()),
    (StatusCode::BAD_GATEWAY, json!("upstream-failed")),
    "{body}"
  );
  assert!(body["error"].as_str().unwrap().contains("the hub refused the token"), "{body}");
}

#[tokio::test]
async fn a_file_the_node_does_not_hold_is_not_found_naming_its_path() {
  let moved = stand().await;

  moved.answered_with(TakeAnswer::Agent {
    code: "not-found".into(),
    message: NO_FILE.into(),
  });

  let (status, _, bytes) = moved.take(TESTER.1, NODE, "4", PATH).await;
  let body = moved.refusal(&bytes);

  assert_eq!((status, body["code"].clone()), (StatusCode::NOT_FOUND, json!("not-found")), "{body}");
  assert!(body["error"].as_str().unwrap().contains(PATH), "{body}");
}

#[tokio::test]
async fn the_rust_client_moves_one_file_each_way_as_the_caller_it_is_built_with() {
  let moved = stand().await;
  let client = NodeClient::new(&moved.stood.base, TESTER.1).unwrap();
  let written = client
    .upload_file(
      NODE,
      &UploadQuery {
        account: "4".into(),
        path: PATH.into(),
        total: FILE.len() as u64,
        checksum: CHECKSUM.into(),
      },
      FILE.to_vec(),
    )
    .await
    .unwrap();

  assert_eq!(written.node, NODE);
  assert_eq!(written.path, PATH);
  assert_eq!(written.total, FILE.len() as u64);
  assert_eq!(written.checksum, CHECKSUM);

  let (total, bytes) = client
    .download_file(
      NODE,
      &DownloadQuery {
        account: "4".into(),
        path: PATH.into(),
      },
    )
    .await
    .unwrap();
  let held = bytes.try_collect::<Vec<Vec<u8>>>().await.unwrap().concat();

  assert_eq!((total, held.as_slice()), (FILE.len() as u64, FILE));
}

/// The SHA-256 of `FILE` in lowercase hex, as a transfer here verifies it.
const FILE_SHA256: &str = "c2097f55f01fc297fc7f4acf21438123e06e4d409a818524428534e850642f4f";

/// `POST /nodes/{node}/file` with `FILE` and `checksum`, asked as the tester for account 4.
async fn put_here(moved: &Moved, node: &str, path: &str, checksum: &str) -> (StatusCode, Value) {
  let answer = moved
    .stood
    .client
    .post(format!("{}/nodes/{node}/file", moved.stood.base))
    .bearer_auth(TESTER.1)
    .query(&[
      ("account", "4"),
      ("path", path),
      ("total", &FILE.len().to_string()),
      ("checksum", checksum),
    ])
    .body(FILE.to_vec())
    .send()
    .await
    .unwrap();
  let status = answer.status();
  let text = answer.text().await.unwrap();

  (status, serde_json::from_str(&text).unwrap_or(Value::String(text)))
}

#[tokio::test]
async fn a_transfer_on_the_node_that_is_this_machine_is_made_here_and_verified() {
  let moved = stand().await;
  let user = std::env::var("USER").expect("the tests run under a named user");

  moved
    .stood
    .store()
    .add_node("desk-here", None, None, SshLogin::new("127.0.0.1", user.as_str()))
    .unwrap();
  moved.stood.store().set_callers("desk-here", Some(TESTER.0.into())).unwrap();

  let folder = tempfile::tempdir().unwrap();
  let path = folder.path().join("notes.txt").display().to_string();

  // Bytes that do not match their checksum are refused and leave nothing at the path.
  let (status, body) = put_here(&moved, "desk-here", &path, CHECKSUM).await;

  assert_eq!(status, StatusCode::BAD_GATEWAY, "{body}");
  assert!(!std::path::Path::new(&path).exists());
  assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 0, "no temporary file is left");

  let (status, body) = put_here(&moved, "desk-here", &path, FILE_SHA256).await;

  assert_eq!(status, StatusCode::OK, "{body}");
  assert_eq!(std::fs::read(&path).unwrap(), FILE);

  let (status, headers, bytes) = moved.take(TESTER.1, "desk-here", "4", &path).await;

  assert_eq!(status, StatusCode::OK);
  assert_eq!(headers["content-length"], FILE.len().to_string().as_str());
  assert_eq!(bytes, FILE);

  // A folder that is not there is the caller's bad request, and nothing standing at a path is not found.
  let missing = folder.path().join("none").join("notes.txt").display().to_string();
  let (status, _) = put_here(&moved, "desk-here", &missing, FILE_SHA256).await;

  assert_eq!(status, StatusCode::BAD_REQUEST);

  let (status, _, _) = moved
    .take(TESTER.1, "desk-here", "4", &folder.path().join("gone.txt").display().to_string())
    .await;

  assert_eq!(status, StatusCode::NOT_FOUND);
  assert!(moved.asked.puts.lock().unwrap().is_empty(), "no hub is asked for this machine");
  assert!(moved.asked.takes.lock().unwrap().is_empty());
}
