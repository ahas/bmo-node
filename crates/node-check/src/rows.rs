//! A node row as a check reads it, and the target it describes.

use policy::nodes::NodeKind;
use store::nodes::Node;

use crate::NodeState;

/// The port an ssh row that names none is logged in to.
pub const DEFAULT_SSH_PORT: u16 = 22;

/// The parts of a node row a check reads, named as the store hands them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeRow {
  pub name: String,
  pub kind: String,
  pub host: Option<String>,
  pub port: Option<u16>,
  pub user: Option<String>,
  pub key_path: Option<String>,
  pub agent: Option<String>,
  pub hub_url: Option<String>,
  /// A hub node's hub's token file.
  pub token_file: Option<String>,
  pub state: NodeState,
  pub detail: Option<String>,
}

/// A node as its check reads it.
pub fn check_row(node: &Node) -> NodeRow {
  NodeRow {
    name: node.name.clone(),
    kind: node.kind.name().to_owned(),
    host: node.host.clone(),
    port: node.port.and_then(|port| u16::try_from(port).ok()),
    user: node.user.clone(),
    key_path: node.key_path.clone(),
    agent: node.agent.clone(),
    hub_url: node.hub_url.clone(),
    token_file: node.token_file.clone(),
    state: node.state,
    detail: node.detail.clone(),
  }
}

/// An ssh node's login.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SshTarget {
  pub host: String,
  pub port: u16,
  pub user: String,
  pub key_path: Option<String>,
}

/// A hub: where its control address is, and the file holding its token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hub {
  pub url: String,
  pub token_file: String,
}

/// What a node is reached by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
  Ssh(SshTarget),
  Hub { hub: Hub, agent: String },
}

impl NodeRow {
  /// The target the row describes, or none where it lacks a field its kind needs.
  pub fn target(&self) -> Option<Target> {
    if self.is_hub() {
      return Some(Target::Hub {
        hub: Hub {
          url: self.hub_url.clone()?,
          token_file: self.token_file.clone()?,
        },
        agent: self.agent.clone()?,
      });
    }

    Some(Target::Ssh(SshTarget {
      host: self.host.clone()?,
      port: self.port.unwrap_or(DEFAULT_SSH_PORT),
      user: self.user.clone()?,
      key_path: self.key_path.clone(),
    }))
  }

  /// Whether the row is a hub node's, reached through its hub.
  fn is_hub(&self) -> bool {
    self.kind == NodeKind::Hub.name()
  }

  /// The hub and agent of a hub node's row, where it names both.
  pub fn hub_agent(&self) -> Option<(&str, &str)> {
    self.is_hub().then_some(())?;

    Some((self.hub_url.as_deref()?, self.agent.as_deref()?))
  }
}
