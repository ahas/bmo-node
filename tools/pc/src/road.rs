//! The two roads to a PC (docs/tools.md, 「The PC tool」): the hub's byte stream to a node's Jake, and an ssh login
//! to an ssh node.

use std::time::Duration;

use bmo_node_client::nodes::{LoginShell, NodeKind, Target};
use node_check::Machine;
use node_check::hub_stream::{self, Unanswered};
use node_check::rows::{DEFAULT_SSH_PORT, Hub, SshTarget};
use node_check::ssh_stream;

use crate::PORT;

/// How a PC is reached.
pub enum Road {
  /// The Jake attached as the node, the desktop app's or an installed one.
  Jake {
    hub: Hub,
    agent: String,
    /// The language of the agent's machine: `posix` for one that runs inside the PC's WSL.
    shell: Option<LoginShell>,
  },
  Ssh(SshTarget),
}

/// What is said of a node no Windows PC stands behind.
fn not_windows(node: &str, found: &str) -> String {
  format!(
    "The node {node} {found}. This tool works a Windows PC alone, over its ssh login or the Jake on it; a Jake \
     that is an older version offers no PC control either."
  )
}

impl Road {
  /// The road to the node `node` reads as, or why it has none.
  pub fn of(node: &str, target: Target) -> Result<Self, String> {
    let unnamed = || format!("the node {node} names no way to reach it");

    match target.kind {
      NodeKind::Hub => Ok(Self::Jake {
        hub: Hub {
          url: target.hub_address.ok_or_else(unnamed)?,
          token_file: target.hub_token_file.ok_or_else(unnamed)?,
        },
        agent: target.agent_name.ok_or_else(unnamed)?,
        shell: target.shell,
      }),
      NodeKind::Ssh if target.shell == Some(LoginShell::Powershell) => Ok(Self::Ssh(SshTarget {
        host: target.host.ok_or_else(unnamed)?,
        port: target.port.unwrap_or(DEFAULT_SSH_PORT),
        user: target.user.ok_or_else(unnamed)?,
        key_path: target.key_path,
      })),
      NodeKind::Ssh => Err(not_windows(node, "answers its ssh login in a POSIX shell")),
    }
  }

  /// Sends `request` to the PC and answers the line that comes back within `wait`.
  pub async fn ask(&self, machine: &Machine, request: &str, wait: Duration) -> Result<String, Unanswered> {
    match self {
      Self::Jake { hub, agent, .. } => hub_stream::ask(machine, hub, agent, PORT, request, wait).await,
      Self::Ssh(target) => ssh_stream::ask(machine, target, request, wait).await,
    }
  }

  /// Why a request has no answer, as the caller reads it.
  pub fn unanswered(&self, node: &str, why: Unanswered) -> String {
    match why {
      Unanswered::NotOffered => not_windows(
        node,
        "offers no PC control: its desktop app or Jake is not on Windows or is an older version",
      ),
      Unanswered::Absent => format!(
        "The PC {node} is off or its desktop app is closed, and no Jake runs on it: its agent is not \
         attached to its hub."
      ),
      Unanswered::Unreached(why) => {
        format!("The PC {node} could not be reached, and nothing was sent: {why}.")
      }
      Unanswered::Ended(why) => format!(
        "The call to {node} ended without an answer: {why}. Whether any action ran is not known: look at the \
         screen before doing any of them again."
      ),
    }
  }
}
