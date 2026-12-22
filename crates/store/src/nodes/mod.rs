//! The node list and the hubs, read and changed (docs/nodes.md, 「What a row holds」 and 「Registering and
//! changing a node」). A node is always read with its hub, in one query, so its kind, its agent and its hub's
//! id and token file come together. No row holds a credential, only where one is kept.

use bmo_node_client::ErrorCode;
use policy::node_states::NodeState;
use policy::nodes::{NodeKind, Ownership, is_account, is_monitored, is_node_name, personal_account};
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::{Result, Store, StoreError, now_seconds};

mod agents;
mod checks;
mod hubs;

pub use checks::{agent_node_name, checked_hub_url};
use checks::{
  checked_callers, checked_label, checked_login, checked_ownership, checked_role, checked_word,
  reads_alike, unconfused,
};

/// The port an ssh node that names none is logged in to.
pub const DEFAULT_SSH_PORT: i64 = 22;

/// The languages an ssh login answers a command in: a POSIX shell, or Windows PowerShell.
pub const LOGIN_SHELLS: [&str; 2] = ["posix", "powershell"];

/// The language a login that names none answers in.
pub const DEFAULT_LOGIN_SHELL: &str = "posix";

/// The most characters a label holds, counted in UTF-16 units as a browser counts them.
pub const LABEL_MOST: usize = 48;

/// The settings key prefix a caller's declaration is marked offered to the personal nodes under.
pub const OFFERED_PREFIX: &str = "personal_caller_offered:";

/// One node as the list holds it, with its hub's id and token file beside a hub node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
  pub name: String,
  pub label: String,
  pub kind: NodeKind,
  pub host: Option<String>,
  pub port: Option<i64>,
  pub user: Option<String>,
  pub key_path: Option<String>,
  /// The language the login answers in, `posix` where the row names none.
  pub shell: String,
  pub agent: Option<String>,
  pub hub_url: Option<String>,
  /// The fingerprint of the machine a hub node's hub last said its agent runs on, by which the node follows its
  /// agent across a rename; none where the hub said none.
  pub machine: Option<String>,
  /// A hub node's hub's id; none where the hub is not listed.
  pub hub_id: Option<i64>,
  /// A hub node's hub's token file; none where the hub is not listed.
  pub token_file: Option<String>,
  /// A machine of the platform, or a person's own PC (docs/nodes.md, 「A node's ownership」).
  pub ownership: Ownership,
  /// The account a personal node belongs to, its id written out; none on a shared node.
  pub account: Option<String>,
  pub role: Option<String>,
  /// The callers the node lets make a run or a file transfer on it, joined by `+`; none where it lets none.
  pub callers: Option<String>,
  pub position: i64,
  pub state: NodeState,
  pub detail: Option<String>,
  pub checked_at: Option<i64>,
  pub connected_at: Option<i64>,
}

impl Node {
  /// The port the node is logged in to.
  pub fn ssh_port(&self) -> i64 {
    self.port.unwrap_or(DEFAULT_SSH_PORT)
  }

  /// Whether the node's login answers in Windows PowerShell.
  pub fn powershell(&self) -> bool {
    self.shell == "powershell"
  }

  /// The services the node's role names.
  pub fn services(&self) -> Vec<&str> {
    self.role.as_deref().map(|role| role.split('+').collect()).unwrap_or_default()
  }

  /// The callers the node lets make a run or a file transfer on it, by name.
  pub fn callers(&self) -> Vec<&str> {
    self.callers.as_deref().map(|callers| callers.split('+').collect()).unwrap_or_default()
  }

  /// Whether the hardware monitor reads the node, as its own ownership and account answer it, with nothing
  /// else consulted (docs/hardware.md, 「Which machines」).
  pub fn monitored(&self) -> bool {
    is_monitored(self.ownership, self.account.as_deref())
  }

  /// Whether the node lets `caller` make a run or a file transfer on it.
  pub fn lets(&self, caller: &str) -> bool {
    self.callers().contains(&caller)
  }

  /// Where the node is reached, as one line a person reads. It names no credential.
  pub fn address(&self) -> String {
    if self.kind == NodeKind::Hub {
      return format!(
        "{} @ {}",
        self.agent.as_deref().unwrap_or_default(),
        self.hub_url.as_deref().unwrap_or_default()
      );
    }

    let port = self.port.filter(|port| *port != DEFAULT_SSH_PORT).map(|port| format!(":{port}"));
    let shell = if self.powershell() { " (PowerShell)" } else { "" };

    format!(
      "{}@{}{}{shell}",
      self.user.as_deref().unwrap_or_default(),
      self.host.as_deref().unwrap_or_default(),
      port.unwrap_or_default()
    )
  }

  /// Where the node's credential is kept: an ssh node's key path, or the token file of a hub node's hub.
  pub fn credential(&self) -> Option<&str> {
    match self.kind {
      NodeKind::Ssh => self.key_path.as_deref(),
      NodeKind::Hub => self.token_file.as_deref(),
    }
  }
}

/// One hub: its id, its control address, the file its token stands in, its label and when it was listed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hub {
  pub id: i64,
  pub url: String,
  pub token_file: String,
  pub label: Option<String>,
  pub created_at: i64,
}

/// A hub taken off the list, with the names of the nodes reached through it, removed with it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HubRemoved {
  pub url: String,
  pub removed: Vec<String>,
}

/// An ssh node's login as a person registers it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SshLogin {
  pub host: String,
  pub port: i64,
  pub user: String,
  pub key_path: Option<String>,
  pub shell: String,
}

impl SshLogin {
  /// A login on port 22, offering the account's own SSH setup, answering in a POSIX shell.
  pub fn new(host: impl Into<String>, user: impl Into<String>) -> Self {
    Self {
      host: host.into(),
      port: DEFAULT_SSH_PORT,
      user: user.into(),
      key_path: None,
      shell: DEFAULT_LOGIN_SHELL.to_owned(),
    }
  }
}

/// What a change may say: a field left out stays as it is, and a role, an account or a key of none clears
/// it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NodeChanges {
  pub label: Option<String>,
  pub role: Option<Option<String>>,
  pub ownership: Option<Ownership>,
  pub account: Option<Option<String>>,
  pub host: Option<String>,
  pub user: Option<String>,
  pub port: Option<i64>,
  pub key_path: Option<Option<String>>,
  pub shell: Option<String>,
}

/// What a check of a node came to, as its row keeps it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checked {
  pub state: NodeState,
  pub detail: Option<String>,
  pub at: i64,
}

// Every node with its hub's id and token file beside it: the one query a node is read by.
const NODE_SELECT: &str = "SELECT nodes.name, nodes.label, nodes.kind, nodes.host, nodes.port, nodes.user,
  nodes.key_path, nodes.shell, nodes.agent, nodes.hub_url, hubs.token_file, nodes.role, nodes.position,
  nodes.state, nodes.detail, nodes.checked_at, nodes.connected_at, hubs.id, nodes.callers, nodes.ownership,
  nodes.account, nodes.machine
  FROM nodes LEFT JOIN hubs ON hubs.url = nodes.hub_url";

fn node_of(row: &Row<'_>) -> rusqlite::Result<Node> {
  let kind: String = row.get(2)?;
  let shell: Option<String> = row.get(7)?;
  let state: String = row.get(13)?;
  let ownership: String = row.get(19)?;

  Ok(Node {
    name: row.get(0)?,
    label: row.get(1)?,
    kind: coded(2, "kind", &kind, NodeKind::of_code)?,
    host: row.get(3)?,
    port: row.get(4)?,
    user: row.get(5)?,
    key_path: row.get(6)?,
    shell: match shell {
      Some(shell) => {
        coded(7, "shell", &shell, |code| LOGIN_SHELLS.contains(&code).then(|| code.to_owned()))?
      }
      None => DEFAULT_LOGIN_SHELL.to_owned(),
    },
    agent: row.get(8)?,
    hub_url: row.get(9)?,
    machine: row.get(21)?,
    hub_id: row.get(17)?,
    token_file: row.get(10)?,
    ownership: Ownership::of_code(&ownership).unwrap_or_default(),
    account: row.get(20)?,
    role: row.get(11)?,
    callers: row.get(18)?,
    position: row.get(12)?,
    state: NodeState::of_column(&state),
    detail: row.get(14)?,
    checked_at: row.get(15)?,
    connected_at: row.get(16)?,
  })
}

/// What a coded column holds, read by `of_code`, or a failed read naming the column and the code where it names
/// nothing this build knows.
fn coded<T>(
  index: usize,
  column: &str,
  code: &str,
  of_code: impl Fn(&str) -> Option<T>,
) -> rusqlite::Result<T> {
  of_code(code).ok_or_else(|| {
    rusqlite::Error::FromSqlConversionFailure(
      index,
      rusqlite::types::Type::Text,
      format!("the nodes column {column} holds {code:?}, which names none this build knows").into(),
    )
  })
}

fn get_on(connection: &Connection, name: &str) -> rusqlite::Result<Option<Node>> {
  connection
    .query_row(&format!("{NODE_SELECT} WHERE nodes.name = ?1"), [name], node_of)
    .optional()
}

fn exists_on(connection: &Connection, name: &str) -> rusqlite::Result<bool> {
  connection.query_row("SELECT EXISTS (SELECT 1 FROM nodes WHERE name = ?1)", [name], |row| row.get(0))
}

fn next_position(connection: &Connection) -> rusqlite::Result<i64> {
  connection.query_row("SELECT COALESCE(MAX(position), -1) + 1 FROM nodes", [], |row| row.get(0))
}

fn refused(code: ErrorCode, message: impl Into<String>) -> StoreError {
  StoreError::refused(code, message)
}

fn no_node(name: &str) -> StoreError {
  refused(
    ErrorCode::NotFound,
    format!("no node named {name}: node list shows the nodes there are"),
  )
}

fn taken_name(name: &str) -> StoreError {
  refused(
    ErrorCode::Conflict,
    format!(
      "a node named {name} already exists: choose another name, or change that node with node set {name}"
    ),
  )
}

impl Store {
  /// Every node, in the list's order.
  pub fn nodes(&self) -> Result<Vec<Node>> {
    let connection = self.connection();
    let mut query = connection.prepare(&format!("{NODE_SELECT} ORDER BY nodes.position, nodes.name"))?;
    let nodes = query.query_map([], node_of)?.collect::<rusqlite::Result<Vec<_>>>()?;

    Ok(nodes)
  }

  /// One node by its name.
  pub fn node(&self, name: &str) -> Result<Option<Node>> {
    Ok(get_on(&self.connection(), name)?)
  }

  /// One node by its name, or, where no node bears that name, the one hub node standing for an agent of that
  /// name: a caller may name a person's machine by the name its hub knows it by (docs/api.md, 「Runs」).
  pub fn node_or_agent(&self, name: &str) -> Result<Option<Node>> {
    let connection = self.connection();

    if let Some(node) = get_on(&connection, name)? {
      return Ok(Some(node));
    }

    let mut query = connection.prepare("SELECT name FROM nodes WHERE kind = 'hub' AND agent = ?1")?;
    let named = query
      .query_map([name], |row| row.get::<_, String>(0))?
      .collect::<rusqlite::Result<Vec<_>>>()?;

    match named.as_slice() {
      [one] => Ok(get_on(&connection, one)?),
      _ => Ok(None),
    }
  }

  /// Whether a node of that name is listed.
  pub fn node_exists(&self, name: &str) -> Result<bool> {
    Ok(exists_on(&self.connection(), name)?)
  }

  /// An ssh node registered, last in the list.
  pub fn add_node(
    &self,
    name: &str,
    label: Option<&str>,
    role: Option<String>,
    login: SshLogin,
  ) -> Result<Node> {
    if !is_node_name(name) {
      return Err(refused(
        ErrorCode::NameRule,
        format!("a node's name is lowercase letters, digits and hyphens, at most 32, not \"{name}\""),
      ));
    }

    let role = checked_role(role)?;
    let label = checked_label(label.unwrap_or(name))?;
    let login = checked_login(login)?;
    let connection = self.connection();

    if exists_on(&connection, name)? {
      return Err(taken_name(name));
    }

    unconfused(&connection, name, name)?;
    unconfused(&connection, &label, name)?;

    let at = now_seconds();

    connection.execute(
      "INSERT INTO nodes (name, label, kind, host, port, user, key_path, shell, role, position, created_at, updated_at)
       VALUES (?1, ?2, 'ssh', ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?10)",
      params![
        name,
        label,
        login.host,
        login.port,
        login.user,
        login.key_path,
        login.shell,
        role,
        next_position(&connection)?,
        at
      ],
    )?;

    get_on(&connection, name)?.ok_or_else(|| no_node(name))
  }

  /// A node changed. The connection type never changes, and a hub node takes a label and a role alone; a
  /// check made of another address, account, port, key or shell says nothing of the new one, so it is
  /// forgotten.
  pub fn update_node(&self, name: &str, changes: NodeChanges) -> Result<Node> {
    let connection = self.connection();
    let Some(node) = get_on(&connection, name)? else {
      return Err(no_node(name));
    };
    let label = changes.label.as_deref().map_or_else(|| Ok(node.label.clone()), checked_label)?;

    if label != node.label {
      unconfused(&connection, &label, name)?;
    }

    let role = match changes.role.clone() {
      None => node.role.clone(),
      Some(role) => checked_role(role)?,
    };
    let (ownership, account) = checked_ownership(&node, &changes)?;

    if node.kind == NodeKind::Hub {
      let fields: Vec<&str> = [
        ("host", changes.host.is_some()),
        ("port", changes.port.is_some()),
        ("user", changes.user.is_some()),
        ("keyPath", changes.key_path.is_some()),
        ("shell", changes.shell.is_some()),
      ]
      .into_iter()
      .filter_map(|(field, given)| given.then_some(field))
      .collect();

      if !fields.is_empty() {
        return Err(refused(
          ErrorCode::BadField,
          format!(
            "{} is not a field of a hub node, which takes a label, a role, an ownership and an account alone",
            fields.join(", ")
          ),
        ));
      }

      connection.execute(
        "UPDATE nodes SET label = ?1, role = ?2, ownership = ?3, account = ?4, updated_at = ?5 WHERE name = ?6",
        params![label, role, ownership.name(), account, now_seconds(), name],
      )?;

      return get_on(&connection, name)?.ok_or_else(|| no_node(name));
    }

    let (Some(host), Some(user)) = (node.host.clone(), node.user.clone()) else {
      return Err(refused(
        ErrorCode::Incomplete,
        format!("{name} is missing a field its connection type needs"),
      ));
    };
    let current = SshLogin {
      host,
      port: node.ssh_port(),
      user,
      key_path: node.key_path.clone(),
      shell: node.shell.clone(),
    };
    let login = checked_login(SshLogin {
      host: changes.host.unwrap_or_else(|| current.host.clone()),
      port: changes.port.unwrap_or(current.port),
      user: changes.user.unwrap_or_else(|| current.user.clone()),
      key_path: changes.key_path.unwrap_or_else(|| current.key_path.clone()),
      shell: changes.shell.unwrap_or_else(|| current.shell.clone()),
    })?;
    let forget = if login == current {
      ""
    } else {
      ", state = 'unknown', detail = NULL, checked_at = NULL, connected_at = NULL"
    };

    connection.execute(
      &format!(
        "UPDATE nodes SET label = ?1, role = ?2, host = ?3, port = ?4, user = ?5, key_path = ?6, shell = ?7,
         ownership = ?8, account = ?9, updated_at = ?10{forget} WHERE name = ?11"
      ),
      params![
        label,
        role,
        login.host,
        login.port,
        login.user,
        login.key_path,
        login.shell,
        ownership.name(),
        account,
        now_seconds(),
        name
      ],
    )?;

    get_on(&connection, name)?.ok_or_else(|| no_node(name))
  }

  /// The callers a node lets make a run or a file transfer on it, set whole, or cleared by none
  /// (docs/nodes.md, 「A node's callers」). Only the command writes them.
  pub fn set_callers(&self, name: &str, callers: Option<String>) -> Result<Node> {
    let callers = checked_callers(callers)?;
    let connection = self.connection();
    let changed = connection.execute(
      "UPDATE nodes SET callers = ?1, updated_at = ?2 WHERE name = ?3",
      params![callers, now_seconds(), name],
    )?;

    if changed == 0 {
      return Err(no_node(name));
    }

    get_on(&connection, name)?.ok_or_else(|| no_node(name))
  }

  /// A node taken off the list; whether there was one. Removing a hub node records the agent it stood for
  /// beside its hub, so the agent's node stays out of the list until the agent is registered again by hand
  /// (docs/nodes.md, 「What a node is」). A second removal of a re-registered agent records afresh, and the
  /// record may be told once again.
  pub fn remove_node(&self, name: &str) -> Result<bool> {
    let connection = self.connection();
    let stood = connection
      .query_row(
        "SELECT hub_url, agent FROM nodes WHERE name = ?1 AND kind = 'hub' AND hub_url IS NOT NULL AND agent \
         IS NOT NULL",
        [name],
        |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
      )
      .optional()?;

    if connection.execute("DELETE FROM nodes WHERE name = ?1", [name])? == 0 {
      return Ok(false);
    }

    if let Some((hub, agent)) = stood {
      connection.execute(
        "INSERT INTO removed_hub_agents (hub_url, agent, removed_at) VALUES (?1, ?2, ?3)
         ON CONFLICT (hub_url, agent) DO UPDATE SET removed_at = ?3, noticed_at = NULL",
        params![hub, agent, now_seconds()],
      )?;
    }

    Ok(true)
  }

  /// A check written to its node's row. The moment of the last connection stands until another connection
  /// moves it; a node removed while its check was out is not written back.
  pub fn record_check(&self, name: &str, checked: &Checked) -> Result<()> {
    self.connection().execute(
      "UPDATE nodes SET state = ?1, detail = ?2, checked_at = ?3,
       connected_at = CASE WHEN ?1 = 'connected' THEN ?3 ELSE connected_at END
       WHERE name = ?4",
      params![checked.state.name(), checked.detail, checked.at, name],
    )?;

    Ok(())
  }
}
