//! The hosted tool `node-exec` (docs/tools.md): who may run a command on which node, and a command run on a
//! hub node through its hub, each against a stand-in of agency, the account service's relations, the node service
//! and the hub on one port.

mod approval;
mod call;
mod caller;
pub mod registration;
mod restart;
mod script;
mod secrets;

use crate::support::sse::frame;
use std::collections::HashMap;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use bmo_node_client::NodeClient;
use bmo_node_client::nodes::{LoginShell, NodeKind, Target};
use node_check::Machine;
use node_exec_tool::caller::{Agency, Owners, Session};
use node_exec_tool::{ENTRY, Ground, Handed};
use node_server::relations::Relations;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

/// The hub's control token in the stand-in's token file; no answer may carry it.
pub const HUB_TOKEN: &str = "hub-secret-token";

/// One exec the hub was asked: its agent, its bearer and its body.
pub type Exec = (Option<String>, Option<String>, Value);

/// One question the job service was asked, and the replies it holds.
pub type Asked = (Value, Vec<Value>);

/// The account service's token in the stand-in's token file.
pub const RELATIONS_TOKEN: &str = "relations-token";

/// One relation check the account service was asked: its bearer and its body.
pub type Checked = (Option<String>, Value);

/// What the stand-in holds and what it was asked.
#[derive(Clone, Default)]
pub struct World {
  /// The node service's watchings.
  pub watchings: crate::pc::standing::Watchings,
  /// Supervisors by name, each with its `ownerAccount`, which is null where the row stands under an
  /// organisation unit alone.
  pub supervisors: Arc<Mutex<HashMap<String, Value>>>,
  /// Agency's records of a person's node, each standing in the account service as its account's `owner` of the
  /// node.
  pub person_nodes: Arc<Mutex<Vec<Value>>>,
  /// Agency's records of a unit's node, each `unit` and `node`, standing as the unit's `owner` of the node.
  pub unit_nodes: Arc<Mutex<Vec<Value>>>,
  /// The accounts standing in each organisation unit, whom a unit's relation reaches.
  pub unit_members: Arc<Mutex<HashMap<i64, Vec<String>>>>,
  /// Relations written in the account service beside the owners agency's records stand as, each
  /// `(subject, relation, object)`.
  pub relations: Arc<Mutex<Vec<(String, String, String)>>>,
  /// The sender numbers the account service links to each account.
  pub senders: Arc<Mutex<HashMap<String, Vec<i64>>>>,
  /// The nodes the platform itself owns, which the stand-in answers `system:root` owns.
  pub system_nodes: Arc<Mutex<Vec<String>>>,
  /// The accounts that are platform administrators, whom the stand-in answers holding `admin` on every
  /// object, as the account service derives it.
  pub admins: Arc<Mutex<Vec<String>>>,
  /// Every relation check the account service was asked.
  pub checked: Arc<Mutex<Vec<Checked>>>,
  /// The nodes' workplace roots by node, under which a co-owned record's account has a root of its own.
  pub node_roots: Arc<Mutex<HashMap<String, String>>>,
  /// The query of every access read agency was asked.
  pub accessed: Arc<Mutex<Vec<HashMap<String, String>>>>,
  /// The Jake hubs the node service lists.
  pub hubs: Arc<Mutex<Vec<Value>>>,
  /// The nodes' targets by name.
  pub targets: Arc<Mutex<HashMap<String, Target>>>,
  /// The frames the hub's exec answers with.
  pub frames: Arc<Mutex<Vec<String>>>,
  /// Every exec the hub was asked.
  pub execs: Arc<Mutex<Vec<Exec>>>,
  /// Agency's jobs, each as its list answers one.
  pub jobs: Arc<Mutex<Vec<Value>>>,
  /// The job service's questions as asked, by number from 1, and the replies each holds.
  pub questions: Arc<Mutex<Vec<Asked>>>,
  /// What the node service's control route answers, one a request, the last one standing.
  pub control_answers: Arc<Mutex<Vec<Value>>>,
  /// Every request the control route was asked: its node and its body.
  pub controls: Arc<Mutex<Vec<(String, Value)>>>,
}

async fn ask(State(world): State<World>, axum::Json(body): axum::Json<Value>) -> Response {
  let mut questions = world.questions.lock().unwrap();
  let id = questions.len() as i64 + 1;
  let mut question = body.clone();

  question["id"] = json!(id);
  question["state"] = json!("open");
  questions.push((question.clone(), vec![]));

  (StatusCode::CREATED, axum::Json(question)).into_response()
}

async fn question(State(world): State<World>, Path(id): Path<usize>) -> Response {
  match world.questions.lock().unwrap().get(id - 1) {
    Some((question, _)) => axum::Json(question.clone()).into_response(),
    None => StatusCode::NOT_FOUND.into_response(),
  }
}

async fn replies(State(world): State<World>, Path(id): Path<usize>) -> Response {
  match world.questions.lock().unwrap().get(id - 1) {
    Some((_, replies)) => axum::Json(json!({ "items": replies, "more": false })).into_response(),
    None => StatusCode::NOT_FOUND.into_response(),
  }
}

pub fn out(stream: &str, bytes: &[u8], seq: i64) -> String {
  frame(stream, json!({ "seq": seq, "chunk": { "base64": STANDARD.encode(bytes) } }))
}

async fn person_nodes(State(world): State<World>) -> Response {
  axum::Json(json!({ "items": world.person_nodes.lock().unwrap().clone(), "more": false })).into_response()
}

async fn control(
  State(world): State<World>,
  Path(name): Path<String>,
  axum::Json(body): axum::Json<Value>,
) -> Response {
  world.controls.lock().unwrap().push((name, body));

  let mut answers = world.control_answers.lock().unwrap();
  let answer = if answers.len() > 1 { Some(answers.remove(0)) } else { answers.first().cloned() };

  match answer {
    Some(answer) => axum::Json(answer).into_response(),
    None => StatusCode::NOT_FOUND.into_response(),
  }
}

async fn hubs(State(world): State<World>) -> Response {
  axum::Json(json!({ "items": world.hubs.lock().unwrap().clone(), "more": false })).into_response()
}

/// Agency's read of a supervisor, whose label is its name said at length.
async fn supervisor(State(world): State<World>, Path(name): Path<String>) -> Response {
  match world.supervisors.lock().unwrap().get(&name) {
    Some(account) => {
      axum::Json(json!({ "name": name, "label": format!("The {name}"), "ownerAccount": account }))
        .into_response()
    }
    None => StatusCode::NOT_FOUND.into_response(),
  }
}

/// Agency's job list, narrowed by the checkout and the state.
async fn jobs(State(world): State<World>, Query(query): Query<HashMap<String, String>>) -> Response {
  let items: Vec<Value> = world
    .jobs
    .lock()
    .unwrap()
    .iter()
    .filter(|job| query.iter().all(|(key, value)| job[key] == json!(value)))
    .cloned()
    .collect();

  axum::Json(json!({ "items": items, "more": false })).into_response()
}

/// Agency's access read (agency's docs/api.md, 「person-nodes」), as far as the tool reads it: the account the
/// machine belongs to, the caller named as `agent`, its account a supervisor's, and that account's workplace root
/// where its record names the node co-owned and the node's root is set. The node is matched as its path segment
/// was written, undecoded, as agency matches it.
async fn access(
  State(world): State<World>,
  uri: axum::http::Uri,
  Query(query): Query<HashMap<String, String>>,
) -> Response {
  let name = uri.path().trim_start_matches("/nodes/").trim_end_matches("/access").to_owned();
  let on_node = |record: &&Value| record["node"] == json!(name);
  let records: Vec<Value> = world.person_nodes.lock().unwrap().iter().filter(on_node).cloned().collect();
  let owner = |record: &Value| node_exec_tool::caller::account(record.get("ownerAccount"));
  // The account the machine belongs to: the one whose record marks it its own machine, else its one owner.
  let machine_owner =
    records.iter().find(|record| record["own"] == json!(true)).and_then(owner).or_else(|| {
      match records.as_slice() {
        [only] => owner(only),
        _ => None,
      }
    });
  let agent = query.get("agent").cloned().unwrap_or_default();
  let supervisor = world.supervisors.lock().unwrap().get(&agent).cloned();
  let account = supervisor.as_ref().and_then(|one| node_exec_tool::caller::account(Some(one)));
  let co_owned = records
    .iter()
    .any(|record| record["coOwned"] == json!(true) && owner(record) == account);
  let root = world
    .node_roots
    .lock()
    .unwrap()
    .get(&name)
    .filter(|_| co_owned)
    .and_then(|node_root| Some(format!("{node_root}/accounts/{}", account.as_ref()?)));

  world.accessed.lock().unwrap().push(query);

  axum::Json(json!({ "node": name, "machineOwner": machine_owner, "agent": agent, "account": account, "root": root }))
    .into_response()
}

/// Whether the stand-in holds `subject` on `object` by `relation`: `owner` of a node agency's records name its
/// account on, or a unit its account stands in on, any relation written beside them, and `admin` held by the
/// platform's administrators, whom the account service derives.
fn holds(world: &World, subject: &str, relation: &str, object: &str) -> bool {
  let account = subject.strip_prefix("user:").unwrap_or_default().to_owned();
  let node = object.strip_prefix("agency/node:");
  let owns_by_record = node.is_some_and(|node| {
    relation == "owner"
      && (world.person_nodes.lock().unwrap().iter().any(|record| {
        record["node"] == json!(node)
          && node_exec_tool::caller::account(record.get("ownerAccount")).as_deref()
            == Some(account.as_str())
      }) || world.unit_nodes.lock().unwrap().iter().any(|record| {
        record["node"] == json!(node)
          && record["unit"].as_i64().is_some_and(|unit| {
            world
              .unit_members
              .lock()
              .unwrap()
              .get(&unit)
              .is_some_and(|members| members.contains(&account))
          })
      }))
  });
  let written =
    world
      .relations
      .lock()
      .unwrap()
      .contains(&(subject.to_owned(), relation.to_owned(), object.to_owned()));
  let admin = relation == "admin" && world.admins.lock().unwrap().contains(&account);

  owns_by_record || written || admin
}

/// The subjects the stand-in holds `relation` on `object` by: the owners agency's records stand as, the
/// platform's own subject for a node the platform owns, the administrators for `admin`, and the written
/// tuples. Users, then units, then `system:root`, as the account service answers them.
fn subjects_holding(world: &World, relation: &str, object: &str) -> Vec<String> {
  let mut users: Vec<String> = world
    .relations
    .lock()
    .unwrap()
    .iter()
    .filter(|(_, one, on)| one == relation && on == object)
    .map(|(subject, _, _)| subject.clone())
    .collect();
  let mut units = Vec::new();
  let mut system = Vec::new();

  if let (Some(node), "owner") = (object.strip_prefix("agency/node:"), relation) {
    users.extend(
      world
        .person_nodes
        .lock()
        .unwrap()
        .iter()
        .filter(|record| record["node"] == json!(node))
        .filter_map(|record| node_exec_tool::caller::account(record.get("ownerAccount")))
        .map(|account| format!("user:{account}")),
    );
    units.extend(
      world
        .unit_nodes
        .lock()
        .unwrap()
        .iter()
        .filter(|record| record["node"] == json!(node))
        .filter_map(|record| record["unit"].as_i64())
        .map(|unit| format!("unit:{unit}")),
    );

    if world.system_nodes.lock().unwrap().iter().any(|one| one == node) {
      system.push("system:root".to_owned());
    }
  }

  if relation == "admin" {
    users.extend(world.admins.lock().unwrap().iter().map(|account| format!("user:{account}")));
  }

  users.sort();
  users.dedup();
  units.sort();
  units.dedup();
  users.extend(units);
  users.extend(system);
  users
}

fn tuple_of(body: &Value) -> (String, String, String) {
  (
    body["subject"].as_str().unwrap_or_default().to_owned(),
    body["relation"].as_str().unwrap_or_default().to_owned(),
    body["object"].as_str().unwrap_or_default().to_owned(),
  )
}

/// The account service's relation check (`POST /relations/check`).
async fn check(
  State(world): State<World>,
  headers: HeaderMap,
  axum::Json(body): axum::Json<Value>,
) -> Response {
  let bearer = headers.get("authorization").and_then(|value| value.to_str().ok()).map(str::to_owned);
  let (subject, relation, object) = tuple_of(&body);

  world.checked.lock().unwrap().push((bearer, body.clone()));

  axum::Json(json!({ "allowed": holds(&world, &subject, &relation, &object) })).into_response()
}

/// The account service's batched check (`POST /relations/checks`): each answer in the order asked.
async fn checks(
  State(world): State<World>,
  headers: HeaderMap,
  axum::Json(body): axum::Json<Value>,
) -> Response {
  let bearer = headers.get("authorization").and_then(|value| value.to_str().ok()).map(str::to_owned);
  let asked = body["checks"].as_array().cloned().unwrap_or_default();

  world.checked.lock().unwrap().push((bearer, body.clone()));

  let allowed: Vec<bool> = asked
    .iter()
    .map(|one| {
      holds(
        &world,
        one["subject"].as_str().unwrap_or_default(),
        one["relation"].as_str().unwrap_or_default(),
        one["object"].as_str().unwrap_or_default(),
      )
    })
    .collect();

  axum::Json(json!({ "allowed": allowed })).into_response()
}

/// The account service's subjects read (`POST /relations/subjects`).
async fn subjects(State(world): State<World>, axum::Json(body): axum::Json<Value>) -> Response {
  let subjects = subjects_holding(
    &world,
    body["relation"].as_str().unwrap_or_default(),
    body["object"].as_str().unwrap_or_default(),
  );

  axum::Json(json!({ "subjects": subjects })).into_response()
}

/// `PUT /relations`: a tuple written stands, and one that stands already changes nothing.
async fn write_relation(State(world): State<World>, axum::Json(body): axum::Json<Value>) -> Response {
  let tuple = tuple_of(&body);
  let mut relations = world.relations.lock().unwrap();

  if !relations.contains(&tuple) {
    relations.push(tuple);
  }

  StatusCode::NO_CONTENT.into_response()
}

/// `DELETE /relations`: a tuple goes, and one that does not stand changes nothing.
async fn remove_relation(State(world): State<World>, axum::Json(body): axum::Json<Value>) -> Response {
  let tuple = tuple_of(&body);

  world.relations.lock().unwrap().retain(|one| *one != tuple);

  StatusCode::NO_CONTENT.into_response()
}

async fn target(State(world): State<World>, Path(name): Path<String>) -> Response {
  match world.targets.lock().unwrap().get(&name) {
    Some(target) => axum::Json(target.clone()).into_response(),
    None => (
      StatusCode::NOT_FOUND,
      axum::Json(json!({ "code": "not-found", "error": format!("no node {name}") })),
    )
      .into_response(),
  }
}

async fn exec(
  State(world): State<World>,
  Query(query): Query<HashMap<String, String>>,
  headers: HeaderMap,
  body: axum::Json<Value>,
) -> Response {
  let bearer = headers.get("authorization").and_then(|value| value.to_str().ok()).map(str::to_owned);

  world.execs.lock().unwrap().push((query.get("agent").cloned(), bearer, body.0));

  let stream = world.frames.lock().unwrap().concat();

  ([("content-type", "text/event-stream")], Body::from(stream)).into_response()
}

/// A hub standing for one command: it answers the exec with the stream's head and `frames`, says so on
/// `streaming`, and stops once `stop` is sent or dropped, closing its port and the command's connection in the
/// middle of the stream, as a hub process stopped there does.
pub struct HeldHub {
  pub url: String,
  pub addr: SocketAddr,
  pub streaming: oneshot::Receiver<()>,
  pub stop: oneshot::Sender<()>,
}

pub async fn held_hub(frames: String) -> HeldHub {
  let listener = tokio::net::TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).await.unwrap();
  let addr = listener.local_addr().unwrap();
  let (said, streaming) = oneshot::channel();
  let (stop, stopped) = oneshot::channel::<()>();

  tokio::spawn(async move {
    let (mut socket, _) = listener.accept().await.unwrap();
    let mut asked = Vec::new();
    let mut buffer = [0u8; 4096];

    // The whole request is read first, so closing leaves nothing unread that would reset the connection
    // before the frames are read.
    loop {
      let read = socket.read(&mut buffer).await.unwrap();

      if read == 0 {
        break;
      }

      asked.extend_from_slice(&buffer[..read]);

      let text = String::from_utf8_lossy(&asked).into_owned();
      let Some(head) = text.find("\r\n\r\n") else {
        continue;
      };
      let length = text[..head]
        .lines()
        .find_map(|line| {
          line.to_ascii_lowercase().strip_prefix("content-length:").map(|n| n.trim().to_owned())
        })
        .and_then(|length| length.parse::<usize>().ok())
        .unwrap_or(0);

      if asked.len() >= head + 4 + length {
        break;
      }
    }

    let head = "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ntransfer-encoding: chunked\r\n\r\n";
    let chunk = format!("{:x}\r\n{frames}\r\n", frames.len());

    socket.write_all(format!("{head}{chunk}").as_bytes()).await.unwrap();
    socket.flush().await.unwrap();
    let _ = said.send(());
    let _ = stopped.await;
    drop(socket);
    drop(listener);
  });

  HeldHub {
    url: format!("http://{addr}"),
    addr,
    streaming,
    stop,
  }
}

/// A hub node's target, reached through the stand-in's hub at `url` as the agent `agent`.
pub fn hub_target(node: &str, url: &str, agent: &str, shell: LoginShell) -> Target {
  Target {
    node_name: node.into(),
    kind: NodeKind::Hub,
    role: None,
    host: None,
    port: None,
    user: None,
    key_path: None,
    shell: Some(shell),
    ssh_options: Vec::new(),
    ssh_args: Vec::new(),
    hub_id: Some(1),
    hub_address: Some(url.into()),
    hub_token_file: Some("~/hub.env".into()),
    agent_name: Some(agent.into()),
    hub_variables: None,
  }
}

/// The stand-in standing, and the ground a call is answered over.
pub struct Stood {
  pub world: World,
  pub url: String,
  pub ground: Ground,
  /// The stand-in's data root's `env/`, each account's secrets under `users/`.
  pub env: std::path::PathBuf,
  _home: tempfile::TempDir,
}

/// A listener at `addr`. A port named again after its stand-in stopped may be held a moment by another socket of
/// the suite running beside it, so its bind is tried until the port comes free, for two seconds at most.
async fn bind(addr: SocketAddr) -> tokio::net::TcpListener {
  for _ in 0..100 {
    match tokio::net::TcpListener::bind(addr).await {
      Err(why) if why.kind() == std::io::ErrorKind::AddrInUse && addr.port() != 0 => {
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
      }
      bound => return bound.unwrap(),
    }
  }

  panic!("{addr} stayed held by another socket");
}

async fn senders(State(world): State<World>, Path(account): Path<String>) -> Response {
  let senders = world.senders.lock().unwrap().get(&account).cloned().unwrap_or_default();

  axum::Json(json!({ "senders": senders })).into_response()
}

/// The stand-in of agency, the account service, the node service and the hub over `world`, listening at
/// `addr`, a port of 0 taking a free one; the address it listens at, and its task, whose abort stops it and
/// closes its port.
pub async fn serve_at(world: &World, addr: SocketAddr) -> (SocketAddr, JoinHandle<()>) {
  let app = Router::new()
    .route("/person-nodes", get(person_nodes))
    .route("/supervisors/{name}", get(supervisor))
    .route("/jobs", get(jobs))
    .route("/nodes/{name}/access", get(access))
    .route("/users/{account}/senders", get(senders))
    .route("/relations/check", post(check))
    .route("/relations/checks", post(checks))
    .route("/relations/subjects", post(subjects))
    .route("/relations", put(write_relation).delete(remove_relation))
    .route("/nodes/{name}/target", get(target))
    .route("/nodes/{name}/control", post(control))
    .route("/hubs", get(hubs))
    .route("/exec", post(exec))
    .route("/questions", post(ask))
    .route("/questions/{id}", get(question))
    .route("/questions/{id}/replies", get(replies))
    .with_state(world.clone())
    .merge(world.watchings.routes());
  let listener = bind(addr).await;
  let addr = listener.local_addr().unwrap();

  (addr, tokio::spawn(async move { axum::serve(listener, app).await.unwrap() }))
}

pub async fn stood() -> Stood {
  let world = World::default();
  let (addr, _) = serve_at(&world, SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).await;
  let url = format!("http://{addr}");
  let home = tempfile::tempdir().unwrap();

  std::fs::write(home.path().join("hub.env"), format!("JAKE_CONTROL_TOKEN={HUB_TOKEN}\n")).unwrap();
  std::fs::write(home.path().join("relations.token"), format!("{RELATIONS_TOKEN}\n")).unwrap();

  let env = home.path().join("env");

  std::fs::create_dir(&env).unwrap();

  let ground = Ground {
    nodes: NodeClient::new(&url, "node-token"),
    agency: Ok(Agency::new(&url, "agency-token")),
    owners: Ok(Owners::new(Relations {
      url: url.clone(),
      token_file: home.path().join("relations.token"),
      key: None,
    })),
    secrets: Ok(env.clone()),
    machine: Machine::new("ssh", home.path()),
  };

  Stood {
    world,
    url,
    ground,
    env,
    _home: home,
  }
}

/// A session held by `holder`, with the grants named.
pub fn session(holder: &str, grants: &[&str]) -> Session {
  serde_json::from_value(json!({
    "holderName": holder,
    "grants": grants.iter().map(|resource| json!({ "resource": resource })).collect::<Vec<_>>(),
  }))
  .unwrap()
}

/// A call of the tool's entry by a session held by `holder`, with the grants named.
pub fn handed(holder: &str, grants: &[&str], arguments: Value) -> Handed {
  Handed {
    entry: ENTRY.into(),
    arguments,
    session: session(holder, grants),
  }
}

/// A call of the tool's entry by a job run at its item, held by `holder`: a worker-line session standing at a
/// checkout, whose commands are steps of the item the owner let run.
pub fn working(holder: &str, grants: &[&str], arguments: Value) -> Handed {
  let mut handed = handed(holder, grants, arguments);

  handed.session.labels = serde_json::from_value(json!({
    "line": "worker",
    "role": "coder",
    "checkout": "/work/one",
  }))
  .unwrap();

  handed
}

/// The stand-in with the node `pc-four`, account 4's, on a Windows host behind the agent `agent_w`, and the
/// supervisor `pc-agent` of account 4.
pub async fn owned() -> Stood {
  let stood = stood().await;
  let target = hub_target("pc-four", &stood.url, "agent_w", LoginShell::Powershell);

  stood.world.targets.lock().unwrap().insert("pc-four".into(), target);
  stood.world.supervisors.lock().unwrap().insert("pc-agent".into(), json!(4));
  stood
    .world
    .person_nodes
    .lock()
    .unwrap()
    .push(json!({ "ownerAccount": "4", "node": "pc-four", "setAt": 1 }));
  stood
}

/// The stand-in of `owned`, with the supervisor `house` of account 9 and account 9 designated onto `pc-four`
/// beside account 4, so both reach it.
pub async fn co_owned() -> Stood {
  let stood = owned().await;

  stood.world.supervisors.lock().unwrap().insert("house".into(), json!(9));
  stood.world.person_nodes.lock().unwrap().push(json!({
    "ownerAccount": "9",
    "node": "pc-four",
    "coOwned": true,
    "setAt": 2,
  }));
  stood
}
