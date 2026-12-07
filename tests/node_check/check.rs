//! A node's check against a hub and an OpenSSH stood in for (docs/nodes.md, 「How a node's state is
//! known」), and a pass writing what each check met through the rows it is handed.

use std::net::{Ipv4Addr, SocketAddr};
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse;
use axum::routing::get;
use node_check::hub::{self, HubAnswer};
use node_check::pass::{Checked, Joining, NodeRows, check_node, check_nodes};
use node_check::rows::{Hub, NodeRow};
use node_check::{Machine, Met, NodeCheck, NodeState};
use serde_json::{Value, json};
use tempfile::TempDir;

const TOKEN: &str = "secret-token-value";

/// A hub that answers its status the way the real one does, holding to the token it was given, and
/// counts how often it was asked.
struct StoodHub {
  url: String,
  status: Arc<Mutex<(StatusCode, Value)>>,
  asked: Arc<Mutex<usize>>,
}

impl StoodHub {
  async fn new(agents: &[&str]) -> Self {
    let status = Arc::new(Mutex::new((StatusCode::OK, attached(agents))));
    let asked = Arc::new(Mutex::new(0));
    let (answering, counting) = (status.clone(), asked.clone());
    let app = Router::new().route(
      "/status",
      get(move |headers: HeaderMap| async move {
        *counting.lock().unwrap() += 1;

        if headers.get("authorization").and_then(|value| value.to_str().ok())
          != Some(&format!("Bearer {TOKEN}"))
        {
          return (StatusCode::UNAUTHORIZED, axum::Json(json!({ "error": "unauthorized" })))
            .into_response();
        }

        let (code, body) = answering.lock().unwrap().clone();

        (code, axum::Json(body)).into_response()
      }),
    );
    let listener = tokio::net::TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());

    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

    Self { url, status, asked }
  }

  fn answer(&self, code: StatusCode, body: Value) {
    *self.status.lock().unwrap() = (code, body);
  }

  fn asked(&self) -> usize {
    *self.asked.lock().unwrap()
  }
}

// The status the hub answers with these agents attached.
fn attached(names: &[&str]) -> Value {
  json!({
    "run": "hub-1",
    "attached": !names.is_empty(),
    "agents": names.iter().map(|name| json!({ "name": name, "agentVersion": "0.1.0", "inFlight": [] })).collect::<Vec<_>>(),
  })
}

/// A home holding the hub's token file, and an OpenSSH that ends as it is told and keeps the
/// arguments it was started with.
struct Scratch {
  dir: TempDir,
}

impl Scratch {
  fn new() -> Self {
    let scratch = Self {
      dir: tempfile::tempdir().unwrap(),
    };

    scratch.token_file("JAKE_SECRET=other\nJAKE_CONTROL_TOKEN=\"secret-token-value\"\n");
    scratch.ssh(0, "");

    scratch
  }

  fn path(&self, name: &str) -> PathBuf {
    self.dir.path().join(name)
  }

  fn token_file(&self, text: &str) {
    std::fs::create_dir_all(self.path(".local/share/jake")).unwrap();
    std::fs::write(self.path(".local/share/jake/hub.env"), text).unwrap();
  }

  fn ssh(&self, code: i32, said: &str) {
    let script = format!(
      "#!/bin/sh\necho \"$@\" >> '{}'\nprintf '%s' '{said}' >&2\nexit {code}\n",
      self.path("ssh-args").display()
    );
    let path = self.path("ssh");

    std::fs::write(&path, script).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
  }

  fn logins(&self) -> Vec<String> {
    std::fs::read_to_string(self.path("ssh-args"))
      .unwrap_or_default()
      .lines()
      .map(str::to_owned)
      .collect()
  }

  fn machine(&self) -> Machine {
    Machine::new(self.path("ssh"), self.dir.path())
  }
}

fn ssh_row(name: &str, key: Option<&str>) -> NodeRow {
  NodeRow {
    name: name.into(),
    kind: "ssh".into(),
    host: Some("192.0.2.82".into()),
    port: Some(2222),
    user: Some("someone".into()),
    key_path: key.map(str::to_owned),
    agent: None,
    hub_url: None,
    token_file: None,
    state: NodeState::Unknown,
    detail: None,
  }
}

fn jake_row(name: &str, hub: &str, agent: &str) -> NodeRow {
  NodeRow {
    name: name.into(),
    kind: "hub".into(),
    host: None,
    port: None,
    user: None,
    key_path: None,
    agent: Some(agent.into()),
    hub_url: Some(hub.into()),
    token_file: Some("~/.local/share/jake/hub.env".into()),
    state: NodeState::Unknown,
    detail: None,
  }
}

async fn met(machine: &Machine, node: &NodeRow) -> Met {
  let check = check_node(machine, node).await;

  Met {
    state: check.state,
    detail: check.detail,
  }
}

#[tokio::test]
async fn a_key_named_but_missing_is_said_without_trying_the_login() {
  let scratch = Scratch::new();

  assert_eq!(
    met(&scratch.machine(), &ssh_row("pc-node", Some("~/.ssh/id_home"))).await,
    Met::new(NodeState::Error, "no key at ~/.ssh/id_home")
  );
  assert!(scratch.logins().is_empty());
}

#[tokio::test]
async fn an_ssh_node_is_one_batch_login_running_nothing_read_off_what_openssh_said() {
  let scratch = Scratch::new();

  std::fs::create_dir_all(scratch.path(".ssh")).unwrap();
  std::fs::write(scratch.path(".ssh/id_home"), "").unwrap();

  assert_eq!(
    met(&scratch.machine(), &ssh_row("pc-node", Some("~/.ssh/id_home"))).await,
    Met::connected()
  );

  let login = &scratch.logins()[0];

  assert!(login.starts_with("-o BatchMode=yes"));
  assert!(login.contains(&format!("-o IdentitiesOnly=yes -i {}", scratch.path(".ssh/id_home").display())));
  assert!(login.ends_with("-p 2222 someone@192.0.2.82 exit"));

  scratch.ssh(255, "someone@192.0.2.82: Permission denied (publickey).");
  assert_eq!(
    met(&scratch.machine(), &ssh_row("pc-node", None)).await,
    Met::new(NodeState::Auth, "someone@192.0.2.82: Permission denied (publickey).")
  );
}

#[tokio::test]
async fn its_agent_in_the_hub_s_list_is_connected() {
  let scratch = Scratch::new();
  let hub = StoodHub::new(&["agent_a", "alpha"]).await;

  assert_eq!(
    met(&scratch.machine(), &jake_row("agent-a", &hub.url, "agent_a")).await,
    Met::connected()
  );
}

#[tokio::test]
async fn its_agent_missing_from_the_hub_s_list_is_disconnected() {
  let scratch = Scratch::new();
  let hub = StoodHub::new(&["alpha"]).await;

  assert_eq!(
    met(&scratch.machine(), &jake_row("agent-a", &hub.url, "agent_a")).await,
    Met::new(NodeState::Disconnected, "the agent is not attached to its hub")
  );
}

#[tokio::test]
async fn a_status_with_no_agents_list_cannot_be_read() {
  let scratch = Scratch::new();
  let hub = StoodHub::new(&[]).await;

  hub.answer(StatusCode::OK, json!({ "attached": true, "agent": { "name": "agent_a" } }));

  assert_eq!(
    met(&scratch.machine(), &jake_row("agent-a", &hub.url, "agent_a")).await,
    Met::new(NodeState::Error, "the hub's status could not be read")
  );

  hub.answer(StatusCode::INTERNAL_SERVER_ERROR, json!({}));

  assert_eq!(
    met(&scratch.machine(), &jake_row("agent-a", &hub.url, "agent_a")).await,
    Met::new(NodeState::Error, "the hub answered 500")
  );
}

#[tokio::test]
async fn a_refused_token_a_silent_hub_and_an_unreadable_token_file_each_say_so_never_with_the_token() {
  let scratch = Scratch::new();
  let hub = StoodHub::new(&["agent_a"]).await;
  let machine = scratch.machine();
  let node = jake_row("agent-a", &hub.url, "agent_a");

  scratch.token_file("JAKE_CONTROL_TOKEN=wrong\n");
  let refused = met(&machine, &node).await;

  let silent_url = {
    let held = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();

    format!("http://{}", held.local_addr().unwrap())
  };
  scratch.token_file(&format!("JAKE_CONTROL_TOKEN={TOKEN}\n"));
  let silent = met(&machine, &jake_row("agent-a", &silent_url, "agent_a")).await;

  std::fs::remove_file(scratch.path(".local/share/jake/hub.env")).unwrap();
  let unread = met(&machine, &node).await;

  scratch.token_file("JAKE_OTHER=1\n");
  let empty = met(&machine, &node).await;

  assert_eq!(refused, Met::new(NodeState::Auth, "the hub refused the token (401)"));
  assert_eq!(silent.state, NodeState::Unreachable);
  assert_eq!(
    unread,
    Met::new(NodeState::Error, "the token file ~/.local/share/jake/hub.env cannot be read")
  );
  assert_eq!(
    empty,
    Met::new(
      NodeState::Error,
      "the token file ~/.local/share/jake/hub.env holds no JAKE_CONTROL_TOKEN"
    )
  );

  for one in [refused, silent, unread, empty] {
    assert!(!format!("{one:?}").contains(TOKEN));
  }
}

#[tokio::test]
async fn a_hub_s_answer_names_its_agents_or_what_its_nodes_met() {
  let scratch = Scratch::new();
  let stood = StoodHub::new(&["agent_a", "alpha"]).await;
  let answer = hub::ask(
    &scratch.machine(),
    &Hub {
      url: stood.url.clone(),
      token_file: "~/.local/share/jake/hub.env".into(),
    },
  )
  .await;

  assert_eq!(answer.agents(), ["agent_a", "alpha"]);
  assert_eq!(
    serde_json::to_value(&answer).unwrap(),
    json!({ "agents": ["agent_a", "alpha"], "departed": [], "windows": [], "desktop": [], "machines": {} })
  );
  // An answer handed back from another program, which names no departures for a hub without a record.
  assert_eq!(
    serde_json::from_value::<HubAnswer>(json!({ "agents": ["alpha"] })).unwrap().departed(),
    [] as [String; 0]
  );
  assert_eq!(
    serde_json::to_value(HubAnswer::Failed(Met::new(NodeState::Auth, "refused"))).unwrap(),
    json!({ "state": "auth", "detail": "refused" })
  );
}

/// The node list held in memory, written as a store writes it.
#[derive(Default)]
struct Rows {
  hubs: Vec<Hub>,
  nodes: Mutex<Vec<NodeRow>>,
  recorded: Mutex<Vec<(String, NodeCheck)>>,
}

impl NodeRows for Rows {
  type Error = std::convert::Infallible;

  async fn hubs(&self) -> Result<Vec<Hub>, Self::Error> {
    Ok(self.hubs.clone())
  }

  async fn list(&self) -> Result<Vec<NodeRow>, Self::Error> {
    Ok(self.nodes.lock().unwrap().clone())
  }

  async fn add_agent(&self, joining: &Joining<'_>) -> Result<(), Self::Error> {
    let (hub, agent) = (joining.hub, joining.agent);
    let mut nodes = self.nodes.lock().unwrap();

    if !nodes.iter().any(|node| node.jake() == Some((hub, agent))) {
      nodes.push(jake_row(&agent.replace('_', "-"), hub, agent));
    }

    Ok(())
  }

  async fn removed_agent(&self, _hub: &str, _agent: &str) -> Result<Option<bool>, Self::Error> {
    Ok(None)
  }

  async fn remove_agent(&self, hub: &str, agent: &str) -> Result<bool, Self::Error> {
    let mut nodes = self.nodes.lock().unwrap();
    let before = nodes.len();

    nodes.retain(|node| node.jake() != Some((hub, agent)));

    Ok(nodes.len() != before)
  }

  async fn exists(&self, name: &str) -> Result<bool, Self::Error> {
    Ok(self.nodes.lock().unwrap().iter().any(|node| node.name == name))
  }

  async fn record(&self, name: &str, check: &NodeCheck) -> Result<(), Self::Error> {
    let mut nodes = self.nodes.lock().unwrap();

    if let Some(node) = nodes.iter_mut().find(|node| node.name == name) {
      node.state = check.state;
      node.detail = check.detail.clone();
    }

    self.recorded.lock().unwrap().push((name.into(), check.clone()));

    Ok(())
  }
}

fn states(rows: &Rows) -> Vec<(String, NodeState)> {
  rows.nodes.lock().unwrap().iter().map(|node| (node.name.clone(), node.state)).collect()
}

#[tokio::test]
async fn a_whole_pass_asks_each_hub_once_stands_a_node_for_each_new_agent_and_says_whether_anything_moved()
{
  let scratch = Scratch::new();
  let hub = StoodHub::new(&["agent_a", "alpha"]).await;
  let rows = Rows {
    hubs: vec![Hub {
      url: hub.url.clone(),
      token_file: "~/.local/share/jake/hub.env".into(),
    }],
    nodes: Mutex::new(vec![ssh_row("pc-node", None)]),
    ..Rows::default()
  };
  let machine = scratch.machine();

  assert_eq!(
    check_nodes(&rows, &machine, None).await.unwrap(),
    Checked {
      changed: true,
      checked: 3,
      notices: Vec::new()
    }
  );
  assert_eq!(hub.asked(), 1);
  assert_eq!(
    states(&rows),
    [
      ("pc-node".to_owned(), NodeState::Connected),
      ("agent-a".to_owned(), NodeState::Connected),
      ("alpha".to_owned(), NodeState::Connected),
    ]
  );
  assert_eq!(
    check_nodes(&rows, &machine, None).await.unwrap(),
    Checked {
      changed: false,
      checked: 3,
      notices: Vec::new()
    }
  );

  hub.answer(StatusCode::OK, attached(&["alpha"]));
  assert!(check_nodes(&rows, &machine, None).await.unwrap().changed);
  assert_eq!(states(&rows)[1], ("agent-a".to_owned(), NodeState::Disconnected));
}

#[tokio::test]
async fn an_agent_its_hub_says_has_departed_leaves_the_list_and_is_told_apart_when_checked_alone() {
  let scratch = Scratch::new();
  let hub = StoodHub::new(&["alpha"]).await;
  let mut status = attached(&["alpha"]);
  status["departed"] = json!([{ "name": "agent_a", "departedAt": 1 }]);
  hub.answer(StatusCode::OK, status);
  let rows = Rows {
    hubs: vec![Hub {
      url: hub.url.clone(),
      token_file: "~/.local/share/jake/hub.env".into(),
    }],
    nodes: Mutex::new(vec![jake_row("agent-a", &hub.url, "agent_a"), jake_row("alpha", &hub.url, "alpha")]),
    ..Rows::default()
  };
  let machine = scratch.machine();

  assert_eq!(
    met(&machine, &jake_row("agent-a", &hub.url, "agent_a")).await,
    Met::new(NodeState::Disconnected, "the agent was uninstalled from its machine")
  );
  assert_eq!(
    check_nodes(&rows, &machine, None).await.unwrap(),
    Checked {
      changed: true,
      checked: 1,
      notices: Vec::new()
    }
  );
  assert_eq!(states(&rows), [("alpha".to_owned(), NodeState::Connected)]);
}

#[tokio::test]
async fn a_pass_for_one_node_checks_that_one_alone() {
  let scratch = Scratch::new();
  let hub = StoodHub::new(&["agent_a", "alpha"]).await;
  let rows = Rows {
    hubs: vec![Hub {
      url: hub.url.clone(),
      token_file: "~/.local/share/jake/hub.env".into(),
    }],
    nodes: Mutex::new(vec![ssh_row("pc-node", None), jake_row("agent-a", &hub.url, "agent_a")]),
    ..Rows::default()
  };

  assert_eq!(
    check_nodes(&rows, &scratch.machine(), Some("agent-a")).await.unwrap(),
    Checked {
      changed: true,
      checked: 1,
      notices: Vec::new()
    }
  );
  assert_eq!(
    states(&rows),
    [("pc-node".to_owned(), NodeState::Unknown), ("agent-a".to_owned(), NodeState::Connected)]
  );
  assert!(scratch.logins().is_empty());
}

#[test]
fn a_row_lacking_a_field_its_kind_needs_describes_no_target() {
  let mut row = ssh_row("pc-node", None);

  row.host = None;
  assert!(row.target().is_none());
  assert!(jake_row("agent-a", "http://hub", "agent_a").target().is_some());
}

#[tokio::test]
async fn a_pass_over_node_s_own_store_adds_the_hub_s_agents_and_writes_every_check_to_its_row() {
  let scratch = Scratch::new();
  let hub = StoodHub::new(&["agent_a"]).await;
  let store = store::Store::in_memory().unwrap();

  store.remove_hub(store.hubs().unwrap()[0].id).unwrap();
  store.add_hub(&hub.url, "~/.local/share/jake/hub.env", None).unwrap();
  store
    .add_node("pc-node", None, None, store::nodes::SshLogin::new("192.0.2.82", "someone"))
    .unwrap();

  assert_eq!(
    check_nodes(&store, &scratch.machine(), None).await.unwrap(),
    Checked {
      changed: true,
      checked: 2,
      notices: Vec::new()
    }
  );

  let nodes = store.nodes().unwrap();
  let read: Vec<(&str, NodeState)> = nodes.iter().map(|node| (node.name.as_str(), node.state)).collect();

  assert_eq!(read, [("pc-node", NodeState::Connected), ("agent-a", NodeState::Connected)]);
  assert!(
    nodes
      .iter()
      .all(|node| node.checked_at.is_some() && node.connected_at == node.checked_at)
  );
  assert_eq!(node_check::check_row(&nodes[1]).jake(), Some((hub.url.as_str(), "agent_a")));
  assert_eq!(
    check_nodes(&store, &scratch.machine(), None).await.unwrap(),
    Checked {
      changed: false,
      checked: 2,
      notices: Vec::new()
    }
  );
}

// A hub node a person removed keeps its agent out of the list (docs/nodes.md, 「What a node is」): a pass
// that finds the agent attaching adds nothing and says so once, and says nothing again after.
#[tokio::test]
async fn a_pass_keeps_a_removed_agent_off_the_list_while_it_attaches_and_says_so_once() {
  let scratch = Scratch::new();
  let hub = StoodHub::new(&["box"]).await;
  let store = store_on(&hub);

  let stood = check_nodes(&store, &scratch.machine(), None).await.unwrap();

  assert!(stood.notices.is_empty());
  assert_eq!(agents_of(&store), [("box".into(), Some("box".into()), "box".into())]);

  store.remove_node("box").unwrap();

  let again = check_nodes(&store, &scratch.machine(), None).await.unwrap();

  assert_eq!(again.notices.len(), 1, "{:?}", again.notices);
  assert!(again.notices[0].contains("box"), "{}", again.notices[0]);
  assert!(store.node("box").unwrap().is_none());

  let once_more = check_nodes(&store, &scratch.machine(), None).await.unwrap();

  assert!(once_more.notices.is_empty());
  assert!(store.node("box").unwrap().is_none());
}

// A hand registration is the one road back: the agent stands as the node it is registered under, and a
// later removal is again held out and told once (docs/nodes.md, 「What a node is」).
#[tokio::test]
async fn a_removed_agent_registered_again_by_hand_stands_and_a_second_removal_is_told_again() {
  let scratch = Scratch::new();
  let hub = StoodHub::new(&["box"]).await;
  let store = store_on(&hub);

  store.add_agent(&hub.url, "box").unwrap();
  store.remove_node("box").unwrap();
  store.add_hub_node("chosen", None, None, &hub.url, "box").unwrap();

  let pass = check_nodes(&store, &scratch.machine(), None).await.unwrap();

  assert!(pass.notices.is_empty());
  assert_eq!(agents_of(&store), [("chosen".into(), Some("box".into()), "chosen".into())]);

  store.remove_node("chosen").unwrap();

  let again = check_nodes(&store, &scratch.machine(), None).await.unwrap();

  assert_eq!(again.notices.len(), 1, "{:?}", again.notices);
  assert!(store.node("chosen").unwrap().is_none());
}

// A hub node's agent sent a leave through its hub (docs/nodes.md, 「Registering and changing a node」): the hub's
// `POST /leave` names the agent and carries the hub's token, and a refusal is said in the hub's own words.
#[tokio::test]
async fn a_leave_names_the_agent_to_its_hub_and_says_the_hub_s_refusal() {
  use axum::extract::Query;
  use axum::routing::post;

  let scratch = Scratch::new();
  let asked: Arc<Mutex<Vec<String>>> = Arc::default();
  let heard = asked.clone();
  let app = Router::new().route(
    "/leave",
    post(
      move |headers: HeaderMap, Query(query): Query<std::collections::HashMap<String, String>>| async move {
        let agent = query.get("agent").cloned().unwrap_or_default();

        heard.lock().unwrap().push(agent.clone());

        if headers.get("authorization").and_then(|value| value.to_str().ok())
          != Some(&format!("Bearer {TOKEN}"))
        {
          return (StatusCode::UNAUTHORIZED, axum::Json(json!({ "error": "unauthorized" })))
            .into_response();
        }

        if agent == "attached_one" {
          (StatusCode::OK, axum::Json(json!({ "ok": true, "agent": agent }))).into_response()
        } else {
          (
            StatusCode::CONFLICT,
            axum::Json(json!({ "ok": false, "reason": "no agent is attached" })),
          )
            .into_response()
        }
      },
    ),
  );
  let listener = tokio::net::TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).await.unwrap();
  let url = format!("http://{}", listener.local_addr().unwrap());

  tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

  let target = Hub {
    url: url.clone(),
    token_file: "~/.local/share/jake/hub.env".into(),
  };

  assert_eq!(hub::leave(&scratch.machine(), &target, "attached_one").await, Ok(()));
  assert_eq!(
    hub::leave(&scratch.machine(), &target, "gone_one").await,
    Err("the hub refused the leave of gone_one: no agent is attached".to_owned())
  );
  assert_eq!(*asked.lock().unwrap(), vec!["attached_one".to_owned(), "gone_one".to_owned()]);
}

// An agent offering PowerShell and no Linux shell is on a Windows host, and its node takes PowerShell (docs/nodes.md,
// 「What a row holds」); one offering a Linux shell takes a POSIX one.
#[tokio::test]
async fn a_hub_s_agent_offering_powershell_and_no_linux_shell_is_read_as_windows() {
  let scratch = Scratch::new();
  let stood = StoodHub::new(&[]).await;

  stood.answer(
    StatusCode::OK,
    json!({ "agents": [
      { "name": "win_a", "capabilities": ["exec:powershell", "exec:wsl", "transfer"] },
      { "name": "lin_a", "capabilities": ["exec:linux", "transfer"] }
    ] }),
  );

  let answer = hub::ask(
    &scratch.machine(),
    &Hub {
      url: stood.url.clone(),
      token_file: "~/.local/share/jake/hub.env".into(),
    },
  )
  .await;

  assert_eq!(answer.agents(), ["win_a", "lin_a"]);
  assert_eq!((answer.shell_of("win_a"), answer.shell_of("lin_a")), ("powershell", "posix"));
}

// An agent reporting its version under the desktop prefix is a desktop app's built-in one; every other
// agent, one the hub gives no version for included, is an installed one (docs/nodes.md, 「What a row
// holds」).
#[tokio::test]
async fn a_hub_s_agent_reporting_a_desktop_version_is_read_as_a_built_in_one() {
  let scratch = Scratch::new();
  let stood = StoodHub::new(&[]).await;

  stood.answer(
    StatusCode::OK,
    json!({ "agents": [
      { "name": "desk", "agentVersion": "desktop-1.4.0" },
      { "name": "box_wsl", "agentVersion": "1.4.0" },
      { "name": "older_agent" }
    ] }),
  );

  let answer = hub::ask(
    &scratch.machine(),
    &Hub {
      url: stood.url.clone(),
      token_file: "~/.local/share/jake/hub.env".into(),
    },
  )
  .await;

  assert_eq!(
    (
      answer.agent_kind_of("desk"),
      answer.agent_kind_of("box_wsl"),
      answer.agent_kind_of("older_agent"),
      answer.agent_kind_of("nowhere"),
    ),
    ("desktop", "installed", "installed", "installed")
  );
}

// The hub's status naming each agent's machine, as the real one does.
fn on_machines(agents: &[(&str, &str)]) -> Value {
  json!({ "agents": agents.iter().map(|(name, machine)| json!({ "name": name, "machine": machine })).collect::<Vec<_>>() })
}

// The same naming each agent's machine and the version it reports, so that a built-in agent's `desktop-`
// one tells it from an installed agent standing on the same machine.
fn on_versions(agents: &[(&str, &str, &str)]) -> Value {
  json!({
    "agents": agents
      .iter()
      .map(|(name, machine, version)| {
        json!({ "name": name, "machine": machine, "agentVersion": version })
      })
      .collect::<Vec<_>>()
  })
}

/// node's own store with the stood hub as its one hub.
fn store_on(hub: &StoodHub) -> store::Store {
  let store = store::Store::in_memory().unwrap();

  store.remove_hub(store.hubs().unwrap()[0].id).unwrap();
  store.add_hub(&hub.url, "~/.local/share/jake/hub.env", None).unwrap();

  store
}

fn agents_of(store: &store::Store) -> Vec<(String, Option<String>, String)> {
  store
    .nodes()
    .unwrap()
    .into_iter()
    .map(|node| (node.name, node.agent, node.label))
    .collect()
}

// A hub node follows its agent renamed on the same machine (docs/nodes.md, 「What a node is」): the node keeps its
// name, so an agent's home and an account's record naming it still do, and a label a person gave it stays.
#[tokio::test]
async fn a_pass_follows_an_agent_renamed_on_its_machine_and_keeps_the_node_s_name() {
  let scratch = Scratch::new();
  let hub = StoodHub::new(&[]).await;
  let store = store_on(&hub);

  hub.answer(StatusCode::OK, on_machines(&[("u60", "pc-1"), ("lab", "pc-2")]));
  check_nodes(&store, &scratch.machine(), None).await.unwrap();
  assert_eq!(store.node("u60").unwrap().unwrap().machine.as_deref(), Some("pc-1"));
  store
    .update_node(
      "lab",
      store::nodes::NodeChanges {
        label: Some("Lab bench".into()),
        ..Default::default()
      },
    )
    .unwrap();

  hub.answer(
    StatusCode::OK,
    on_machines(&[("u60-desk", "pc-1"), ("lab-two", "pc-2"), ("guest", "pc-3")]),
  );
  check_nodes(&store, &scratch.machine(), None).await.unwrap();

  assert_eq!(
    agents_of(&store),
    [
      ("u60".into(), Some("u60-desk".into()), "u60-desk".into()),
      ("lab".into(), Some("lab-two".into()), "Lab bench".into()),
      ("guest".into(), Some("guest".into()), "guest".into()),
    ]
  );
  assert!(store.nodes().unwrap().iter().all(|node| node.state == NodeState::Connected));
}

// An agent of another machine, or one whose old agent is still attached, is a node of its own.
#[tokio::test]
async fn an_agent_on_a_machine_whose_node_s_agent_is_still_attached_is_a_node_of_its_own() {
  let scratch = Scratch::new();
  let hub = StoodHub::new(&[]).await;
  let store = store_on(&hub);

  hub.answer(StatusCode::OK, on_machines(&[("box", "pc-1")]));
  check_nodes(&store, &scratch.machine(), None).await.unwrap();
  hub.answer(StatusCode::OK, on_machines(&[("box", "pc-1"), ("box-wsl", "pc-1")]));
  check_nodes(&store, &scratch.machine(), None).await.unwrap();

  assert_eq!(
    agents_of(&store),
    [
      ("box".into(), Some("box".into()), "box".into()),
      ("box-wsl".into(), Some("box-wsl".into()), "box-wsl".into())
    ]
  );
}

// A desktop app's built-in agent on the machine of an installed agent whose node is listed takes a node of
// its own, even while that installed agent has merely dropped off and holds the same fingerprint
// (docs/nodes.md, 「What a node is」).
#[tokio::test]
async fn a_built_in_agent_never_takes_the_node_of_an_installed_agent_that_only_dropped_off() {
  let scratch = Scratch::new();
  let hub = StoodHub::new(&[]).await;
  let store = store_on(&hub);

  hub.answer(StatusCode::OK, on_versions(&[("box_wsl", "pc-1", "1.4.0")]));
  check_nodes(&store, &scratch.machine(), None).await.unwrap();

  hub.answer(StatusCode::OK, on_versions(&[("box_desk", "pc-1", "desktop-1.4.0")]));
  check_nodes(&store, &scratch.machine(), None).await.unwrap();

  assert_eq!(
    agents_of(&store),
    [
      ("box-wsl".into(), Some("box_wsl".into()), "box_wsl".into()),
      ("box-desk".into(), Some("box_desk".into()), "box_desk".into()),
    ]
  );
  let dropped = store.node("box-wsl").unwrap().unwrap();

  assert_eq!(dropped.state, NodeState::Disconnected);
  assert_eq!(dropped.machine.as_deref(), Some("pc-1"));
  assert_eq!(store.node("box-desk").unwrap().unwrap().state, NodeState::Connected);
}

// An agent paired for another person on a machine whose node stands for one person's agent never takes that
// node, nor a person's pairing a node of the platform's: each joins as a node of its own, personal to the account
// its name says, and the first keeps its agent (docs/nodes.md, 「What a node is」).
#[tokio::test]
async fn an_agent_paired_for_another_account_on_a_machine_is_a_node_of_its_own() {
  let scratch = Scratch::new();
  let hub = StoodHub::new(&[]).await;
  let store = store_on(&hub);

  hub.answer(StatusCode::OK, on_machines(&[("u60", "pc-1"), ("lab", "pc-2")]));
  check_nodes(&store, &scratch.machine(), None).await.unwrap();
  hub.answer(StatusCode::OK, on_machines(&[("u70", "pc-1"), ("u80", "pc-2")]));
  check_nodes(&store, &scratch.machine(), None).await.unwrap();

  assert_eq!(
    agents_of(&store),
    [
      ("u60".into(), Some("u60".into()), "u60".into()),
      ("lab".into(), Some("lab".into()), "lab".into()),
      ("u70".into(), Some("u70".into()), "u70".into()),
      ("u80".into(), Some("u80".into()), "u80".into()),
    ]
  );
  let owned = |name: &str| {
    let node = store.node(name).unwrap().unwrap();

    (node.account, node.state)
  };

  assert_eq!(owned("u60"), (Some("60".into()), NodeState::Disconnected));
  assert_eq!(owned("lab"), (None, NodeState::Disconnected));
  assert_eq!(owned("u70"), (Some("70".into()), NodeState::Connected));
  assert_eq!(owned("u80"), (Some("80".into()), NodeState::Connected));
}

// An agent's machine fingerprint changes when a build reads the machine anew, as one that tells PCs cloned from one
// Windows image apart does: an agent standing for a node by its name keeps that node whatever fingerprint it
// brings, the node's machine is the one the hub says now, and no follow, across accounts or within one, moves a
// node or adds one (docs/nodes.md, 「What a node is」).
#[tokio::test]
async fn an_agent_whose_machine_fingerprint_changes_keeps_its_own_node() {
  let scratch = Scratch::new();
  let hub = StoodHub::new(&[]).await;
  let store = store_on(&hub);

  // Two people's PCs cloned from one image, named alike by the earlier build, and a shared machine's agent.
  hub.answer(
    StatusCode::OK,
    on_versions(&[("u67", "cloned", "desktop-1.0.0"), ("lab", "pc-old", "1.0.0")]),
  );
  check_nodes(&store, &scratch.machine(), None).await.unwrap();
  hub.answer(StatusCode::OK, on_versions(&[("u70", "cloned", "desktop-1.0.0")]));
  check_nodes(&store, &scratch.machine(), None).await.unwrap();

  hub.answer(
    StatusCode::OK,
    on_versions(&[
      ("u67", "pc-67", "desktop-1.1.0"),
      ("u70", "pc-70", "desktop-1.1.0"),
      ("lab", "pc-new", "1.1.0"),
    ]),
  );
  check_nodes(&store, &scratch.machine(), None).await.unwrap();

  assert_eq!(
    agents_of(&store),
    [
      ("u67".into(), Some("u67".into()), "u67".into()),
      ("lab".into(), Some("lab".into()), "lab".into()),
      ("u70".into(), Some("u70".into()), "u70".into()),
    ]
  );
  let standing = |name: &str| {
    let node = store.node(name).unwrap().unwrap();

    (node.account, node.machine, node.state)
  };

  assert_eq!(standing("u67"), (Some("67".into()), Some("pc-67".into()), NodeState::Connected));
  assert_eq!(standing("u70"), (Some("70".into()), Some("pc-70".into()), NodeState::Connected));
  assert_eq!(standing("lab"), (None, Some("pc-new".into()), NodeState::Connected));
  assert!(store.put_back_others().unwrap().is_empty());
}

// A personal node found standing for another account's agent, as a follow across accounts left it, is put back
// on the agent its own name says, its label with it, and the other agent joins as a node of its own at the next
// pass (docs/nodes.md, 「What a node is」).
#[tokio::test]
async fn a_personal_node_standing_for_another_account_s_agent_is_put_back_on_its_own() {
  let scratch = Scratch::new();
  let hub = StoodHub::new(&[]).await;
  let path = scratch.dir.path().join("nodes.db");
  let opened = |path: &std::path::Path| {
    let store = store::Store::open(path).unwrap();

    if let Some(seed) = store.hubs().unwrap().into_iter().find(|seeded| seeded.url != hub.url) {
      store.remove_hub(seed.id).unwrap();
      store.add_hub(&hub.url, "~/.local/share/jake/hub.env", None).unwrap();
    }

    store
  };

  let store = opened(&path);

  hub.answer(StatusCode::OK, on_machines(&[("u60", "pc-1")]));
  check_nodes(&store, &scratch.machine(), None).await.unwrap();
  drop(store);
  rusqlite::Connection::open(&path)
    .unwrap()
    .execute("UPDATE nodes SET agent = 'u70', label = 'u70' WHERE name = 'u60'", [])
    .unwrap();

  let store = opened(&path);

  assert_eq!(
    store.put_back_others().unwrap(),
    [("u60".to_owned(), "u70".to_owned(), "u60".to_owned())]
  );
  assert_eq!(agents_of(&store), [("u60".into(), Some("u60".into()), "u60".into())]);

  hub.answer(StatusCode::OK, on_machines(&[("u70", "pc-1")]));
  check_nodes(&store, &scratch.machine(), None).await.unwrap();

  assert_eq!(
    agents_of(&store),
    [
      ("u60".into(), Some("u60".into()), "u60".into()),
      ("u70".into(), Some("u70".into()), "u70".into())
    ]
  );
  assert!(store.put_back_others().unwrap().is_empty());
}

// The other way about: an installed agent takes no built-in agent's node either, so a machine's built-in
// agent keeps the row a person named it by.
#[tokio::test]
async fn an_installed_agent_never_takes_the_node_of_a_built_in_agent_that_only_dropped_off() {
  let scratch = Scratch::new();
  let hub = StoodHub::new(&[]).await;
  let store = store_on(&hub);

  hub.answer(StatusCode::OK, on_versions(&[("box_desk", "pc-1", "desktop-1.4.0")]));
  check_nodes(&store, &scratch.machine(), None).await.unwrap();
  store
    .update_node(
      "box-desk",
      store::nodes::NodeChanges {
        label: Some("Desk PC".into()),
        ..Default::default()
      },
    )
    .unwrap();

  hub.answer(StatusCode::OK, on_versions(&[("box_wsl", "pc-1", "1.4.0")]));
  check_nodes(&store, &scratch.machine(), None).await.unwrap();

  assert_eq!(
    agents_of(&store),
    [
      ("box-desk".into(), Some("box_desk".into()), "Desk PC".into()),
      ("box-wsl".into(), Some("box_wsl".into()), "box_wsl".into()),
    ]
  );
  assert_eq!(store.node("box-desk").unwrap().unwrap().state, NodeState::Disconnected);
  assert_eq!(store.node("box-wsl").unwrap().unwrap().state, NodeState::Connected);
}

// Both agents of one machine gone and their successors attached: each node follows the agent of its own
// kind, which is what an ordinary rename of either does.
#[tokio::test]
async fn each_agent_of_one_machine_follows_the_node_of_its_own_kind_across_a_rename() {
  let scratch = Scratch::new();
  let hub = StoodHub::new(&[]).await;
  let store = store_on(&hub);

  hub.answer(
    StatusCode::OK,
    on_versions(&[("box_wsl", "pc-1", "1.4.0"), ("box_desk", "pc-1", "desktop-1.4.0")]),
  );
  check_nodes(&store, &scratch.machine(), None).await.unwrap();

  // The built-in agent is asked about first, so a follow that did not weigh the kind would take the
  // installed agent's row, the node standing first in the list.
  hub.answer(
    StatusCode::OK,
    on_versions(&[("box_desk_two", "pc-1", "desktop-1.5.0"), ("box_wsl_two", "pc-1", "1.5.0")]),
  );
  check_nodes(&store, &scratch.machine(), None).await.unwrap();

  assert_eq!(
    agents_of(&store),
    [
      ("box-wsl".into(), Some("box_wsl_two".into()), "box_wsl_two".into()),
      ("box-desk".into(), Some("box_desk_two".into()), "box_desk_two".into()),
    ]
  );
}

// An attached agent registered by hand under a name of a person's choosing (docs/nodes.md, 「Registering and
// changing a node」): the hub is asked first, each refusal says the step past it, and the pass adds no second node.
#[tokio::test]
async fn an_attached_agent_is_registered_by_hand_and_what_cannot_stand_is_refused_with_the_step_past_it() {
  use node_server::hub_nodes::{HubNode, register};

  let scratch = Scratch::new();
  let hub = StoodHub::new(&[]).await;
  let store = store_on(&hub);
  let asked = |name: &str, agent: &str| HubNode {
    name: name.into(),
    label: Some("Desk PC".into()),
    role: None,
    hub: hub.url.clone(),
    agent: agent.into(),
  };
  let refusal = |error: store::StoreError| {
    let refused = error.refusal().unwrap().clone();

    (refused.code.as_str().to_owned(), refused.message)
  };

  hub.answer(StatusCode::OK, on_machines(&[("u60", "pc-1")]));

  let (code, said) = refusal(register(&store, &scratch.machine(), asked("desk", "u61")).await.unwrap_err());

  assert_eq!(code, "bad-field");
  assert!(said.contains("no agent named u61 attached") && said.contains("are u60"), "{said}");

  let unlisted = HubNode {
    hub: "http://127.0.0.1:9".into(),
    ..asked("desk", "u60")
  };
  let (code, said) = refusal(register(&store, &scratch.machine(), unlisted).await.unwrap_err());

  assert_eq!(code, "bad-field");
  assert!(said.contains("node hub add http://127.0.0.1:9"), "{said}");

  let node = register(&store, &scratch.machine(), asked("desk", "u60")).await.unwrap();

  assert_eq!(
    (node.name.as_str(), node.label.as_str(), node.agent.as_deref()),
    ("desk", "Desk PC", Some("u60"))
  );
  assert_eq!((node.account.as_deref(), node.machine.as_deref()), (Some("60"), Some("pc-1")));

  let (code, said) =
    refusal(register(&store, &scratch.machine(), asked("desk-2", "u60")).await.unwrap_err());

  assert_eq!(code, "conflict");
  assert!(
    said.contains("is the node desk already") && said.contains("node set desk --label"),
    "{said}"
  );

  check_nodes(&store, &scratch.machine(), None).await.unwrap();
  assert_eq!(agents_of(&store), [("desk".into(), Some("u60".into()), "Desk PC".into())]);

  hub.answer(StatusCode::INTERNAL_SERVER_ERROR, json!({}));

  let (code, said) =
    refusal(register(&store, &scratch.machine(), asked("other", "u62")).await.unwrap_err());

  assert_eq!(code, "upstream-failed");
  assert!(said.contains("could not be asked whether u62 is attached"), "{said}");
}
