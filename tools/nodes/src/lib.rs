//! The hosted tool `nodes` (docs/tools.md, 「The node tools」): the node list read and changed in the verbs
//! every noun takes, `list`, `show`, `add`, `set` and `remove`, and each node's service users listed, assigned
//! and taken off, every call judged by node ownership the way a command run on a node is (`docs/tools.md`,
//! 「Who may run a command on which node」). A node call is one route of the node service's, asked under the
//! agency unit's key, else its token; a removal runs only once the person the caller acts for approved it. The service-user entries speak
//! the account service's `member` tuples directly (docs/nodes.md, 「Who reaches a node」). One call is handed
//! on standard input and answered on standard output (bmo-pocket's `docs/api.md`, 「The call protocol」).

use std::collections::BTreeSet;
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use bmo_node_client::nodes::{NewNode, Node, NodeChanges, NodeKind, NodeRemoveQuery, NodesQuery};
use bmo_node_client::{CallError, NodeClient};
use node_exec_tool::approval::{Asked, Questions};
use node_exec_tool::caller::{self, Agency, Judged, Owners, judge, judge_adding, judgement};
use node_exec_tool::key::unit_key;
use node_exec_tool::node_client;
use node_server::config::Config;
use node_server::relations::{MEMBER, Relations, is_service_subject, node_object};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

/// The namespace the entries are shown under.
pub const NAMESPACE: &str = "bmo";

/// The capability a session must hold for the tool host to let it reach the node entries at all, which says
/// nothing of whose nodes a call changes (docs/tools.md, 「The node tools」).
pub const CAPABILITY: &str = "nodes.manage";

/// The capability the service-user entries stand behind: the chat line's own, so an ordinary owner reaches the
/// service users of their own node without holding the administrator's `nodes.manage` (docs/tools.md, 「The
/// node tools」).
pub const USERS_CAPABILITY: &str = "room.tools";

/// What a record that does not hold the node entries' capability is answered, before the node service is asked.
pub const NO_CAPABILITY: &str = "these entries stand behind the nodes.manage capability, which this session's record does not hold: ask for a session whose record holds it";

/// What a record that does not hold the service-user entries' capability is answered, before the account
/// service is asked.
pub const NO_USERS_CAPABILITY: &str = "these entries stand behind the room.tools capability, which this session's record does not hold: ask for a session whose record holds it";

/// The capability one entry stands behind: the service-user entries open the account service to owner
/// sessions, and the node entries stay behind the administrator's.
pub fn required_capability(entry: &str) -> &'static str {
  if entry.starts_with("node_users_") { USERS_CAPABILITY } else { CAPABILITY }
}

/// What a record held by nobody is answered, before the node service is asked. Every call is judged by the
/// account the record names its holder with, so a record naming none reaches nothing.
pub const NO_HOLDER: &str = "this session's record is held by nobody, so no call here reaches any node: every call is judged by the account the record names its holder with";

/// The choice that removes the node, and the one that keeps it.
pub const REMOVE: &str = "Remove it";
pub const KEEP: &str = "Keep it";

// Why the tool would keep the node by itself: the answer that loses nothing is the one it can stand on while
// nobody has said the node may go, and it is what settles the question once its wait runs out.
const KEEP_WHY: &str =
  "Removing a node cannot be undone, so it is kept while nobody has said the node may go.";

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

/// The parts of the session record the tool reads: the caller as `node-exec` reads it, which is what agency's
/// access read judges, and the capabilities, which only say whether the tool host lets the call reach here.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Session {
  #[serde(flatten)]
  pub caller: caller::Session,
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

/// `node_users_add`'s and `node_users_remove`'s arguments.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SetUser {
  name: String,
  subject: String,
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

/// What a call reaches: agency, which names the caller's account, the account service, whose relations judge it
/// on the node, the node service, and the job service the approval is asked through. A part that could not be
/// read is the reason a call needing it is refused, and where agency or the account service cannot be read no
/// call goes through.
pub struct Ground {
  pub nodes: Result<NodeClient, String>,
  pub agency: Result<Agency, String>,
  pub owners: Result<Owners, String>,
  pub questions: Result<Questions, String>,
}

impl Ground {
  /// The node service, agency, the account service and the job service as the data root's configuration names
  /// them, each called under the unit's key where the data root holds one, else under its token.
  pub fn read(data_root: &Path) -> Self {
    Self::read_in(data_root, std::env::vars().collect())
  }

  /// As `read`, over the variables `environment` names in place of this process's own.
  pub fn read_in(data_root: &Path, environment: Vec<(String, String)>) -> Self {
    let key = unit_key(data_root);
    let config = Config::read(&data_root.join("env/node.toml"));
    let owners = match &config {
      Ok(config) => config
        .relations()
        .map(|relations| {
          Owners::new(Relations {
            key: key.clone(),
            ..relations
          })
        })
        .ok_or_else(|| {
          "the node service's configuration names no account service to say who owns a node".to_owned()
        }),
      Err(why) => Err(why.clone()),
    };

    Self {
      nodes: config.and_then(|config| node_client(&config, key)),
      agency: Agency::read_in(data_root, environment.clone()),
      owners,
      questions: Questions::read_in(data_root, environment),
    }
  }

  fn unrooted() -> Self {
    let why = "the call's environment names no BMO_DATA_DIR".to_owned();

    Self {
      nodes: Err(why.clone()),
      agency: Err(why.clone()),
      owners: Err(why.clone()),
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

/// The entry asked for, answered over `ground`: the record read, then the caller judged on the node the call
/// names, then the route asked.
pub async fn answer(handed: &Handed, ground: &Ground) -> Answer {
  // The capability is the tool host's admission, per entry: the node entries stand behind the administrator's
  // and the service-user entries behind the chat line's, so an owner governs their own node's service users
  // without the administrator's reach to the list. A record held by nobody names no account for agency to
  // judge; both are refused in their own words before any service is asked. Whose nodes a call touches is the
  // access read's, answered for the node each call names (docs/tools.md, 「The node tools」).
  let Some(entry) = handed.entry.strip_prefix(&format!("{NAMESPACE}/")) else {
    return Answer::refusal(format!("this executable holds no entry {}", handed.entry));
  };

  if !handed.session.capabilities.contains(required_capability(entry)) {
    return Answer::refusal(if required_capability(entry) == USERS_CAPABILITY {
      NO_USERS_CAPABILITY
    } else {
      NO_CAPABILITY
    });
  }

  if handed.session.caller.holder_name.trim().is_empty() {
    return Answer::refusal(NO_HOLDER);
  }

  let nodes = match &ground.nodes {
    Ok(nodes) => nodes,
    Err(why) => return Answer::refusal(format!("the node service cannot be named: {why}")),
  };
  let caller = &handed.session.caller;
  let arguments = &handed.arguments;
  let answered = match entry {
    "node_list" => match read::<Nothing>(arguments) {
      Ok(Nothing {}) => return list(nodes, ground, caller).await,
      Err(refusal) => return refusal,
    },
    "node_show" => match read::<Named>(arguments) {
      Ok(show) => {
        if let Err(why) = judge(caller, &show.name, ground.agency.as_ref(), ground.owners.as_ref()).await {
          return Answer::refusal(why);
        }

        nodes.node(&show.name).await.map(|node| shown(&node))
      }
      Err(refusal) => return refusal,
    },
    "node_add" => match read::<NewNode>(arguments) {
      Ok(add) => {
        // The name is one the list does not keep, on which no owner stands yet, so the list's own relation
        // judges it.
        if let Err(why) =
          judge_adding(caller, &add.name, ground.agency.as_ref(), ground.owners.as_ref()).await
        {
          return Answer::refusal(why);
        }

        nodes.create_node(&add).await.map(|node| shown(&node))
      }
      Err(refusal) => return refusal,
    },
    "node_set" => match read::<SetNode>(arguments) {
      Ok(set) => return change(nodes, ground, caller, set).await,
      Err(refusal) => return refusal,
    },
    "node_remove" => match read::<RemoveNode>(arguments) {
      Ok(remove) => {
        let reached =
          match judge(caller, &remove.name, ground.agency.as_ref(), ground.owners.as_ref()).await {
            Ok(reached) => reached,
            Err(why) => return Answer::refusal(why),
          };

        return removal(nodes, ground, caller, reached.machine_owner.as_deref(), remove).await;
      }
      Err(refusal) => return refusal,
    },
    "node_users_list" => match read::<Named>(arguments) {
      Ok(named) => return users_list(nodes, ground, caller, &named.name).await,
      Err(refusal) => return refusal,
    },
    "node_users_add" => match read::<SetUser>(arguments) {
      Ok(set) => return user_change(nodes, ground, caller, &set, true).await,
      Err(refusal) => return refusal,
    },
    "node_users_remove" => match read::<SetUser>(arguments) {
      Ok(set) => return user_change(nodes, ground, caller, &set, false).await,
      Err(refusal) => return refusal,
    },
    _ => return Answer::refusal(format!("this executable holds no entry {}", handed.entry)),
  };

  answered.unwrap_or_else(|error| refused(&error))
}

/// Whether the caller reaches `node`, as the account service's relations answer it for a listing, which answers
/// only the nodes it does. Where it cannot be read the node is refused naming it: a listing says nothing of what
/// the caller reaches and is never answered short of it (docs/tools.md, 「The node tools」).
async fn reaches(caller: &caller::Session, node: &str, ground: &Ground) -> Result<bool, String> {
  match judgement(caller, node, ground.agency.as_ref(), ground.owners.as_ref()).await {
    Ok(Judged::Reached(_)) => Ok(true),
    Ok(Judged::Refused(_)) => Ok(false),
    Err(why) => Err(format!(
      "Whether this session reaches node {node} could not be read, so nobody is let through: {why}"
    )),
  }
}

/// Every node the caller reaches, every page of the list read, each node the list holds judged by the read.
async fn list(nodes: &NodeClient, ground: &Ground, caller: &caller::Session) -> Answer {
  let mut items: Vec<Node> = Vec::new();
  let mut after = None;

  loop {
    let page = match nodes
      .nodes(&NodesQuery {
        after: after.clone(),
        limit: None,
      })
      .await
    {
      Ok(page) => page,
      Err(error) => return refused(&error),
    };
    let more = page.more;

    items.extend(page.items);

    if !more {
      break;
    }

    after = items.last().map(|node| node.name.clone());
  }

  let mut reached = Vec::new();

  for node in items {
    match reaches(caller, &node.name, ground).await {
      Ok(true) => reached.push(node),
      Ok(false) => {}
      Err(why) => return Answer::refusal(why),
    }
  }

  let text = if reached.is_empty() {
    "no nodes are listed".to_owned()
  } else {
    reached.iter().map(line).collect::<Vec<_>>().join("\n")
  };

  Answer::said(text, json!({ "items": reached }))
}

async fn change(nodes: &NodeClient, ground: &Ground, caller: &caller::Session, set: SetNode) -> Answer {
  if let Err(why) = judge(caller, &set.name, ground.agency.as_ref(), ground.owners.as_ref()).await {
    return Answer::refusal(why);
  }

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

/// The account service, or the refusal saying it cannot be asked.
fn account_service(ground: &Ground) -> Result<&Owners, Answer> {
  ground
    .owners
    .as_ref()
    .map_err(|why| Answer::refusal(format!("the account service cannot be asked: {why}")))
}

/// Whether the node stands in the list, as the node service answers it: a service user is written only on a
/// listed node, and the judgement has already let the caller onto the name.
async fn listed(nodes: &NodeClient, name: &str) -> Result<(), Answer> {
  match nodes.node(name).await {
    Ok(_) => Ok(()),
    Err(error) => Err(refused(&error)),
  }
}

/// The service users of `name` as the account service answers them: the accounts and units assigned to use the
/// services that run on the node the caller governs — its owner, or its administrators where the platform owns
/// it (docs/nodes.md, 「Who reaches a node」).
async fn users_list(nodes: &NodeClient, ground: &Ground, caller: &caller::Session, name: &str) -> Answer {
  if let Err(why) = judge(caller, name, ground.agency.as_ref(), ground.owners.as_ref()).await {
    return Answer::refusal(why);
  }

  if let Err(refusal) = listed(nodes, name).await {
    return refusal;
  }

  let owners = match account_service(ground) {
    Ok(owners) => owners,
    Err(refusal) => return refusal,
  };

  match owners.members_of(name).await {
    Ok(subjects) => {
      let text = if subjects.is_empty() {
        format!("no one is assigned to the services on {name}")
      } else {
        subjects.join("\n")
      };

      Answer::said(text, json!({ "items": subjects }))
    }
    Err(why) => Answer::refusal(why),
  }
}

/// Writes `subject` as a service user of `name`, or takes it off again. The caller governs the node: its owner
/// where a person or a unit owns it, its administrators where the platform does; a node nobody owns governs
/// nothing and reaches nobody (docs/nodes.md, 「Who reaches a node」).
async fn user_change(
  nodes: &NodeClient,
  ground: &Ground,
  caller: &caller::Session,
  set: &SetUser,
  assign: bool,
) -> Answer {
  if let Err(why) = judge(caller, &set.name, ground.agency.as_ref(), ground.owners.as_ref()).await {
    return Answer::refusal(why);
  }

  if !is_service_subject(&set.subject) {
    return Answer::refusal(format!(
      "`{}` is no service subject; one is `user:<id>`, an account, or `unit:<id>`, an organisation unit, as \
       the account service names them",
      set.subject
    ));
  }

  if let Err(refusal) = listed(nodes, &set.name).await {
    return refusal;
  }

  let owners = match account_service(ground) {
    Ok(owners) => owners,
    Err(refusal) => return refusal,
  };
  let wrote = if assign {
    owners.grant_member(&set.name, &set.subject).await
  } else {
    owners.revoke_member(&set.name, &set.subject).await
  };

  match wrote {
    Ok(()) => {
      let said = if assign {
        format!(
          "{} may use the services on {} now: {MEMBER} on {}",
          set.subject,
          set.name,
          node_object(&set.name)
        )
      } else {
        format!(
          "{} is no longer a service user of {}: no {MEMBER} relation of it stands on {}",
          set.subject,
          set.name,
          node_object(&set.name)
        )
      };

      Answer::said(said, json!({ "name": set.name, "subject": set.subject, "member": assign }))
    }
    Err(why) => Answer::refusal(why),
  }
}

/// A node removed once the person the machine belongs to approved it: the first call asks and is refused naming
/// the question, a call naming that question answered by a person's choice to remove it removes the node, a hub
/// node's agent sent a leave first unless the call says otherwise.
async fn removal(
  nodes: &NodeClient,
  ground: &Ground,
  caller: &caller::Session,
  machine_owner: Option<&str>,
  remove: RemoveNode,
) -> Answer {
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
        "removing a node runs only once the person the machine belongs to approves it, which cannot be asked: {why}"
      ));
    }
  };
  let text = removal_text(&node.name);

  match remove.approval {
    None => {
      return match questions
        .ask_choosing(
          Asked {
            asker: caller.agent(),
            answerer: machine_owner,
            text: &text,
          },
          [REMOVE, KEEP],
          KEEP,
          KEEP_WHY,
        )
        .await
      {
        Ok(id) => Answer::refusal(format!(
          "removing {} cannot be undone, so it runs only once the person the machine belongs to approves it: \
           question #{id} asks them now. Once they chose \"{REMOVE}\", call again with the same name and \
           approval {id}.",
          node.name
        )),
        Err(why) => Answer::refusal(format!(
          "removing a node runs only once the person the machine belongs to approves it, which could not be asked: \
           {why}"
        )),
      };
    }
    Some(id) => match questions.chosen(id, &text, REMOVE).await {
      Ok(true) => {}
      Ok(false) => {
        return Answer::refusal(format!(
          "question #{id} has not approved removing {}: it is removed once a person settled that very question \
           \"{REMOVE}\"",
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
