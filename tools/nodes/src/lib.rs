//! The hosted tool `nodes` (docs/tools.md, 「The node tools」): the node list read and changed for the owner's
//! supervisors alone, in the verbs every noun takes, `list`, `show`, `add`, `set` and `remove`. Each call is one
//! route of the node service's, asked with its token; a removal runs only once the owner approved it. One call is
//! handed on standard input and answered on standard output (bmo-pocket's `docs/api.md`, 「The call protocol」).

use std::collections::BTreeSet;
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use bmo_node_client::nodes::{NewNode, Node, NodeChanges, NodeKind, NodeRemoveQuery, NodesQuery};
use bmo_node_client::{CallError, NodeClient};
use node_exec_tool::approval::Questions;
use node_server::config::Config;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

/// The namespace the entries are shown under.
pub const NAMESPACE: &str = "bmo";

/// The capability a session must hold to be shown them, which the records of the owner's supervisors alone hold
/// (agency's docs/person-nodes.md, 「Who reaches a node」).
pub const CAPABILITY: &str = "nodes.manage";

/// What a session that is none of the owner's supervisors is answered, before the node service is asked.
pub const NOT_THE_OWNERS: &str = "only the owner's supervisors change the node list, and this session is none of them: ask the owner or your supervisor to make the change";

/// The choice that removes the node, and the one that keeps it.
pub const REMOVE: &str = "Remove it";
pub const KEEP: &str = "Keep it";

// Why the tool would keep the node by itself: the answer that loses nothing is the one it can stand on while
// nobody has said the node may go, and it is what settles the question once its wait runs out.
const KEEP_WHY: &str = "Removing a node cannot be undone, so it is kept until the owner says it may go.";

/// The fields a change may name, by their names in the route's body. The name is the key and the callers are the
/// command's alone, so neither is among them.
const SET_KEYS: [&str; 9] =
  ["label", "role", "ownership", "account", "host", "user", "port", "keyPath", "shell"];

/// One call handed by the tool host.
#[derive(Debug, Default, Deserialize)]
pub struct Handed {
  #[serde(default)]
  pub entry: String,
  #[serde(default)]
  pub arguments: Value,
  #[serde(default)]
  pub session: Session,
}

/// The parts of the session record the tool reads: its holder and its capabilities.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Session {
  #[serde(default)]
  pub holder_name: String,
  #[serde(default)]
  pub capabilities: BTreeSet<String>,
}

/// `node_show`'s arguments.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Named {
  name: String,
}

/// `node_set`'s arguments.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SetNode {
  name: String,
  fields: Map<String, Value>,
}

/// `node_remove`'s arguments.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RemoveNode {
  name: String,
  #[serde(default)]
  approval: Option<i64>,
  #[serde(default)]
  leave: Option<bool>,
}

/// `node_list`'s arguments: none.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Nothing {}

/// The host's tool result: a person's reading first, and the route's answer for a program beside it.
#[derive(Debug, Serialize)]
pub struct Answer {
  pub content: Vec<Value>,
  #[serde(rename = "isError")]
  pub is_error: bool,
  #[serde(rename = "structuredContent", skip_serializing_if = "Option::is_none")]
  pub structured: Option<Value>,
}

impl Answer {
  fn said(text: String, structured: Value) -> Self {
    Self {
      content: vec![json!({ "type": "text", "text": text })],
      is_error: false,
      structured: Some(structured),
    }
  }

  /// A refusal saying why in English, and the step past it.
  pub fn refusal(why: impl Into<String>) -> Self {
    Self {
      content: vec![json!({ "type": "text", "text": why.into() })],
      is_error: true,
      structured: None,
    }
  }

  /// The answer's text, as a person reads it.
  pub fn text(&self) -> String {
    self
      .content
      .iter()
      .filter_map(|one| one.get("text").and_then(Value::as_str))
      .collect::<Vec<_>>()
      .join("\n")
  }
}

/// What a call reaches: the node service, and the job service the owner is asked through. A part that could not be
/// read is the reason a call needing it is refused.
pub struct Ground {
  pub nodes: Result<NodeClient, String>,
  pub questions: Result<Questions, String>,
}

impl Ground {
  /// The node service and the job service as the data root's configuration names them.
  pub fn read(data_root: &Path) -> Self {
    Self {
      nodes: Config::read(&data_root.join("env/node.toml"))
        .and_then(|config| NodeClient::new(&config.local_address(), config.token)),
      questions: Questions::read(data_root),
    }
  }

  fn unrooted() -> Self {
    let why = "the call's environment names no BMO_DATA_DIR".to_owned();

    Self {
      nodes: Err(why.clone()),
      questions: Err(why),
    }
  }
}

/// The call this process was handed, answered on standard output.
pub async fn run_call() -> ExitCode {
  let mut raw = String::new();

  if let Err(why) = std::io::stdin().read_to_string(&mut raw) {
    eprintln!("the call could not be read: {why}");
    return ExitCode::FAILURE;
  }

  let answer = match serde_json::from_str::<Handed>(&raw) {
    Ok(handed) => {
      let ground = match std::env::var_os("BMO_DATA_DIR") {
        Some(root) if !root.is_empty() => Ground::read(&PathBuf::from(root)),
        _ => Ground::unrooted(),
      };

      answer(&handed, &ground).await
    }
    Err(why) => Answer::refusal(format!("the call does not read: {why}")),
  };

  match serde_json::to_string(&answer) {
    Ok(text) if std::io::stdout().lock().write_all(text.as_bytes()).is_ok() => ExitCode::SUCCESS,
    _ => {
      eprintln!("the answer could not be written");
      ExitCode::FAILURE
    }
  }
}

/// The question's words for a node's removal, which an approval must still read as it did.
pub fn removal_text(name: &str) -> String {
  format!(
    "Remove the node {name} from the node list?\n\nRemoving it cannot be undone: its name then names nothing, so an \
     agent whose home it is and an account whose record names it lose it."
  )
}

fn read<T: DeserializeOwned>(arguments: &Value) -> Result<T, Answer> {
  let arguments = if arguments.is_null() { json!({}) } else { arguments.clone() };

  serde_json::from_value(arguments)
    .map_err(|why| Answer::refusal(format!("the arguments are not the shape this entry takes: {why}")))
}

/// A refusal of the node service's, as the call answers it: its status, code and sentence, which says the step past
/// it.
fn refused(error: &CallError) -> Answer {
  Answer::refusal(error.to_string())
}

/// One node as a line of the listing.
fn line(node: &Node) -> String {
  let owner = match &node.account {
    Some(account) => format!(", personal to account {account}"),
    None => format!(", {}", node.ownership.name()),
  };

  format!(
    "{} \"{}\" [{}] {}{owner}, {}",
    node.name,
    node.label,
    node.kind.name(),
    node.address,
    node.state.name()
  )
}

fn shown(node: &Node) -> Answer {
  Answer::said(line(node), serde_json::to_value(node).unwrap_or(Value::Null))
}

/// The entry asked for, answered over `ground`: the session's capability judged first, then the arguments read,
/// then the route asked.
pub async fn answer(handed: &Handed, ground: &Ground) -> Answer {
  // The tool host shows the entries to a record holding the capability alone; a session that reaches the
  // executable without it, or a record held by nobody, is refused before the service is asked.
  if handed.session.holder_name.trim().is_empty() || !handed.session.capabilities.contains(CAPABILITY) {
    return Answer::refusal(NOT_THE_OWNERS);
  }

  let Some(entry) = handed.entry.strip_prefix(&format!("{NAMESPACE}/")) else {
    return Answer::refusal(format!("this executable holds no entry {}", handed.entry));
  };
  let nodes = match &ground.nodes {
    Ok(nodes) => nodes,
    Err(why) => return Answer::refusal(format!("the node service cannot be named: {why}")),
  };
  let arguments = &handed.arguments;
  let answered = match entry {
    "node_list" => match read::<Nothing>(arguments) {
      Ok(Nothing {}) => list(nodes).await,
      Err(refusal) => return refusal,
    },
    "node_show" => match read::<Named>(arguments) {
      Ok(show) => nodes.node(&show.name).await.map(|node| shown(&node)),
      Err(refusal) => return refusal,
    },
    "node_add" => match read::<NewNode>(arguments) {
      Ok(add) => nodes.create_node(&add).await.map(|node| shown(&node)),
      Err(refusal) => return refusal,
    },
    "node_set" => match read::<SetNode>(arguments) {
      Ok(set) => return change(nodes, set).await,
      Err(refusal) => return refusal,
    },
    "node_remove" => match read::<RemoveNode>(arguments) {
      Ok(remove) => return removal(nodes, ground, &handed.session, remove).await,
      Err(refusal) => return refusal,
    },
    _ => return Answer::refusal(format!("this executable holds no entry {}", handed.entry)),
  };

  answered.unwrap_or_else(|error| refused(&error))
}

/// Every node, every page of the list read.
async fn list(nodes: &NodeClient) -> Result<Answer, CallError> {
  let mut items: Vec<Node> = Vec::new();
  let mut after = None;

  loop {
    let page = nodes
      .nodes(&NodesQuery {
        after: after.clone(),
        limit: None,
      })
      .await?;
    let more = page.more;

    items.extend(page.items);

    if !more {
      break;
    }

    after = items.last().map(|node| node.name.clone());
  }

  let text = if items.is_empty() {
    "no nodes are listed".to_owned()
  } else {
    items.iter().map(line).collect::<Vec<_>>().join("\n")
  };

  Ok(Answer::said(text, json!({ "items": items })))
}

async fn change(nodes: &NodeClient, set: SetNode) -> Answer {
  if set.fields.contains_key("name") {
    return Answer::refusal(format!(
      "a node's name is its key, which every reference names it by, and it never changes: rename {} by setting its \
       label",
      set.name
    ));
  }

  if set.fields.contains_key("callers") {
    return Answer::refusal(format!(
      "a node's callers are written by the owner's command alone, bmo node set {} --callers <caller>, so no caller \
       lets itself onto a node: ask the owner",
      set.name
    ));
  }

  let unknown: Vec<&str> =
    set.fields.keys().map(String::as_str).filter(|key| !SET_KEYS.contains(key)).collect();

  if !unknown.is_empty() {
    return Answer::refusal(format!(
      "{} is not a field of a node a change takes; the fields are {}",
      unknown.join(", "),
      SET_KEYS.join(", ")
    ));
  }

  if set.fields.is_empty() {
    return Answer::refusal("a change names at least one field, such as label to rename the node");
  }

  let changes: NodeChanges = match serde_json::from_value(Value::Object(set.fields)) {
    Ok(changes) => changes,
    Err(why) => return Answer::refusal(format!("the fields are not the shape a change takes: {why}")),
  };

  match nodes.change_node(&set.name, &changes).await {
    Ok(node) => shown(&node),
    Err(error) => refused(&error),
  }
}

/// A node removed once the owner approved it: the first call asks him and is refused naming the question, a call
/// naming that question answered by his choice to remove it removes the node, a hub node's agent sent a leave
/// first unless the call says otherwise.
async fn removal(nodes: &NodeClient, ground: &Ground, session: &Session, remove: RemoveNode) -> Answer {
  let node = match nodes.node(&remove.name).await {
    Ok(node) => node,
    Err(error) => return refused(&error),
  };
  let hub = node.kind == NodeKind::Hub;

  if !hub && remove.leave == Some(true) {
    return Answer::refusal(format!(
      "{} is an ssh node, which takes no leave: call again without leave",
      node.name
    ));
  }

  let questions = match &ground.questions {
    Ok(questions) => questions,
    Err(why) => {
      return Answer::refusal(format!(
        "removing a node runs only on the owner's approval, which cannot be asked: {why}"
      ));
    }
  };
  let text = removal_text(&node.name);

  match remove.approval {
    None => {
      return match questions
        .ask_choosing(&session.holder_name, &text, [REMOVE, KEEP], KEEP, KEEP_WHY)
        .await
      {
        Ok(id) => Answer::refusal(format!(
          "removing {} cannot be undone, so it runs only on the owner's approval: question #{id} asks him now. Once he \
           chose \"{REMOVE}\", call again with the same name and approval {id}.",
          node.name
        )),
        Err(why) => Answer::refusal(format!(
          "removing a node runs only on the owner's approval, which could not be asked: {why}"
        )),
      };
    }
    Some(id) => match questions.chosen(id, &text, REMOVE).await {
      Ok(true) => {}
      Ok(false) => {
        return Answer::refusal(format!(
          "question #{id} has not approved removing {}: it is removed once the owner himself answered that very \
           question \"{REMOVE}\"",
          node.name
        ));
      }
      Err(why) => return Answer::refusal(format!("question #{id} could not be read: {why}")),
    },
  }

  let leave = hub && remove.leave != Some(false);
  let asked = NodeRemoveQuery {
    leave: leave.then_some(true),
  };

  if let Err(error) = nodes.delete_node_asking(&node.name, &asked).await {
    return refused(&error);
  }

  let said = match (hub, leave) {
    (true, true) => format!("removed {}, its agent sent a leave through its hub first", node.name),
    (true, false) => format!(
      "removed {}; its agent was sent no leave, so it stays attached to its hub unlisted: registering the \
       agent again is the only way its node comes back",
      node.name
    ),
    (false, _) => format!("removed {}", node.name),
  };

  Answer::said(said, json!({ "name": node.name, "removed": true, "left": leave }))
}
