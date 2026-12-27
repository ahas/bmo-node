//! The hosted tool `pc` (docs/tools.md): one entry, `bmo/pc`, which hands a list of actions to the desktop app
//! on a person's PC, for a caller whose account owns the node, and answers what the app answers, its pictures
//! handed over or read by sight. The road is the hub's byte stream to a port the app serves inside its own
//! process.

mod answer;
pub mod controller;
pub mod look;
mod yes;

use std::path::Path;
use std::process::ExitCode;
use std::time::Duration;

use bmo_node_client::NodeClient;
use bmo_node_client::nodes::NodeKind;
use node_check::Machine;
use node_check::hub_stream::{Unanswered, ask};
use node_check::rows::Hub;
pub use node_exec_tool::Answer;
use node_exec_tool::call::services;
use node_exec_tool::caller::{Agency, Owners, Session, judge, named_node};
use node_exec_tool::key::unit_key;
use node_exec_tool::receiver::Receiver;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::answer::{Wanted, made};
use crate::controller::{Controller, named};
use crate::look::Eye;
use crate::yes::Said;

/// The entry this executable answers, as its manifest declares it.
pub const ENTRY: &str = "bmo/pc";

/// The port of the PC the desktop app serves this tool's requests on.
pub const PORT: u16 = 7575;

/// The version of the request the app reads.
const VERSION: u32 = 1;

const WAIT_MS: u64 = 30_000;
const WAIT_MS_MOST: u64 = 600_000;

/// What the app may take beyond the waits asked of it before the call gives it up.
const MARGIN: Duration = Duration::from_secs(120);

/// One call handed by the tool host.
#[derive(Debug, Deserialize)]
pub struct Handed {
  #[serde(default)]
  pub entry: String,
  #[serde(default)]
  pub arguments: Value,
  #[serde(default)]
  pub session: Session,
}

/// The entry's arguments.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Ask {
  #[serde(default)]
  node: Option<String>,
  #[serde(default)]
  account: Option<Value>,
  actions: Vec<Value>,
  #[serde(default)]
  wait_ms: Option<u64>,
  /// What to find on a screen whose controls the PC does not report.
  #[serde(default)]
  question: Option<String>,
}

impl Ask {
  fn wait_ms(&self) -> u64 {
    self.wait_ms.unwrap_or(WAIT_MS).min(WAIT_MS_MOST)
  }

  /// The longest the answer is waited for: every wait the request may make, for the screen or for a held
  /// window, and the margin.
  fn deadline(&self) -> Duration {
    let may_wait =
      |action: &&Value| matches!(action["kind"].as_str(), Some("wait" | "window" | "open" | "approve"));
    let waits = 1 + self.actions.iter().filter(may_wait).count();

    MARGIN + Duration::from_millis(self.wait_ms()) * u32::try_from(waits).unwrap_or(u32::MAX)
  }
}

/// What a call reaches: the node service, agency, the account service's relations, the vision unit, the
/// receiver and this machine's hub requests and home. A part that could not be read is the reason a call needing it is refused.
pub struct Ground {
  pub nodes: Result<NodeClient, String>,
  pub agency: Result<Agency, String>,
  pub owners: Result<Owners, String>,
  pub eye: Result<Eye, String>,
  pub receiver: Result<Receiver, String>,
  pub machine: Machine,
}

impl Ground {
  /// The services as the data root's configuration names them, each called under the unit's key where the data
  /// root holds one, else under its token.
  pub fn read(data_root: &Path) -> Self {
    let (nodes, owners) = services(data_root, unit_key(data_root));

    Self {
      nodes,
      agency: Agency::read(data_root),
      owners,
      eye: Eye::of_machine(data_root),
      receiver: Receiver::read(data_root),
      machine: Machine::local(),
    }
  }

  fn unrooted() -> Self {
    let why = "the call's environment names no BMO_DATA_DIR".to_owned();

    Self {
      nodes: Err(why.clone()),
      agency: Err(why.clone()),
      owners: Err(why.clone()),
      eye: Err(why.clone()),
      receiver: Err(why),
      machine: Machine::local(),
    }
  }
}

/// The call this process was handed, answered on standard output.
pub async fn run_call() -> ExitCode {
  node_exec_tool::call::run_call(async |handed: Handed, data_root| {
    let ground = data_root.map_or_else(Ground::unrooted, Ground::read);

    answer(&handed, &ground).await
  })
  .await
}

/// The entry asked for, answered over `ground`: the node named, the caller judged on it and named, then the
/// node read and the request sent to its app.
pub async fn answer(handed: &Handed, ground: &Ground) -> Answer {
  if handed.entry != ENTRY {
    return Answer::refusal(format!("this executable holds no entry {}", handed.entry));
  }

  let asked = match serde_json::from_value::<Ask>(handed.arguments.clone()) {
    Ok(asked) if asked.actions.is_empty() => {
      return Answer::refusal("actions names at least one action");
    }
    Ok(asked) => asked,
    Err(why) => return Answer::refusal(format!("the arguments are not the shape this tool takes: {why}")),
  };
  let agency = ground.agency.as_ref();
  let node = match named_node(asked.node.as_deref(), asked.account.as_ref(), agency).await {
    Ok(node) => node,
    Err(why) => return Answer::refusal(why),
  };

  let reached = match judge(&handed.session, &node, agency, ground.owners.as_ref()).await {
    Ok(reached) => reached,
    Err(why) => return Answer::refusal(why),
  };

  let controller = match named(&handed.session, agency).await {
    Ok(controller) => controller,
    Err(why) => return Answer::refusal(why),
  };
  let said = Said {
    role: controller.role,
    account: &reached.account,
    receiver: ground.receiver.as_ref(),
    owners: ground.owners.as_ref(),
  };
  let actions = match said.checked(&asked.actions).await {
    Ok(actions) => actions,
    Err(why) => return Answer::refusal(why),
  };

  let asked = Ask { actions, ..asked };
  let wanted = Wanted {
    reads_pictures: handed.session.labels.reads.iter().any(|one| one == "image"),
    question: asked.question.as_deref(),
  };

  sent(&node, &asked, &controller, &wanted, ground).await
}

/// The request sent to the app on `node`, and its answer.
async fn sent(
  node: &str,
  asked: &Ask,
  controller: &Controller,
  wanted: &Wanted<'_>,
  ground: &Ground,
) -> Answer {
  let nodes = match &ground.nodes {
    Ok(nodes) => nodes,
    Err(why) => return Answer::refusal(format!("the node service cannot be reached: {why}")),
  };
  let target = match nodes.target(node).await {
    Ok(target) => target,
    Err(why) => return Answer::refusal(format!("the node {node} could not be read: {why}")),
  };

  if target.kind != NodeKind::Hub {
    return Answer::refusal(format!(
      "The node {node} is an ssh node, which this tool does not reach: it works a PC through the BMO desktop \
       app, attached as a hub node."
    ));
  }

  let (Some(url), Some(token_file), Some(agent)) =
    (target.hub_address, target.hub_token_file, target.agent_name)
  else {
    return Answer::refusal(format!("the node {node} names no hub and agent to reach it by"));
  };
  let mut request = json!({
    "version": VERSION,
    "controller": controller,
    "actions": asked.actions,
    "waitMs": asked.wait_ms(),
  });

  // A window that reports no controls is searched in its picture, which the app sends on this word.
  if asked.question.is_some() {
    request["wholeIfNoControls"] = json!(true);
  }

  let request = request.to_string();
  let hub = Hub { url, token_file };

  match ask(&ground.machine, &hub, &agent, PORT, &request, asked.deadline()).await {
    Ok(line) => match serde_json::from_str::<Value>(&line) {
      Ok(Value::Object(answered)) => made(answered, wanted, ground.eye.as_ref()).await,
      _ => Answer::refusal(unanswered(node, Unanswered::Ended("the answer does not read".into()))),
    },
    Err(why) => Answer::refusal(unanswered(node, why)),
  }
}

fn unanswered(node: &str, why: Unanswered) -> String {
  match why {
    Unanswered::NotOffered => format!(
      "The agent of {node} offers no PC control: no BMO desktop app is attached as this node, or it is an \
       older version. Ask the PC's person to open or update the desktop app."
    ),
    Unanswered::Absent => {
      format!("The PC {node} is off or its desktop app is closed: its agent is not attached to its hub.")
    }
    Unanswered::Unreached(why) => {
      format!("The PC {node} could not be reached, and nothing was sent: {why}.")
    }
    Unanswered::Ended(why) => format!(
      "The call to {node} ended without an answer: {why}. Whether any action ran is not known: look at the \
       screen before doing any of them again."
    ),
  }
}
