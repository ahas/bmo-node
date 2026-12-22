//! The node list and the hubs as the command prints them.

use policy::nodes::{NodeKind, Ownership};
use store::nodes::{Hub, Node};

/// A moment as the list writes it, in UTC; `-` for none.
pub fn clock(seconds: Option<i64>) -> String {
  seconds
    .and_then(|seconds| chrono::DateTime::from_timestamp(seconds, 0))
    .map_or_else(|| "-".to_owned(), |at| at.format("%Y-%m-%d %H:%M:%S UTC").to_string())
}

/// The hubs as the command prints them, one line each.
pub fn format_hub_list(hubs: &[Hub]) -> String {
  if hubs.is_empty() {
    return "(no hubs)".to_owned();
  }

  hubs
    .iter()
    .map(|hub| {
      let label = hub.label.as_deref().map(|label| format!(" ({label})")).unwrap_or_default();

      format!("hub {} {}{label}, token file {}", hub.id, hub.url, hub.token_file)
    })
    .collect::<Vec<_>>()
    .join("\n")
}

/// The list as the command prints it: one line a node, its state under it, and its detail under that where
/// there is one.
pub fn format_node_list(nodes: &[Node]) -> String {
  if nodes.is_empty() {
    return "(no nodes)".to_owned();
  }

  nodes
    .iter()
    .map(|node| {
      let credential = match node.kind {
        NodeKind::Ssh => format!("key {}", node.key_path.as_deref().unwrap_or("(ssh config)")),
        NodeKind::Hub => {
          format!("token file {}", node.token_file.as_deref().unwrap_or("(hub not listed)"))
        }
      };
      let reserved = node.role.as_deref().map(|role| format!(", {role} only")).unwrap_or_default();
      let callers = node
        .callers
        .as_deref()
        .map(|callers| format!(", runs by {callers}"))
        .unwrap_or_default();
      let personal = match (node.ownership, &node.account) {
        (Ownership::Shared, _) => String::new(),
        (Ownership::Personal, None) => ", personal".to_owned(),
        (Ownership::Personal, Some(account)) => format!(", personal to account {account}"),
      };
      let head = format!(
        "{} [{}] {} — {}, {credential}{reserved}{callers}{personal}",
        node.name,
        node.kind.name(),
        node.label,
        node.address()
      );
      let state = format!(
        "    {} · checked {} · last connected {}",
        node.state.name(),
        clock(node.checked_at),
        clock(node.connected_at)
      );

      match &node.detail {
        None => format!("{head}\n{state}"),
        Some(detail) => format!("{head}\n{state}\n    {detail}"),
      }
    })
    .collect::<Vec<_>>()
    .join("\n")
}
