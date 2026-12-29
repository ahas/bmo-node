//! The two roads to a PC (docs/tools.md, 「The PC tool」): the hub's byte stream to a node's Jake, and an ssh login
//! to an ssh node.

use std::time::Duration;

use bmo_node_client::nodes::{
  ControlAnswer, ControlAsk, ControlLine, LoginShell, NodeKind, Target, Unanswered as Unsent,
};
use bmo_node_client::{CallError, ErrorCode, NodeClient};
use futures_util::{Stream, StreamExt};
use node_check::Machine;
use node_check::hub_stream::{self, AnswerLine, Unanswered};
use node_check::rows::{DEFAULT_SSH_PORT, Hub, SshTarget};
use node_check::talk::{Carrier, Talk, is_last};

use watching::PORT;

use crate::millis;

/// What the node service may take before a request is on its way, beside the wait for its answer: the login and the
/// relay's start.
const LOGIN_WAIT: Duration = Duration::from_secs(150);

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

  /// Sends `request` to the PC of `node` and answers the line that comes back within `wait`: a Jake node's over its
  /// hub, an ssh node's over the login the node service keeps to it.
  pub async fn ask(
    &self,
    machine: &Machine,
    nodes: &NodeClient,
    node: &str,
    request: &str,
    wait: Duration,
  ) -> Result<String, Unanswered> {
    match self {
      Self::Jake { hub, agent, .. } => hub_stream::ask(machine, hub, agent, PORT, request, wait).await,
      Self::Ssh(_) => kept(nodes, node, request, wait).await,
    }
  }

  /// The same call kept open, `request` its first line.
  pub async fn open(
    &self,
    machine: &Machine,
    nodes: &NodeClient,
    node: &str,
    request: &str,
  ) -> Result<Talk, Unanswered> {
    match self {
      Self::Jake { hub, agent, .. } => hub_stream::open(machine, hub, agent, PORT, request).await,
      Self::Ssh(_) => kept_open(nodes, node, request).await,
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

async fn kept(nodes: &NodeClient, node: &str, request: &str, wait: Duration) -> Result<String, Unanswered> {
  let ask = ControlAsk {
    request: request.to_owned(),
    wait_ms: millis(wait),
  };
  let answered = tokio::time::timeout(wait + LOGIN_WAIT, nodes.control(node, &ask))
    .await
    .map_err(|_| Unanswered::Ended("the node service did not answer in time".into()))?;

  match answered {
    Ok(ControlAnswer::Answered { answer }) => Ok(answer),
    Ok(ControlAnswer::Unanswered {
      unanswered: Unsent::Unreached,
      why,
    }) => Err(Unanswered::Unreached(why)),
    Ok(ControlAnswer::Unanswered {
      unanswered: Unsent::Ended,
      why,
    }) => Err(Unanswered::Ended(why)),
    Err(why) => Err(unsent(why)),
  }
}

/// What a failed call of the node service says of the request.
fn unsent(why: CallError) -> Unanswered {
  match why {
    // A refusal, or a service never reached, sent the PC nothing; any other failure may follow the sending.
    why @ CallError::Answered { .. } => Unanswered::Unreached(why.to_string()),
    CallError::Transport(why) if why.is_connect() => Unanswered::Unreached(why.to_string()),
    why => Unanswered::Ended(why.to_string()),
  }
}

async fn kept_open(nodes: &NodeClient, node: &str, request: &str) -> Result<Talk, Unanswered> {
  let first = ControlLine {
    line: request.to_owned(),
  };
  let (number, bytes) = tokio::time::timeout(LOGIN_WAIT, nodes.control_live(node, &first))
    .await
    .map_err(|_| Unanswered::Ended("the node service did not answer in time".into()))?
    .map_err(unsent)?;
  let (talk, carrier) = Talk::pair();

  tokio::spawn(carry(nodes.clone(), node.to_owned(), number, bytes, carrier));

  Ok(talk)
}

// Ends with the last line or once the talk is dropped, which closes the stream and so cuts the call.
async fn carry(
  nodes: NodeClient,
  node: String,
  number: String,
  bytes: impl Stream<Item = Result<Vec<u8>, CallError>>,
  carrier: Carrier,
) {
  let Carrier { mut said, heard } = carrier;
  let saying = async {
    while let Some(line) = said.recv().await {
      match nodes.control_live_say(&node, &number, &ControlLine { line }).await {
        Ok(()) => {}
        // The call is over, and its last line on the way.
        Err(why) if why.wire().is_some_and(|wire| wire.code == ErrorCode::NotFound) => {}
        Err(why) => {
          let _ = heard.send(Err(Unanswered::Ended(why.to_string())));
          return;
        }
      }
    }
  };
  let hearing = async {
    let mut bytes = std::pin::pin!(bytes);
    let mut lines = AnswerLine::default();
    let why = 'lost: {
      while let Some(piece) = bytes.next().await {
        let piece = match piece {
          Ok(piece) => piece,
          Err(why) => break 'lost Unanswered::Ended(why.to_string()),
        };
        let mut fed = piece.as_slice();

        loop {
          match lines.feed(fed) {
            Ok(Some(line)) => {
              let over = is_last(&line);

              if heard.send(Ok(line)).is_err() || over {
                return;
              }
            }
            Ok(None) => break,
            Err(why) => break 'lost why,
          }

          fed = &[];
        }
      }

      Unanswered::Ended("the stream closed before an answer".into())
    };
    let _ = heard.send(Err(why));
  };

  tokio::select! {
    () = saying => {}
    () = hearing => {}
  }
}
