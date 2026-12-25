//! The MCP server: the harness tools over one node service, each call made through the node client.

use bmo_app_mcp::{About, Server};
use bmo_node_client::NodeClient;
use schemars::generate::Contract;

use crate::tools::{NodeTool, tools};

/// What a harness does first with the server, as the OpenAPI document's `x-harness` states it.
pub const ENTRY: &str = "A harness asks node_target how to reach a node before it logs in, and node_machine \
  how loaded a machine is before it starts heavy work there.";

/// What the server tells a harness of itself when it starts.
const INSTRUCTIONS: &str = "Reads the machines reachable from here through one node service. List the nodes \
  with node_nodes and ask node_target how to reach one before logging in: its sshArgs open a batch SSH \
  login ahead of the command. Ask node_machine how loaded a machine is before starting heavy work there, \
  node_readings for its past figures and node_memory for who held its memory. node_check probes nodes now. \
  A refusal comes back as a tool error carrying the service's status, code and sentence.";

/// The server over the service the client reaches.
pub fn server(client: NodeClient) -> Server<NodeTool> {
  let about = About {
    name: "bmo-node",
    version: crate::VERSION,
    instructions: INSTRUCTIONS,
    input: || Contract::Serialize,
    output: || Contract::Serialize,
    missing: |name| format!("there is no tool {name}"),
  };

  Server::new(about, client, tools())
}
