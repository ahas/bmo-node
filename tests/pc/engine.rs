//! The control engine laid on a PC that answers without one: over a stand-in hub's exec and upload for a Jake
//! node, over an ssh stood in for and `pwsh` for an ssh node, and `lay.ps1` itself checking what arrived.

use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::body::Bytes;
use axum::extract::{Path as Named, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use bmo_node_client::nodes::{LoginShell, NodeKind, Target};
use flate2::read::GzDecoder;
use node_check::powershell::{encoded_command, packed_script};
use pc_tool::engine::{Mode, wanted};
use pc_tool::road::Road;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::net::{TcpStream, UnixListener};

use super::{Stage, Stream, answering};
use crate::node_exec::{HUB_TOKEN, out};
use crate::support::sse::frame;
use crate::support::ssh::ssh_doing;

const VERSION: &str = "abc123";

/// One upload: its path, checksum and bytes.
type Upload = (String, String, Vec<u8>);

/// What the stand-in hub holds of the engine, and what was asked of it for laying one.
#[derive(Clone, Default)]
pub struct Held {
  /// The files of the build held, by name; none where the hub has no build.
  files: Arc<Mutex<BTreeMap<String, Vec<u8>>>>,
  /// Whether a PC told to prepare holds the version whole already.
  whole: Arc<Mutex<bool>>,
  /// Every exec, its shell and its script.
  execs: Arc<Mutex<Vec<(String, String)>>>,
  /// Every upload.
  uploads: Arc<Mutex<Vec<Upload>>>,
}

fn sha256(bytes: &[u8]) -> String {
  Sha256::digest(bytes).iter().map(|byte| format!("{byte:02x}")).collect()
}

async fn list(State(held): State<Held>) -> Response {
  let files = held.files.lock().unwrap();

  if files.is_empty() {
    return StatusCode::NOT_FOUND.into_response();
  }

  let files: Vec<Value> = files
    .iter()
    .map(|(name, bytes)| json!({ "name": name, "size": bytes.len(), "sha256": sha256(bytes) }))
    .collect();

  axum::Json(json!({ "version": VERSION, "files": files })).into_response()
}

async fn file(State(held): State<Held>, Named(name): Named<String>) -> Response {
  match held.files.lock().unwrap().get(&name) {
    Some(bytes) => bytes.clone().into_response(),
    None => StatusCode::NOT_FOUND.into_response(),
  }
}

/// The script a command of the hub's exec carries packed.
fn unpacked(command: &str) -> String {
  let mut script = String::new();

  GzDecoder::new(STANDARD.decode(command.split('\'').nth(1).unwrap()).unwrap().as_slice())
    .read_to_string(&mut script)
    .unwrap();

  script
}

async fn exec(State(held): State<Held>, axum::Json(body): axum::Json<Value>) -> Response {
  let shell = body["shell"].as_str().unwrap().to_owned();
  let command = body["command"].as_str().unwrap();
  let script = if shell == "powershell" { unpacked(command) } else { command.to_owned() };
  let said = if shell == "linux" {
    "/mnt/c/laying\n"
  } else if script.contains("$mode = 'commit'") || script.contains("$mode = 'former'") {
    "@@laid\r\n"
  } else if *held.whole.lock().unwrap() {
    "@@whole\r\n"
  } else {
    "@@stage\tC:\\Users\\A B\\laying\r\n"
  };

  held.execs.lock().unwrap().push((shell, script));

  let frames = [out("stdout", said.as_bytes(), 1), frame("exit", json!({ "code": 0 }))];

  ([("content-type", "text/event-stream")], frames.concat()).into_response()
}

async fn upload(
  State(held): State<Held>,
  Query(query): Query<BTreeMap<String, String>>,
  body: Bytes,
) -> Response {
  held
    .uploads
    .lock()
    .unwrap()
    .push((query["path"].clone(), query["checksum"].clone(), body.to_vec()));

  ([("content-type", "text/event-stream")], frame("completed", json!({}))).into_response()
}

pub fn routes(held: Held) -> Router {
  Router::new()
    .route("/control-engine", get(list))
    .route("/control-engine/{name}", get(file))
    .route("/exec", post(exec))
    .route("/upload", post(upload))
    .with_state(held)
}

fn build(held: &Held, files: &[(&str, &[u8])]) {
  *held.files.lock().unwrap() =
    files.iter().map(|(name, bytes)| ((*name).to_owned(), bytes.to_vec())).collect();
}

fn code(code: &str) -> Value {
  json!({ "ok": false, "code": code, "message": format!("said {code}"), "did": 0 })
}

/// A stage whose hub holds a build and whose PC answers `first`, then `then`.
async fn stage(first: Value, then: Value) -> Stage {
  let stage = Stage::new(answering(then)).await;

  stage.hub.first.lock().unwrap().push_back(answering(first));
  build(&stage.hub.engine, &[("BMO-Specter-Link.exe", b"relay"), ("BMO-Specter.exe", b"engine")]);
  stage
}

#[tokio::test]
async fn a_pc_without_the_engine_has_it_laid_and_is_asked_the_same_once_more() {
  for lacking in ["engine-absent", "engine-outdated"] {
    let stage = stage(code(lacking), json!({ "ok": true, "did": 1 })).await;

    *stage.hub.engine.whole.lock().unwrap() = true;

    let answered = stage.look().await;
    let requests = stage.hub.requests.lock().unwrap();

    assert!(!answered.is_error, "{}", answered.text());
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0], requests[1]);
    assert_eq!(requests[0]["engine"], VERSION);
    assert_eq!(stage.hub.engine.execs.lock().unwrap().len(), 1);
  }
}

#[tokio::test]
async fn a_pc_still_without_the_engine_ends_the_call_with_its_reason() {
  let stage = stage(code("engine-absent"), code("engine-absent")).await;

  *stage.hub.engine.whole.lock().unwrap() = true;

  let answered = stage.look().await;

  assert!(
    answered.is_error && answered.text().contains("said engine-absent"),
    "{}",
    answered.text()
  );
  assert_eq!(stage.hub.requests.lock().unwrap().len(), 3);
}

#[tokio::test]
async fn an_agent_that_looks_for_the_relay_under_a_former_name_is_given_a_copy_and_asked_again() {
  let stage = stage(code("engine-absent"), json!({ "ok": true, "did": 1 })).await;

  stage.hub.first.lock().unwrap().push_back(answering(code("engine-absent")));
  *stage.hub.engine.whole.lock().unwrap() = true;

  let answered = stage.look().await;
  let requests = stage.hub.requests.lock().unwrap();
  let execs = stage.hub.engine.execs.lock().unwrap();
  let (_, copying) = execs.last().unwrap();

  assert!(!answered.is_error, "{}", answered.text());
  assert_eq!(requests.len(), 3);
  assert!(requests.iter().all(|request| *request == requests[0]));
  assert_eq!(execs.len(), 2);
  assert!(copying.contains("$mode = 'former'"), "{copying}");
  // The script removes the folder its stage names, so an empty one would take every version with it.
  assert!(copying.lines().any(|line| line.starts_with("$stage = '") && line.ends_with(".laying'")));
}

#[tokio::test]
async fn a_pc_still_outdated_once_laid_is_given_no_copy() {
  let stage = stage(code("engine-outdated"), code("engine-outdated")).await;

  *stage.hub.engine.whole.lock().unwrap() = true;

  assert!(stage.look().await.is_error);
  assert_eq!(stage.hub.requests.lock().unwrap().len(), 2);
  assert_eq!(stage.hub.engine.execs.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn a_hub_with_no_build_leaves_the_request_unversioned_and_says_why_nothing_was_laid() {
  let stage = Stage::new(answering(code("engine-absent"))).await;
  let answered = stage.look().await;

  assert!(answered.is_error && answered.text().contains("holds no build"), "{}", answered.text());
  assert!(stage.hub.requests.lock().unwrap()[0].get("engine").is_none());
  assert_eq!(stage.hub.requests.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn a_request_that_may_have_run_and_a_refusal_of_the_pc_s_own_are_never_sent_again() {
  for first in [Stream::Answering(Vec::new()), answering(code("signed-out")), answering(code("locked"))] {
    let stage = stage(code("engine-absent"), code("engine-absent")).await;

    *stage.hub.first.lock().unwrap() = [first.clone()].into();

    let answered = stage.look().await;

    assert!(answered.is_error);

    match first {
      Stream::Answering(pieces) if !pieces.is_empty() => {
        let said: Value = serde_json::from_str(&pieces[0]).unwrap();

        assert_eq!(answered.structured.unwrap()["code"], said["code"]);
      }
      _ => assert!(answered.text().contains("Whether any action ran is not known")),
    }

    assert_eq!(stage.hub.requests.lock().unwrap().len(), 1);
    assert!(stage.hub.engine.execs.lock().unwrap().is_empty());
  }
}

#[tokio::test]
async fn an_agent_inside_wsl_has_the_files_uploaded_to_the_linux_path_and_then_checked() {
  let stage = stage(code("engine-absent"), json!({ "ok": true })).await;

  stage.world.targets.lock().unwrap().get_mut("pc-four").unwrap().shell = Some(LoginShell::Posix);

  let answered = stage.look().await;

  assert!(!answered.is_error, "{}", answered.text());
  assert_eq!(
    *stage.hub.engine.uploads.lock().unwrap(),
    [
      ("/mnt/c/laying/BMO-Specter-Link.exe".to_owned(), sha256(b"relay"), b"relay".to_vec()),
      ("/mnt/c/laying/BMO-Specter.exe".to_owned(), sha256(b"engine"), b"engine".to_vec()),
    ]
  );

  let execs = stage.hub.engine.execs.lock().unwrap();
  let shells: Vec<&str> = execs.iter().map(|(shell, _)| shell.as_str()).collect();

  assert_eq!(shells, ["powershell", "linux", "powershell"]);
  assert_eq!(shlex::split(&execs[1].1).unwrap(), ["wslpath", "-u", "C:\\Users\\A B\\laying"]);
}

fn ssh_target(shell: LoginShell) -> Target {
  Target {
    node_name: "pc-four".into(),
    kind: NodeKind::Ssh,
    role: None,
    host: Some("h".into()),
    port: Some(22),
    user: Some("u".into()),
    key_path: None,
    shell: Some(shell),
    ssh_options: Vec::new(),
    ssh_args: Vec::new(),
    hub_id: None,
    hub_address: None,
    hub_token_file: None,
    agent_name: None,
    hub_variables: None,
  }
}

/// Makes `pc-four` an ssh node, its login the script `body` in `dir`, the one hub listed the stand-in.
fn over_ssh(stage: &mut Stage, dir: &Path, body: &str) {
  std::fs::write(dir.join("hub.env"), format!("JAKE_CONTROL_TOKEN={HUB_TOKEN}\n")).unwrap();
  stage.ground.machine = ssh_doing(dir, body);
  stage
    .world
    .targets
    .lock()
    .unwrap()
    .insert("pc-four".into(), ssh_target(LoginShell::Powershell));
  stage.world.hubs.lock().unwrap().push(
    json!({ "id": 1, "address": stage.url, "tokenFile": "~/hub.env", "label": null, "createdAt": 1 }),
  );
}

#[tokio::test]
async fn an_ssh_node_is_refused_to_another_account_before_ssh_starts_and_to_a_posix_login() {
  let mut stage = Stage::new(answering(json!({ "ok": true }))).await;
  let dir = tempfile::tempdir().unwrap();
  let started = dir.path().join("started");

  over_ssh(&mut stage, dir.path(), &format!("touch '{}'", started.display()));

  let refused = stage
    .call("other", "chat", json!({ "node": "pc-four", "actions": [{ "kind": "view" }] }))
    .await;

  assert!(refused.is_error && refused.text().contains("is not account 9's"), "{}", refused.text());

  stage
    .world
    .targets
    .lock()
    .unwrap()
    .insert("pc-four".into(), ssh_target(LoginShell::Posix));

  let posix = stage.look().await;

  assert!(posix.is_error && posix.text().contains("Windows PC alone"), "{}", posix.text());
  assert!(!started.exists());
}

/// Stands for ssh's forward: each socket a login names in `dir/forwards` is bound and carried to the port there.
async fn forwards(dir: PathBuf) {
  let mut bound = 0;

  loop {
    let named = std::fs::read_to_string(dir.join("forwards")).unwrap_or_default();

    for line in named.lines().skip(bound) {
      let (socket, port) = line.split_once(":127.0.0.1:").unwrap();
      let door = UnixListener::bind(socket).unwrap();
      let port: u16 = port.parse().unwrap();

      bound += 1;
      tokio::spawn(async move {
        let (mut stream, _) = door.accept().await.unwrap();
        let mut there = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        let _ = tokio::io::copy_bidirectional(&mut stream, &mut there).await;
      });
    }

    tokio::time::sleep(Duration::from_millis(10)).await;
  }
}

/// What the node service's control route answers where the PC answered `answer`.
fn carried(answer: Value) -> Value {
  json!({ "answer": answer.to_string() })
}

#[tokio::test]
async fn an_ssh_node_without_the_engine_is_sent_it_over_a_login_and_asked_again_through_the_node_service() {
  let mut stage = Stage::new(answering(json!({ "ok": true }))).await;
  let dir = tempfile::tempdir().unwrap();
  let at = dir.path().display().to_string();
  // Larger than one read of the script's, and no text.
  let engine: Vec<u8> = (0..200_000u32).map(|byte| (byte % 251) as u8).collect();

  over_ssh(
    &mut stage,
    dir.path(),
    &format!(
      "printf '%s\\n' \"$2\" >> '{at}/forwards'\nfor last; do :; done\nprintf '%s' \"$last\" | wc -c >> \
       '{at}/lengths'\nsocket=${{2%%:127.0.0.1:*}}\nwhile [ ! -S \"$socket\" ]; do sleep 0.02; done\n\
       export XDG_DATA_HOME='{at}'\neval \"exec pwsh ${{last#powershell }}\""
    ),
  );
  build(&stage.hub.engine, &[("BMO-Specter-Link.exe", b"relay"), ("BMO-Specter.exe", &engine)]);
  stage
    .world
    .control_answers
    .lock()
    .unwrap()
    .extend([carried(code("engine-absent")), carried(json!({ "ok": true, "did": 1 }))]);

  let forwarding = tokio::spawn(forwards(dir.path().to_owned()));
  let answered = tokio::time::timeout(Duration::from_secs(90), stage.look()).await.expect("answered");

  forwarding.abort();

  let control = dir.path().join("bmo/control");

  assert!(!answered.is_error, "{}", answered.text());
  assert_eq!(std::fs::read_to_string(control.join("current.txt")).unwrap(), VERSION);
  assert_eq!(std::fs::read(control.join(VERSION).join("BMO-Specter.exe")).unwrap(), engine);

  let controls = stage.world.controls.lock().unwrap();
  let [(node, first), (_, second)] = controls.as_slice() else {
    panic!("two requests, not {controls:?}");
  };
  let request: Value = serde_json::from_str(first["request"].as_str().unwrap()).unwrap();

  assert_eq!((node.as_str(), first), ("pc-four", second));
  assert_eq!(request["engine"], VERSION);
  assert!(first["waitMs"].as_u64().unwrap() >= 30_000, "{first}");

  // A cmd login shell takes no longer a command than this.
  let lengths = std::fs::read_to_string(dir.path().join("lengths")).unwrap();

  assert_eq!(lengths.lines().count(), 1);
  assert!(lengths.lines().all(|length| length.trim().parse::<u32>().unwrap() < 8_000), "{lengths}");
}

#[tokio::test]
async fn an_ssh_request_that_may_have_run_is_not_sent_again_and_one_never_sent_is_told_apart() {
  for (unanswered, told) in
    [("ended", "Whether any action ran is not known"), ("unreached", "nothing was sent")]
  {
    let mut stage = Stage::new(answering(json!({ "ok": true }))).await;
    let dir = tempfile::tempdir().unwrap();

    over_ssh(&mut stage, dir.path(), "exit 1");
    stage
      .world
      .control_answers
      .lock()
      .unwrap()
      .push(json!({ "unanswered": unanswered, "why": "the line was cut" }));

    let answered = stage.look().await;

    assert!(answered.is_error && answered.text().contains(told), "{}", answered.text());
    assert_eq!(stage.world.controls.lock().unwrap().len(), 1);
  }
}

#[tokio::test]
async fn lay_ps1_points_the_pc_at_a_version_only_once_every_file_holds_its_hash() {
  let stage = Stage::new(answering(json!({ "ok": true }))).await;
  let dir = tempfile::tempdir().unwrap();
  let control = dir.path().join("bmo/control");

  std::fs::write(dir.path().join("hub.env"), format!("JAKE_CONTROL_TOKEN={HUB_TOKEN}\n")).unwrap();
  std::fs::create_dir_all(control.join("older")).unwrap();
  std::fs::write(control.join("current.txt"), "older").unwrap();
  build(&stage.hub.engine, &[("BMO-Specter-Link.exe", b"relay"), ("BMO-Specter.exe", b"engine")]);

  let road = Road::of(
    "pc-four",
    crate::node_exec::hub_target("pc-four", &stage.url, "agent_w", LoginShell::Powershell),
  )
  .unwrap();
  let machine = node_check::Machine::new("ssh", dir.path());
  let engine = wanted(&machine, &road, stage.ground.nodes.as_ref().unwrap()).await.unwrap();
  let run = |mode: Mode<'_>| {
    Command::new("pwsh")
      .args(["-NoProfile", "-NonInteractive", "-EncodedCommand"])
      .arg(encoded_command(&packed_script(&engine.script("abc123.1.laying", mode))))
      .env("XDG_DATA_HOME", dir.path())
      .output()
      .unwrap()
  };
  let arrives = |bytes: &[u8]| {
    let prepared = run(Mode::Prepare);

    assert!(prepared.status.success(), "{prepared:?}");
    std::fs::write(control.join("abc123.1.laying/BMO-Specter-Link.exe"), b"relay").unwrap();
    std::fs::write(control.join("abc123.1.laying/BMO-Specter.exe"), bytes).unwrap();
    run(Mode::Commit)
  };
  let current = || std::fs::read_to_string(control.join("current.txt")).unwrap();
  let spoiled = arrives(b"engin3");

  assert!(!spoiled.status.success());
  assert_eq!(current(), "older");
  assert!(!control.join(VERSION).exists() && !control.join("abc123.1.laying").exists());

  let laid = arrives(b"engine");

  assert!(laid.status.success(), "{laid:?}");
  assert_eq!(current(), VERSION);
  assert!(!control.join("older").exists());

  let copied = run(Mode::Former);

  assert!(copied.status.success(), "{copied:?}");

  for name in ["BMO-PC-Control-Link.exe", "bmo-control-relay.exe"] {
    assert_eq!(std::fs::read(control.join(VERSION).join(name)).unwrap(), b"relay");
  }

  let prepared = run(Mode::Prepare);

  assert!(String::from_utf8_lossy(&prepared.stdout).contains("@@whole"), "{prepared:?}");
  assert_eq!(current(), VERSION);
}
