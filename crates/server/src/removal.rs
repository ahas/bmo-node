//! A node taken off the list, in the one order the command and the route share (docs/nodes.md): the leave
//! sent through its hub where one is asked, then the relations written for it, then its row.

use node_check::Machine;
use store::Store;
use store::nodes::Node;

use crate::relations::Relations;

/// Where a removal stopped. The node stays listed after each.
#[derive(Debug)]
pub enum RemovalError {
  /// A leave was asked and no hub is listed at the node's hub URL.
  NoHub {
    agent: String,
    url: String,
  },
  /// The hub did not take the leave.
  Leave(String),
  /// The relations written for the node could not be cleared.
  Relations(String),
  /// No node of the name was left to remove.
  Gone,
  Store(store::StoreError),
}

impl From<store::StoreError> for RemovalError {
  fn from(error: store::StoreError) -> Self {
    Self::Store(error)
  }
}

/// Removes the node. A hub node's agent is sent a leave first where `leave` asks it, since an agent still
/// attached would come back on the next pass; a node with no agent takes none.
pub async fn remove(
  store: &Store,
  machine: &Machine,
  relations: Option<&Relations>,
  node: &Node,
  leave: bool,
) -> Result<(), RemovalError> {
  if let (true, Some(agent), Some(url)) = (leave, node.agent.as_deref(), node.hub_url.as_deref()) {
    let hub = store.hub_at(url)?.ok_or_else(|| RemovalError::NoHub {
      agent: agent.to_owned(),
      url: url.to_owned(),
    })?;
    let hub = node_check::rows::Hub {
      url: hub.url,
      token_file: hub.token_file,
    };

    node_check::hub::leave(machine, &hub, agent)
      .await
      .map_err(|why| RemovalError::Leave(why.to_string()))?;
  }

  // The tuples this service wrote on the node's object go with it: its service users and the platform's own
  // owner, so a name taken up again by another machine carries none of them over. The owners agency wrote
  // for a person or a unit are agency's. Where the account service cannot be reached the removal is refused
  // and the node stays listed with its relations whole (docs/nodes.md, 「Who reaches a node」).
  if let Some(relations) = relations {
    relations
      .clear_node(&machine.http_to(&relations.check_address()), &node.name)
      .await
      .map_err(RemovalError::Relations)?;
  }

  if !store.remove_node(&node.name)? {
    return Err(RemovalError::Gone);
  }

  Ok(())
}
