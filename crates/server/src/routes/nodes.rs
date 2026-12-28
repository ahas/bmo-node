//! The nodes and the node checks (docs/api.md, 「Nodes」 and 「Node checks」): the list and one node, its
//! target, the registry's changes and the check, each publishing the node's own events.

use std::time::Duration;

use axum::Json;
use axum::body::Bytes;
use axum::extract::Path;
use axum::http::{HeaderMap, StatusCode, Uri};
use bmo_node_client::nodes::{
  ControlAnswer, ControlAsk, LoginShell, NewNode, Node, NodeChanges, NodeCheck, NodeCheckAsk, NodeKind,
  NodePage, NodeRemoveQuery, NodesQuery, RunningWork, Target, Unanswered as Unsent,
};
use node_check::hub_stream::Unanswered;
use node_check::pass::check_nodes;
use store::nodes::{DEFAULT_LOGIN_SHELL, DEFAULT_SSH_PORT, NodeChanges as StoreChanges, SshLogin};

use super::{Shared, node, settle};
use crate::Service;
use crate::console;
use crate::hub_nodes::{self, HubNode};
use crate::removal::{self, RemovalError};
use crate::reply::{Answer, Done, Made, Reply, body, query};
use crate::views;
use bmo_node_client::ErrorCode;

/// Every node as the routes answer it, in the list's order.
fn all(service: &Service) -> Result<Vec<Node>, Reply> {
  let now = store::now_seconds();

  Ok(service.store.nodes()?.iter().map(|node| service.node_view(node, now)).collect())
}

fn one_view(service: &Service, name: &str) -> Result<Node, Reply> {
  Ok(service.node_view(&node(service, name)?, store::now_seconds()))
}

/// The page of nodes after the one `after` names, at most `limit` of them.
fn page(nodes: Vec<Node>, asked: NodesQuery) -> Result<NodePage, Reply> {
  let start = match &asked.after {
    None => 0,
    Some(after) => {
      nodes
        .iter()
        .position(|node| node.name == *after)
        .ok_or_else(|| Reply::bad_request(format!("after names no listed node: {after}")))?
        + 1
    }
  };
  let limit = asked.limit.map_or(usize::MAX, |limit| limit as usize);
  let rest = nodes.len().saturating_sub(start);
  let items: Vec<Node> = nodes.into_iter().skip(start).take(limit).collect();

  Ok(NodePage {
    more: rest > items.len(),
    items,
  })
}

/// A node as a screen is answered it: what the panels draw, without how it is reached, who may run on it or what
/// its checks said.
fn for_screen(node: Node) -> Node {
  Node {
    hub_id: None,
    agent_name: None,
    machine: None,
    address: String::new(),
    credential: None,
    role: None,
    callers: Vec::new(),
    detail: None,
    checked_at: None,
    connected_at: None,
    up: false,
    ..node
  }
}

pub async fn list(service: Shared, headers: HeaderMap, uri: Uri) -> Answer<NodePage> {
  let asked: NodesQuery = query(&uri)?;
  let mut answered = page(all(&service)?, asked)?;

  if console::screen_role(&headers).is_some() {
    answered.items = answered.items.into_iter().map(for_screen).collect();
  }

  Ok(Json(answered))
}

pub async fn one(service: Shared, Path(name): Path<String>) -> Answer<Node> {
  Ok(Json(one_view(&service, &name)?))
}

pub async fn target(service: Shared, Path(name): Path<String>) -> Answer<Target> {
  Ok(Json(views::target(&node(&service, &name)?, &service.machine)?))
}

/// One request carried to the control engine of an ssh node's PC over the login kept to it. Every refusal comes
/// before anything is sent; after that the answer says how far the request got.
pub async fn control(service: Shared, Path(name): Path<String>, bytes: Bytes) -> Answer<ControlAnswer> {
  let asked: ControlAsk = body(&bytes)?;

  // A second line would be a request, or a stop, of its own on the connection every caller shares.
  if asked.request.contains(['\n', '\r']) {
    return Err(Reply::bad_field("request is one line, with no line break in it"));
  }

  let node = node(&service, &name)?;

  if node.kind != NodeKind::Ssh || LoginShell::of_code(&node.shell) != Some(LoginShell::Powershell) {
    return Err(Reply::bad_field(format!(
      "the node {name} is no ssh node whose login answers in PowerShell, the one kind whose PC is reached here"
    )));
  }

  let target = views::ssh_target(&node)?;
  let wait = Duration::from_millis(asked.wait_ms);
  let answered = match service.held.ask(&service.machine, &target, &asked.request, wait).await {
    Ok(answer) => ControlAnswer::Answered { answer },
    Err(Unanswered::Ended(why)) => ControlAnswer::Unanswered {
      unanswered: Unsent::Ended,
      why,
    },
    Err(Unanswered::Unreached(why)) => ControlAnswer::Unanswered {
      unanswered: Unsent::Unreached,
      why,
    },
    // Said of a hub's stream alone.
    Err(Unanswered::NotOffered | Unanswered::Absent) => ControlAnswer::Unanswered {
      unanswered: Unsent::Unreached,
      why: "the PC could not be reached".to_owned(),
    },
  };

  Ok(Json(answered))
}

pub async fn create(service: Shared, bytes: Bytes) -> Made<Node> {
  let asked: NewNode = body(&bytes)?;
  let node = match (asked.hub_address.clone(), asked.agent_name.clone()) {
    (None, None) => {
      let (Some(host), Some(user)) = (asked.host, asked.user) else {
        return Err(Reply::bad_field(
          "a new node takes host and user for an ssh node, or hubAddress and agentName for an agent attached to a \
           listed hub",
        ));
      };
      let login = SshLogin {
        host,
        port: asked.port.unwrap_or(DEFAULT_SSH_PORT),
        user,
        key_path: asked.key_path,
        shell: asked
          .shell
          .map_or_else(|| DEFAULT_LOGIN_SHELL.to_owned(), |shell| shell.name().to_owned()),
      };

      service.store.add_node(&asked.name, asked.label.as_deref(), asked.role, login)?
    }
    (Some(hub), Some(agent)) => {
      let ssh: Vec<&str> = [
        ("host", asked.host.is_some()),
        ("user", asked.user.is_some()),
        ("port", asked.port.is_some()),
        ("keyPath", asked.key_path.is_some()),
        ("shell", asked.shell.is_some()),
      ]
      .into_iter()
      .filter_map(|(field, given)| given.then_some(field))
      .collect();

      if !ssh.is_empty() {
        return Err(Reply::bad_field(format!(
          "{} belongs to an ssh node, and a hub node is reached through its hub: send hubAddress and agentName alone",
          ssh.join(", ")
        )));
      }

      let asked = HubNode {
        name: asked.name,
        label: asked.label,
        role: asked.role,
        hub,
        agent,
      };

      hub_nodes::register(&service.store, &service.machine, asked).await?
    }
    _ => {
      return Err(Reply::bad_field(
        "a hub node takes hubAddress and agentName together: the hub's control address as it is listed, and the \
         agent's name as the hub knows it",
      ));
    }
  };

  settle(&service)?;
  Ok((StatusCode::CREATED, Json(service.node_view(&node, store::now_seconds()))))
}

pub async fn change(
  service: Shared,
  Path(name): Path<String>,
  headers: HeaderMap,
  bytes: Bytes,
) -> Answer<Node> {
  let asked: NodeChanges = body(&bytes)?;
  let screen = console::screen_role(&headers).is_some();
  let reach = asked.role.is_some()
    || asked.host.is_some()
    || asked.user.is_some()
    || asked.port.is_some()
    || asked.key_path.is_some()
    || asked.shell.is_some();

  if screen && reach {
    return Err(Reply::new(
      ErrorCode::Forbidden,
      "a screen changes a node's label, ownership and account alone",
    ));
  }
  let changes = StoreChanges {
    label: asked.label,
    role: asked.role,
    ownership: asked.ownership,
    account: asked.account,
    host: asked.host,
    user: asked.user,
    port: asked.port,
    key_path: asked.key_path,
    shell: asked.shell.map(|shell| shell.name().to_owned()),
  };
  let node = service.store.update_node(&name, changes)?;

  settle(&service)?;

  // A run already on the node goes on on the login it went out on; this service keeps no run past its answer,
  // so every change says the branch any such run takes (docs/api.md, 「Nodes」).
  let changed = Node {
    running_work: Some(RunningWork::RunToEnd),
    ..service.node_view(&node, store::now_seconds())
  };

  Ok(Json(if screen { for_screen(changed) } else { changed }))
}

pub async fn remove(service: Shared, Path(name): Path<String>, uri: Uri) -> Done {
  let asked: NodeRemoveQuery = query(&uri)?;
  let node = service.store.node(&name)?.ok_or_else(|| Reply::no_node(&name))?;

  removal::remove(
    &service.store,
    &service.machine,
    service.relations.as_ref(),
    &node,
    asked.leave == Some(true),
  )
  .await
  .map_err(|why| match why {
    RemovalError::NoHub { url, .. } => {
      Reply::new(ErrorCode::Conflict, format!("no listed hub is at {url}"))
    }
    RemovalError::Leave(why) => Reply::new(ErrorCode::Conflict, why),
    RemovalError::Relations(why) => Reply::new(
      ErrorCode::UpstreamFailed,
      format!("The relations written for the node {name} could not be cleared, so it stays listed: {why}."),
    ),
    RemovalError::Gone => Reply::no_node(&name),
    RemovalError::Store(why) => why.into(),
  })?;

  settle(&service)?;
  Ok(StatusCode::NO_CONTENT)
}

/// The nodes named, or every node, checked now and written to their rows; then each as it stands.
pub async fn check(service: Shared, bytes: Bytes) -> Made<NodeCheck> {
  let asked: NodeCheckAsk = body(&bytes)?;

  for name in &asked.node_names {
    if !service.store.node_exists(name)? {
      return Err(Reply::bad_field(format!("nodeNames names no listed node: {name}")));
    }
  }

  if asked.node_names.is_empty() {
    check_nodes(&service.store, &service.machine, None).await?;
  } else {
    for name in &asked.node_names {
      check_nodes(&service.store, &service.machine, Some(name)).await?;
    }
  }

  settle(&service)?;

  let items = match asked.node_names.as_slice() {
    [] => all(&service)?,
    names => names.iter().filter_map(|name| one_view(&service, name).ok()).collect(),
  };

  Ok((StatusCode::CREATED, Json(NodeCheck { items })))
}
