//! Who may run a command on which node (docs/tools.md, 「Who may run a command on which node」): the account
//! service's relations judge every call — a caller reaches a node its account owns, or governs as an
//! administrator where the platform owns it, and no other, whoever it is. Agency names the caller's account,
//! the machine's owner and the workplace root, and the node a call names by its account (docs/tools.md, 「A
//! call」).

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use bmo_node_client::retry;

use node_server::relations::{
  ADMIN, EDITOR, NODE_LIST, OWNER, Relations, SYSTEM_ROOT, encoded, node_object, said,
};
use serde::Deserialize;
use serde_json::Value;

use crate::agency_env::{AgencyEnv, bearer};

// Agency's control port where nothing names another (agency's docs/api.md, 「The control port」).
const AGENCY_PORT: &str = "3220";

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
  /// The media the run's model reads natively, as words: `image`, `pdf`, `video`.
  #[serde(default)]
  pub reads: Vec<String>,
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

/// What agency's access read says of a caller on a node beside the decision, which is the relations': the
/// caller's account, the account the machine belongs to and the caller's workplace root there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Access {
  /// The account the machine belongs to, which answers for what is changed on it, where agency names one.
  pub machine_owner: Option<String>,
  /// The account the caller stands under, where agency names one.
  pub account: Option<String>,
  /// The node path of the caller's account's workplace root, where its record names the node co-owned.
  pub root: Option<String>,
}

/// The account a caller was let through to a node as, and the workplace root its command runs inside, where it
/// has one (docs/tools.md, 「A call」).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reached {
  /// The account the caller stands under, which owns the node and whose secrets the call reads.
  pub account: String,
  pub root: Option<String>,
  /// The account the machine belongs to, whose person approves what changes it, where agency names one
  /// (docs/tools.md, 「A command that changes a machine」).
  pub machine_owner: Option<String>,
}

/// Agency's control port, asked who owns an agent and a node.
pub struct Agency {
  base: String,
  token: String,
  /// The control token agency's configuration names, which a call goes once more under where agency refuses the
  /// key the first carries.
  fallback: Option<String>,
  http: reqwest::Client,
}

/// Whether a call made once more under the old token has been told of in this process.
static RETRY_SAID: AtomicBool = AtomicBool::new(false);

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
      fallback: None,
      http,
    }
  }

  /// The same agency, its call made once more under `token` where it answers 401 or 403 to the first.
  pub fn with_fallback(mut self, token: Option<String>) -> Self {
    self.fallback = token.filter(|token| !token.is_empty());
    self
  }

  /// Agency's control port and token as the data root's `env/agency.env` names them, a variable of this
  /// process's own environment standing first. Where the data root holds the unit's key it is the bearer, and the
  /// token is the one a refusal of the key is retried under; with no key the token is the bearer.
  pub fn read(data_root: &Path) -> Result<Self, String> {
    Self::read_in(data_root, std::env::vars().collect())
  }

  /// As `read`, over the variables `environment` names in place of this process's own.
  pub fn read_in(data_root: &Path, environment: Vec<(String, String)>) -> Result<Self, String> {
    let env = AgencyEnv::read(data_root, environment)?;
    let named = |key: &str| env.named(key);
    let port = named("AGENCY_CONTROL_PORT").unwrap_or_else(|| AGENCY_PORT.to_owned());
    // The control token agency's configuration names: a variable, else the file one names. It is the bearer where
    // the data root holds no key, and the one a refusal of the key is retried under otherwise.
    let old = match named("AGENCY_CONTROL_TOKEN") {
      Some(token) => Ok(token),
      None => match named("AGENCY_CONTROL_TOKEN_FILE") {
        Some(path) => std::fs::read_to_string(&path)
          .map(|text| text.trim().to_owned())
          .map_err(|_| format!("agency's control token file {path} cannot be read")),
        None => Err(format!("{} names no agency control token", env.file.display())),
      },
    };
    let (token, fallback) = bearer(data_root, old)?;

    Ok(Self::new(format!("http://127.0.0.1:{port}"), token).with_fallback(fallback))
  }

  async fn get(&self, path: &str, query: &[(&str, &str)]) -> Result<(u16, String), String> {
    let request = self.http.get(format!("{}{path}", self.base)).query(query).bearer_auth(&self.token);
    let answer = retry::send(request, self.fallback.as_deref(), &RETRY_SAID, "agency")
      .await
      .map_err(|why| format!("agency did not answer: {why}"))?;
    let status = answer.status().as_u16();
    let text = answer.text().await.unwrap_or_default();

    Ok((status, text))
  }

  /// What agency answers to a read it answers 200, or why it did not.
  pub async fn read_ok(&self, path: &str, query: &[(&str, &str)]) -> Result<Value, String> {
    match self.get(path, query).await? {
      (200, text) => Ok(serde_json::from_str(&text).unwrap_or(Value::Null)),
      (status, text) => Err(format!("agency answered {status} to {path}: {}", said(&text))),
    }
  }

  /// What agency's access read says of `session`'s caller on `node`, or what agency answered where it is no
  /// access read's answer.
  pub async fn access(&self, node: &str, session: &Session) -> Result<Access, String> {
    let path = format!("/nodes/{}/access", encoded(node));
    let body = self.read_ok(&path, &session.named()).await?;

    if !body.is_object() {
      return Err(format!("agency answered no access to {path}: {}", said(&body.to_string())));
    }

    Ok(Access {
      machine_owner: account(body.get("machineOwner")),
      account: account(body.get("account")),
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

/// The node a call is aimed at: the one it names, or the one agency's records name for the account it names;
/// the reason where it names both or neither, or its account has no node.
pub async fn named_node(
  node: Option<&str>,
  named: Option<&Value>,
  agency: Result<&Agency, &String>,
) -> Result<String, String> {
  match (node, named) {
    (Some(node), None) => Ok(node.to_owned()),
    (None, Some(named)) => {
      let id = account(Some(named)).ok_or_else(|| format!("the account {named} is no account's id"))?;

      node_of(&id, agency).await
    }
    _ => Err("Name the node by node or by account, one of the two.".to_owned()),
  }
}

/// Whose secrets a caller reads: a folder under the data root's `env/`, and how a reason names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Space {
  pub folder: PathBuf,
  pub whose: String,
}

impl Reached {
  /// The secrets the caller reads: its account's own space, `env/users/<account>/`, whoever the account is. An
  /// account whose id is not a decimal number holds no space, since a space is named by the number alone.
  pub fn space(&self, env: &Path) -> Result<Space, String> {
    let account = &self.account;

    if account.is_empty() || !account.bytes().all(|byte| byte.is_ascii_digit()) {
      return Err(format!("account {account} holds no secret space"));
    }

    Ok(Space {
      folder: env.join("users").join(account),
      whose: format!("account {account}'s secrets"),
    })
  }
}

/// The account service's relations as a call reaches them: where they answer, and the client asking.
pub struct Owners {
  relations: Relations,
  http: reqwest::Client,
}

impl Owners {
  /// The relations at the address the node service's configuration names, asked over the base transport's road.
  pub fn new(relations: Relations) -> Self {
    let http = bmo_app_transport::apply(reqwest::Client::builder(), &relations.url)
      .build()
      .expect("a client with no TLS always builds");

    Self { relations, http }
  }

  /// The subjects holding `owner` on `node`: a `user:<id>`, a `unit:<id>` or `system:root` where the platform
  /// owns it; empty where nobody does.
  pub async fn owners_of(&self, node: &str) -> Result<Vec<String>, String> {
    self.relations.owners_of(&self.http, node).await
  }

  /// The subjects holding `member` on `node`: its service users.
  pub async fn members_of(&self, node: &str) -> Result<Vec<String>, String> {
    self.relations.members_of(&self.http, node).await
  }

  /// Whether `account` holds `relation` on `object`, or why it could not be read.
  pub async fn holds(&self, account: &str, relation: &str, object: &str) -> Result<bool, String> {
    self.relations.holds(&self.http, account, relation, object).await
  }

  /// The sender numbers the account's person writes under, or why they could not be read.
  pub async fn senders(&self, account: &str) -> Result<Vec<i64>, String> {
    self.relations.senders(&self.http, account).await
  }

  /// Writes `subject` as a service user of `node`, or why the account service refused.
  pub async fn grant_member(&self, node: &str, subject: &str) -> Result<(), String> {
    self.relations.grant_member(&self.http, node, subject).await
  }

  /// Takes `subject` off the service users of `node`, or why the account service refused.
  pub async fn revoke_member(&self, node: &str, subject: &str) -> Result<(), String> {
    self.relations.revoke_member(&self.http, node, subject).await
  }

  /// Whether `account` may add to the node list, or why it could not be read.
  pub async fn lists(&self, account: &str) -> Result<bool, String> {
    self.relations.holds(&self.http, account, EDITOR, NODE_LIST).await
  }
}

/// A caller judged on a node: let through, or refused with the reason naming the caller and the node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Judged {
  Reached(Reached),
  Refused(String),
}

/// How the session's caller stands on `node`: a node the platform owns is reached by an account the account
/// service holds an `admin` of it, a node a person or a unit owns by an account it holds an `owner` of — the
/// account's own relation or one of a unit it stands in — and a node nobody owns by nobody. Or the reason the
/// answer could not be read, where agency or the account service did not answer. Nobody holds a node by any
/// standing on the platform (docs/tools.md, 「Who may run a command on which node」).
pub async fn judgement(
  session: &Session,
  node: &str,
  agency: Result<&Agency, &String>,
  owners: Result<&Owners, &String>,
) -> Result<Judged, String> {
  let agency = agency?;
  let owners = owners.map_err(|why| format!("the account service cannot be asked: {why}"))?;
  let access = agency.access(node, session).await?;
  let agent = session.agent();
  let Some(account) = access.account else {
    return Ok(Judged::Refused(format!(
      "This session's agent {agent} belongs to no account, and a node is reached only by an account that owns it."
    )));
  };
  let holders = owners.owners_of(node).await?;

  if holders.is_empty() {
    return Ok(Judged::Refused(format!(
      "The node {node} has no owner: the account service holds no {OWNER} relation on {}, and a node nobody \
       owns is reached by nobody.",
      node_object(node)
    )));
  }

  // The platform's own nodes are governed by their administrators; `owner` belongs to the recorded owners
  // alone, and the platform's administrators hold no owner written for themselves (docs/nodes.md, 「Who
  // reaches a node」).
  let system = holders.iter().any(|one| one == SYSTEM_ROOT);
  let relation = if system { ADMIN } else { OWNER };

  if !owners.holds(&account, relation, &node_object(node)).await? {
    let not_its_own = format!("not account {account}'s");
    let standing = if system { "the platform's own" } else { not_its_own.as_str() };

    return Ok(Judged::Refused(format!(
      "The node {node} is {standing}: this session's agent {agent} is account {account}'s, and the account \
       service holds no {relation} relation of it on {}.",
      node_object(node)
    )));
  }

  Ok(Judged::Reached(Reached {
    account,
    root: access.root,
    machine_owner: access.machine_owner,
  }))
}

/// How the session may run a command on `node`, with the workplace root it answers, or the reason it may not.
/// Where agency or the account service cannot be read nobody is let through.
pub async fn judge(
  session: &Session,
  node: &str,
  agency: Result<&Agency, &String>,
  owners: Result<&Owners, &String>,
) -> Result<Reached, String> {
  match judgement(session, node, agency, owners).await {
    Ok(Judged::Reached(reached)) => Ok(reached),
    Ok(Judged::Refused(why)) => Err(why),
    Err(why) => Err(format!(
      "Whether this session reaches node {node} could not be read, so nobody is let through: {why}"
    )),
  }
}

/// Whether the session may add `node` to the node list: where the account service holds its account an `editor`
/// of the list, since no owner stands on a machine nobody has listed yet. The reason it may not names the caller;
/// where agency or the account service cannot be read nobody adds a node.
pub async fn judge_adding(
  session: &Session,
  node: &str,
  agency: Result<&Agency, &String>,
  owners: Result<&Owners, &String>,
) -> Result<(), String> {
  let unread = |why: &str| {
    format!("Whether this session may add node {node} could not be read, so nobody adds it: {why}")
  };
  let agency = agency.map_err(|why| unread(why))?;
  let owners = owners.map_err(|why| unread(&format!("the account service cannot be asked: {why}")))?;
  let access = agency.access(node, session).await.map_err(|why| unread(&why))?;
  let agent = session.agent();
  let Some(account) = access.account else {
    return Err(format!(
      "This session's agent {agent} belongs to no account, and a node is added only by an account the account \
       service holds an {EDITOR} of {NODE_LIST}."
    ));
  };

  if owners.lists(&account).await.map_err(|why| unread(&why))? {
    return Ok(());
  }

  Err(format!(
    "Account {account} may not add node {node}: this session's agent {agent} is account {account}'s, and the \
     account service holds no {EDITOR} relation of it on {NODE_LIST}."
  ))
}
