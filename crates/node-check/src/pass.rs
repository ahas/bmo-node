//! A node checked, every node checked, and each outcome written to its row in the store.

use std::collections::{HashMap, HashSet};

use futures::future::join_all;
use store::{Store, StoreError};

use crate::hub::{self, HubAnswer};
use crate::rows::{Hub, NodeRow, Target, check_row};
use crate::{Asking, Machine, Met, NodeCheck, NodeState, now_seconds, ssh};

/// One node checked, by its own login or by asking its own hub.
pub async fn check_node(machine: &Machine, node: &NodeRow) -> NodeCheck {
  let met = match node.target() {
    None => Met::new(NodeState::Error, "the row is missing a field its connection type needs"),
    Some(Target::Ssh(target)) => ssh::check(machine, &target).await,
    Some(Target::Hub { hub, agent }) => hub::ask(machine, &hub).await.state_of(&agent),
  };

  met.at(now_seconds())
}

/// What a pass came to: whether the list or any node's state moved, how many nodes it checked, and the
/// lines it has to say once — the first pass to find a removed agent attaching again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checked {
  pub changed: bool,
  pub checked: usize,
  pub notices: Vec<String>,
}

/// Every node checked at once, or the one named, and each outcome written to its row as it lands. A whole
/// pass asks every hub once, adds a node for each agent attached to a listed hub that none stands for yet —
/// past every agent a person removed, which stays out of the list and is said once — removes the node of
/// each agent a hub says has departed, and reads every hub node's state off its hub's answer. It leaves to
/// a check still out from another pass the hub or the node that check asks, and a hub node whose hub it so
/// left.
pub async fn check_nodes(
  store: &Store,
  machine: &Machine,
  only: Option<&str>,
) -> Result<Checked, StoreError> {
  if let Some(name) = only {
    let node = list(store)?.into_iter().find(|node| node.name == name);
    let mut changed = false;

    if let Some(node) = &node {
      changed = record(store, node, &check_node(machine, node).await)?;
    }

    return Ok(Checked {
      changed,
      checked: usize::from(node.is_some()),
      notices: Vec::new(),
    });
  }

  let mut hubs = Vec::new();
  let mut left = HashSet::new();

  for hub in store.hubs()? {
    let hub = Hub {
      url: hub.url,
      token_file: hub.token_file,
    };

    match machine.out.take(format!("hub {}", hub.url)) {
      Some(asking) => hubs.push((hub, asking)),
      None => {
        left.insert(hub.url);
      }
    }
  }

  let asked =
    join_all(hubs.iter().map(async |(hub, _)| (hub.url.clone(), hub::ask(machine, hub).await))).await;

  drop(hubs);

  let before = list(store)?.len();
  let mut removed = false;
  let mut notices = Vec::new();

  // In the hubs' order and each hub's own, which is the order the new nodes stand in.
  for (hub, answer) in &asked {
    for agent in answer.agents() {
      if let Some(first) = store.removed_agent(hub, agent)? {
        if first {
          notices.push(format!(
            "the removed agent {agent} on the hub {hub} is attaching again and stays off the list: register \
             it again to bring its node back"
          ));
        }

        continue;
      }

      add_agent(store, hub, agent, answer)?;
    }

    // An uninstalled agent's machine is gone, not down, so its node leaves the list.
    for agent in answer.departed() {
      removed |= store.remove_agent(hub, agent)?;
    }
  }

  let answers: HashMap<String, HubAnswer> = asked.into_iter().collect();
  let nodes = list(store)?;
  let listed = nodes.len();
  let taken: Vec<(&NodeRow, Asking)> = nodes
    .iter()
    .filter(|node| node.hub_agent().is_none_or(|(hub, _)| !left.contains(hub)))
    .filter_map(|node| Some((node, machine.out.take(format!("node {}", node.name))?)))
    .collect();
  let landed = join_all(taken.iter().map(async |(node, _)| {
    let answered = node.hub_agent().and_then(|(hub, agent)| Some((answers.get(hub)?, agent)));
    let check = match answered {
      Some((answer, agent)) => answer.state_of(agent).at(now_seconds()),
      None => check_node(machine, node).await,
    };

    record(store, node, &check)
  }))
  .await;
  let mut changed = removed || listed != before;

  for one in landed {
    changed |= one?;
  }

  Ok(Checked {
    changed,
    checked: taken.len(),
    notices,
  })
}

/// Every node as its check reads it, in the list's order.
fn list(store: &Store) -> Result<Vec<NodeRow>, StoreError> {
  Ok(store.nodes()?.iter().map(check_row).collect())
}

/// The hub node for an agent attached to a hub: where none stands for it yet, the node of the same machine
/// and of the same agent kind whose agent is not attached now follows it under its new name, else one is
/// added; its shell, its agent kind and its machine the ones the hub says.
fn add_agent(store: &Store, hub: &str, agent: &str, answer: &HubAnswer) -> Result<(), StoreError> {
  let kind = answer.agent_kind_of(agent);
  let machine = answer.machine_of(agent);
  let followed = match machine {
    Some(machine) => store.follow_agent(hub, agent, machine, kind, answer.agents())?,
    None => None,
  };

  if followed.is_none() {
    store.add_agent(hub, agent)?;
  }

  store.set_agent_shell(hub, agent, answer.shell_of(agent))?;
  store.set_agent_kind(hub, agent, kind)?;
  store.set_agent_machine(hub, agent, machine)
}

/// One check written to its node's row, unless the node was removed while the check was out; whether
/// its state or its detail moved.
fn record(store: &Store, node: &NodeRow, check: &NodeCheck) -> Result<bool, StoreError> {
  if !store.node_exists(&node.name)? {
    return Ok(false);
  }

  store.record_check(
    &node.name,
    &store::nodes::Checked {
      state: check.state,
      detail: check.detail.clone(),
      at: check.at,
    },
  )?;

  Ok(check.state != node.state || check.detail != node.detail)
}
