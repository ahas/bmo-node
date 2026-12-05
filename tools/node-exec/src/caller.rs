//! Who may run a command on which node (docs/tools.md, 「Who may run a command on which node」): agency's access
//! read judges every call, and a caller reaches a node where it answers that the caller does, the administrator
//! included. The node a call names by its account is read from agency as well (docs/tools.md, 「A call」).

use std::path::{Path, PathBuf};

use node_server::owners::{encoded, said};
use serde::Deserialize;
use serde_json::Value;

// Agency's control port where nothing names another (agency's docs/api.md, 「The control port」).
const AGENCY_PORT: &str = "3220";

// The run line a job works at its item on, as its record's labels name it. The job's own role is a value that
// moves (worker, coder, producer and their kin), so what reads an item step is the line, never one role name.
const WORKER_LINE: &str = "worker";

/// The issuer's labels of a session record that name its caller beside its holder: the line it runs on, the
/// role and the folder a run works at, by which agency reads the seat a run holds.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Labels {
  #[serde(default)]
  pub line: Option<String>,
  #[serde(default)]
  pub role: Option<String>,
  #[serde(default)]
  pub checkout: Option<String>,
}

/// The parts of the session record the call is made under that the tool reads.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Session {
  #[serde(default)]
  pub holder_name: String,
  #[serde(default)]
  pub labels: Labels,
}

impl Session {
  /// The agent the call is made for: the record's holder.
  pub fn agent(&self) -> &str {
    &self.holder_name
  }

  /// Whether the call comes from a job working at its item: a run on the worker line standing at a checkout,
  /// whose commands are steps of the work the owner let run (docs/tools.md, 「A command that changes a
  /// machine」).
  pub fn works_an_item(&self) -> bool {
    self.labels.line.as_deref() == Some(WORKER_LINE)
      && self.labels.checkout.as_deref().is_some_and(|folder| !folder.is_empty())
  }

  /// The caller as agency's access read takes it: the record's holder, and its role and folder where the
  /// record names them.
  fn named(&self) -> Vec<(&'static str, &str)> {
    let labels = [("role", &self.labels.role), ("checkout", &self.labels.checkout)];

    std::iter::once(("agent", Some(self.holder_name.as_str())))
      .chain(labels.into_iter().map(|(key, value)| (key, value.as_deref())))
      .filter_map(|(key, value)| value.filter(|value| !value.is_empty()).map(|value| (key, value)))
      .collect()
  }
}

/// Agency's judgement of a caller on a node, as its access read answers it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Access {
  pub owners: Vec<String>,
  /// The account the machine belongs to, which answers for what is changed on it, where agency names one.
  pub machine_owner: Option<String>,
  pub shared: bool,
  pub units: Vec<i64>,
  pub account: Option<String>,
  /// Whether the caller holds the administrator's grant, which a supervisor of the administrator's own account
  /// holds: where it is true, `account` names that account.
  pub administrator: bool,
  pub reaches: bool,
  /// The node path of the caller's account's workplace root, where its record names the node co-owned.
  pub root: Option<String>,
}

/// How a caller was let through to a node, and the workplace root its command runs inside, where it has one
/// (docs/tools.md, 「A call」).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reached {
  pub caller: Caller,
  pub root: Option<String>,
  /// The account the machine belongs to, whose person approves what changes it, where agency names one
  /// (docs/tools.md, 「A command that changes a machine」).
  pub machine_owner: Option<String>,
}

/// Agency's control port, asked who owns an agent and a node.
pub struct Agency {
  base: String,
  token: String,
  http: reqwest::Client,
}

/// An account's id written out, as agency writes it and a call names it: a number or a string alike.
pub fn account(value: Option<&Value>) -> Option<String> {
  match value? {
    Value::Number(number) => Some(number.to_string()),
    Value::String(text) if !text.is_empty() => Some(text.clone()),
    _ => None,
  }
}

fn items(body: &Value) -> &[Value] {
  body.get("items").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default()
}

impl Agency {
  /// Agency at `base`, asked with `token`. The road is the base transport's (bmo-app-sdk's
  /// `docs/transport.md`): agency's socket where one answers beside its port on this machine, the
  /// address itself for an agency elsewhere.
  pub fn new(base: impl Into<String>, token: impl Into<String>) -> Self {
    let base = base.into();
    let http = bmo_app_transport::apply(reqwest::Client::builder(), &base)
      .build()
      .expect("a client with no TLS always builds");

    Self {
      base: base.trim_end_matches('/').to_owned(),
      token: token.into(),
      http,
    }
  }

  /// Agency's control port and token as the data root's `env/agency.env` names them, a variable of this
  /// process's own environment standing first.
  pub fn read(data_root: &Path) -> Result<Self, String> {
    let file = data_root.join("env/agency.env");
    let mut pairs: Vec<(String, String)> = match dotenvy::from_path_iter(&file) {
      Ok(pairs) => pairs.filter_map(Result::ok).collect(),
      Err(_) => Vec::new(),
    };

    pairs.extend(std::env::vars());

    let named =
      |key: &str| pairs.iter().rev().find(|(name, _)| name == key).map(|(_, value)| value.clone());
    let port = named("AGENCY_CONTROL_PORT").unwrap_or_else(|| AGENCY_PORT.to_owned());
    let token = match named("AGENCY_CONTROL_TOKEN") {
      Some(token) => token,
      None => {
        let path = named("AGENCY_CONTROL_TOKEN_FILE")
          .ok_or_else(|| format!("{} names no agency control token", file.display()))?;

        std::fs::read_to_string(&path)
          .map_err(|_| format!("agency's control token file {path} cannot be read"))?
          .trim()
          .to_owned()
      }
    };

    Ok(Self::new(format!("http://127.0.0.1:{port}"), token))
  }

  async fn get(&self, path: &str, query: &[(&str, &str)]) -> Result<(u16, String), String> {
    let answer = self
      .http
      .get(format!("{}{path}", self.base))
      .query(query)
      .bearer_auth(&self.token)
      .send()
      .await
      .map_err(|why| format!("agency did not answer: {why}"))?;
    let status = answer.status().as_u16();
    let text = answer.text().await.unwrap_or_default();

    Ok((status, text))
  }

  async fn read_ok(&self, path: &str, query: &[(&str, &str)]) -> Result<Value, String> {
    match self.get(path, query).await? {
      (200, text) => Ok(serde_json::from_str(&text).unwrap_or(Value::Null)),
      (status, text) => Err(format!("agency answered {status} to {path}: {}", said(&text))),
    }
  }

  /// Agency's judgement of `session`'s caller on `node`, or what agency answered where it is no access read's
  /// answer.
  pub async fn access(&self, node: &str, session: &Session) -> Result<Access, String> {
    let path = format!("/nodes/{}/access", encoded(node));
    let body = self.read_ok(&path, &session.named()).await?;
    let unread = |what: &str| format!("agency answered {what} to {path}: {}", said(&body.to_string()));
    let flag =
      |key: &str| body.get(key).and_then(Value::as_bool).ok_or_else(|| unread(&format!("no {key}")));
    let list =
      |key: &str| body.get(key).and_then(Value::as_array).ok_or_else(|| unread(&format!("no {key} list")));
    let owners = list("owners")?
      .iter()
      .map(|one| account(Some(one)).ok_or_else(|| unread(&format!("an owner that is no account, {one},"))))
      .collect::<Result<_, _>>()?;
    let units = list("units")?
      .iter()
      .map(|one| one.as_i64().ok_or_else(|| unread(&format!("a unit that is no unit's id, {one},"))))
      .collect::<Result<_, _>>()?;

    Ok(Access {
      owners,
      machine_owner: account(body.get("machineOwner")),
      shared: flag("shared")?,
      units,
      account: account(body.get("account")),
      administrator: flag("administrator")?,
      reaches: flag("reaches")?,
      root: body
        .get("root")
        .and_then(Value::as_str)
        .filter(|root| !root.is_empty())
        .map(str::to_owned),
    })
  }

  /// The node agency's records of a person's node name for `account`: the one marked its default, else the
  /// one marked its own machine, else the one set last; none where no record names the account.
  pub async fn node_of(&self, account_id: &str) -> Result<Option<String>, String> {
    let records = self.read_ok("/person-nodes", &[]).await?;
    let marked = |one: &Value, key: &str| one.get(key).and_then(Value::as_bool) == Some(true);
    let record = items(&records)
      .iter()
      .filter(|one| account(one.get("ownerAccount")).as_deref() == Some(account_id))
      .filter_map(|one| Some((one, one.get("node").and_then(Value::as_str)?)))
      .max_by_key(|(one, node)| {
        let set_at = one.get("setAt").and_then(Value::as_i64).unwrap_or(i64::MIN);

        (marked(one, "default"), marked(one, "own"), set_at, std::cmp::Reverse(*node))
      });

    Ok(record.map(|(_, node)| node.to_owned()))
  }
}

/// The node a call names by its account, or the reason it cannot be had, naming the account.
pub async fn node_of(account_id: &str, agency: Result<&Agency, &String>) -> Result<String, String> {
  let unread = |why: &str| format!("Which node account {account_id} has could not be read: {why}");
  let agency = agency.map_err(|why| unread(why))?;

  agency.node_of(account_id).await.map_err(|why| unread(&why))?.ok_or_else(|| {
    format!("Account {account_id} has no node: no record of agency's names a person's node for it.")
  })
}

/// How a caller was let through to a node: as the administrator, or as the account owning it. Whose
/// secrets a call reads follows it (docs/tools.md, 「Secrets handed by name」).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Caller {
  Administrator,
  Owner(String),
}

/// Whose secrets a caller reads: a folder under the data root's `env/`, and how a reason names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Space {
  pub folder: PathBuf,
  pub whose: String,
}

impl Caller {
  /// The administrator reads the platform's space, `env/` itself; a caller let through as an account's owner
  /// that account's, `env/users/<account>/`, and never the platform's. An account whose id is not a decimal number
  /// holds no space, since a space is named by the number alone.
  pub fn space(&self, env: &Path) -> Result<Space, String> {
    match self {
      Self::Administrator => Ok(Space {
        folder: env.to_path_buf(),
        whose: "the platform's secrets".into(),
      }),
      Self::Owner(account) if !account.is_empty() && account.bytes().all(|byte| byte.is_ascii_digit()) => {
        Ok(Space {
          folder: env.join("users").join(account),
          whose: format!("account {account}'s secrets"),
        })
      }
      Self::Owner(account) => Err(format!("account {account} holds no secret space")),
    }
  }
}

/// How the session may run a command on `node`, as agency's access read judges it, with the workplace root it
/// answers, or the reason it may not, naming whose the node is. Where agency cannot be read nobody is let
/// through, the administrator included.
pub async fn judge(
  session: &Session,
  node: &str,
  agency: Result<&Agency, &String>,
) -> Result<Reached, String> {
  let unread = |why: &str| {
    format!("Whether this session reaches node {node} could not be read, so nobody is let through: {why}")
  };
  let agency = agency.map_err(|why| unread(why))?;
  let access = agency.access(node, session).await.map_err(|why| unread(&why))?;

  let reached = |caller| {
    Ok(Reached {
      caller,
      root: access.root.clone(),
      machine_owner: access.machine_owner.clone(),
    })
  };

  match (access.reaches, access.administrator, &access.account) {
    (true, true, _) => return administrator(&access, node).and_then(reached),
    (true, false, Some(account)) => return reached(Caller::Owner(account.clone())),
    (true, false, None) => {
      return Err(unread("agency answered that the caller reaches the node yet names no account of it"));
    }
    (false, ..) => {}
  }

  let agent = session.agent();
  let who = match &access.account {
    Some(account) => format!("this session's agent {agent} is account {account}'s"),
    None => format!("this session's agent {agent} belongs to no account"),
  };
  let grant = if access.administrator { "holds" } else { "does not hold" };

  if access.shared {
    return Err(format!(
      "The node {node} is a shared node, the platform's own, which only the administrator's grant reaches; \
       {who} and {grant} that grant."
    ));
  }

  let whose = match (access.owners.as_slice(), access.units.as_slice()) {
    ([], units) => {
      format!("is held by {} and no account is designated onto it", listed("unit ", "", units))
    }
    (owners, []) => format!("is {}", listed("account ", "'s", owners)),
    (owners, units) => {
      format!("is {}, held by {}", listed("account ", "'s", owners), listed("unit ", "", units))
    }
  };

  Err(format!(
    "The node {node} {whose}; {who} and {grant} the administrator's grant, and the administrator holds nothing \
     on an owned node unless its account is designated onto it."
  ))
}

/// How the caller holding the administrator's grant reaching `node` is let through: as the administrator,
/// reading the platform's secrets, where the node is shared or its account owns it alone; as the owner of that
/// account where it owns the node with other accounts, whose programs run on it as the same user (docs/tools.md,
/// 「Who may run a command on which node」). The account is the read's `account`, which the grant is answered true
/// of only where the caller stands under it.
fn administrator(access: &Access, node: &str) -> Result<Caller, String> {
  if access.shared {
    return Ok(Caller::Administrator);
  }

  let Some(own) = &access.account else {
    return Err(format!(
      "The node {node} is owned, and agency answered the caller the administrator's grant yet named no account \
       for it, so whose secrets the administrator's call reads there cannot be told and nothing ran."
    ));
  };

  match access.owners.as_slice() {
    [only] if only == own => Ok(Caller::Administrator),
    owners if owners.contains(own) => Ok(Caller::Owner(own.clone())),
    owners => Err(format!(
      "Agency answered that the administrator reaches node {node}, yet its account {own} is not among the \
       owners, {}, so nothing ran.",
      listed("account ", "", owners)
    )),
  }
}

/// Each of `items` written between `before` and `after`, joined by "and".
fn listed(before: &str, after: &str, items: &[impl std::fmt::Display]) -> String {
  items
    .iter()
    .map(|item| format!("{before}{item}{after}"))
    .collect::<Vec<_>>()
    .join(" and ")
}
