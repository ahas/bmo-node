//! An agent attached to a listed hub registered by hand as a hub node (docs/nodes.md, 「Registering and changing a
//! node」): the hub asked first whether the agent is attached, then the node written, for the route and the command
//! alike.

use bmo_node_client::ErrorCode;
use node_check::Machine;
use node_check::hub::{self, HubAnswer};
use node_check::rows::Hub;
use store::nodes::Node;
use store::{Store, StoreError};

/// What a registration names: the node's key and label, its role, and the hub and agent it stands for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HubNode {
  pub name: String,
  pub label: Option<String>,
  pub role: Option<String>,
  pub hub: String,
  pub agent: String,
}

/// The agent registered as a hub node once its hub says it is attached, its shell, its agent kind and its
/// machine as the hub says them; refused, with the step past the refusal, where the hub is not listed,
/// cannot be asked or does not list the agent as attached, and where the store refuses the node.
pub async fn register(store: &Store, machine: &Machine, asked: HubNode) -> Result<Node, StoreError> {
  let Some(listed) = store.hub_at(&asked.hub)? else {
    return Err(StoreError::refused(
      ErrorCode::BadField,
      format!(
        "no hub is listed at {}: list it first with node hub add {} --token-file <path>",
        asked.hub, asked.hub
      ),
    ));
  };
  let hub = Hub {
    url: listed.url.clone(),
    token_file: listed.token_file.clone(),
  };
  let answer = hub::ask(machine, &hub).await;

  match &answer {
    HubAnswer::Failed(met) => {
      return Err(StoreError::refused(
        ErrorCode::UpstreamFailed,
        format!(
          "the hub at {} could not be asked whether {} is attached: {}",
          hub.url,
          asked.agent,
          met.detail.as_deref().unwrap_or(met.state.name())
        ),
      ));
    }
    HubAnswer::Attached { agents, .. } if !agents.contains(&asked.agent) => {
      return Err(StoreError::refused(
        ErrorCode::BadField,
        format!(
          "the hub at {} has no agent named {} attached: start the agent on its machine, or check the name it \
           attaches under; the agents attached now are {}",
          hub.url,
          asked.agent,
          if agents.is_empty() { "none".to_owned() } else { agents.join(", ") }
        ),
      ));
    }
    HubAnswer::Attached { .. } => {}
  }

  let node = store.add_hub_node(&asked.name, asked.label.as_deref(), asked.role, &hub.url, &asked.agent)?;

  store.set_agent_shell(&hub.url, &asked.agent, answer.shell_of(&asked.agent))?;
  store.set_agent_kind(&hub.url, &asked.agent, answer.agent_kind_of(&asked.agent))?;
  store.set_agent_machine(&hub.url, &asked.agent, answer.machine_of(&asked.agent))?;

  Ok(store.node(&node.name)?.unwrap_or(node))
}
