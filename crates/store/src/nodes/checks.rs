//! What a node's and a hub's fields are held to before they are written (docs/nodes.md, 「What a row holds」).

use super::{LABEL_MOST, LOGIN_SHELLS, Node, NodeChanges, SshLogin, refused};
use crate::Result;
use bmo_node_client::ErrorCode;
use policy::nodes::{Ownership, is_account, is_node_name};
use rusqlite::Connection;

pub(super) fn checked_label(label: &str) -> Result<String> {
  let trimmed = label.trim();

  if trimmed.is_empty() || trimmed.contains('\n') {
    return Err(refused(ErrorCode::BadField, "a label is one line of words"));
  }

  if trimmed.encode_utf16().count() > LABEL_MOST {
    return Err(refused(ErrorCode::BadField, format!("a label is at most {LABEL_MOST} characters")));
  }

  Ok(trimmed.to_owned())
}

/// The node other than `except` that `wording` reads alike with, case aside, as its label or its name: the one a
/// label or a new node's name would be confused with (docs/nodes.md, 「What a row holds」).
pub(super) fn reads_alike(
  connection: &Connection,
  wording: &str,
  except: &str,
) -> rusqlite::Result<Option<(String, String)>> {
  let wanted = wording.to_lowercase();
  let mut query =
    connection.prepare("SELECT name, label FROM nodes WHERE name <> ?1 ORDER BY position, name")?;
  let rows = query
    .query_map([except], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))?
    .collect::<rusqlite::Result<Vec<_>>>()?;

  Ok(
    rows
      .into_iter()
      .find(|(name, label)| name.to_lowercase() == wanted || label.to_lowercase() == wanted),
  )
}

/// A label, or a new node's name, refused where another node reads alike with it.
pub(super) fn unconfused(connection: &Connection, wording: &str, node: &str) -> Result<()> {
  match reads_alike(connection, wording, node)? {
    None => Ok(()),
    Some((name, label)) => Err(refused(
      ErrorCode::LabelTaken,
      format!(
        "\"{wording}\" reads alike with the node {name}, shown as \"{label}\": choose another label, or rename that \
         node first with node set {name} --label <label>"
      ),
    )),
  }
}

pub(super) fn checked_word(value: &str, what: &str) -> Result<String> {
  let trimmed = value.trim();

  if trimmed.is_empty() || trimmed.chars().any(char::is_whitespace) {
    return Err(refused(ErrorCode::BadField, format!("{what} is one word with no spaces")));
  }

  Ok(trimmed.to_owned())
}

pub(super) fn checked_callers(callers: Option<String>) -> Result<Option<String>> {
  match callers {
    Some(callers) if !callers.split('+').all(is_node_name) => Err(refused(
      ErrorCode::BadField,
      format!(
        "callers name one caller, or several joined by +, each lowercase letters, digits and hyphens, not \"{callers}\""
      ),
    )),
    callers => Ok(callers),
  }
}

pub(super) fn checked_role(role: Option<String>) -> Result<Option<String>> {
  match role {
    Some(role) if !role.split('+').all(is_node_name) => Err(refused(
      ErrorCode::BadField,
      format!(
        "a role names one service, or several joined by +, each lowercase letters, digits and hyphens, not \"{role}\""
      ),
    )),
    role => Ok(role),
  }
}

/// A node's ownership and account once a change is laid over them (docs/nodes.md, 「A node's ownership」): a
/// node made or left shared holds no account, and an account is a decimal number.
pub(super) fn checked_ownership(node: &Node, changes: &NodeChanges) -> Result<(Ownership, Option<String>)> {
  let ownership = changes.ownership.unwrap_or(node.ownership);

  match (ownership, changes.account.clone()) {
    (Ownership::Shared, Some(Some(_))) => Err(refused(
      ErrorCode::BadField,
      format!("{} is shared, and only a personal node belongs to an account", node.name),
    )),
    (Ownership::Shared, _) => Ok((ownership, None)),
    (Ownership::Personal, Some(Some(account))) if !is_account(&account) => Err(refused(
      ErrorCode::BadField,
      format!("an account is the account's id as a decimal number, not \"{account}\""),
    )),
    (Ownership::Personal, None) => Ok((ownership, node.account.clone())),
    (Ownership::Personal, Some(account)) => Ok((ownership, account)),
  }
}

/// A hub's control address held to one form: an http or https address with no trailing slash.
pub fn checked_hub_url(value: &str) -> Result<String> {
  let refusal = || {
    refused(
      ErrorCode::BadField,
      format!("a hub's control address is an http address, not \"{value}\""),
    )
  };
  let url = url::Url::parse(value.trim()).map_err(|_| refusal())?;

  if !matches!(url.scheme(), "http" | "https") {
    return Err(refusal());
  }

  let text = url.to_string();

  Ok(text.strip_suffix('/').map(str::to_owned).unwrap_or(text))
}

pub(super) fn checked_login(login: SshLogin) -> Result<SshLogin> {
  if !(1..=65_535).contains(&login.port) {
    return Err(refused(
      ErrorCode::BadField,
      format!("a port is a whole number from 1 to 65535, not {}", login.port),
    ));
  }

  if !LOGIN_SHELLS.contains(&login.shell.as_str()) {
    return Err(refused(
      ErrorCode::BadField,
      format!("a login shell is one of {}, not \"{}\"", LOGIN_SHELLS.join(", "), login.shell),
    ));
  }

  Ok(SshLogin {
    host: checked_word(&login.host, "a host")?,
    port: login.port,
    user: checked_word(&login.user, "an account")?,
    key_path: login.key_path.map(|key| checked_word(&key, "a key path")).transpose()?,
    shell: login.shell,
  })
}

/// The name an agent's node takes: the agent's name held to the node-name rule, every other run of
/// characters a hyphen.
pub fn agent_node_name(agent: &str) -> String {
  let mut name = String::new();
  let mut replaced = false;

  for one in agent.to_lowercase().chars() {
    if one.is_ascii_lowercase() || one.is_ascii_digit() || one == '-' {
      name.push(one);
      replaced = false;
    } else if !replaced {
      name.push('-');
      replaced = true;
    }
  }

  let kept: String = name.trim_start_matches('-').chars().take(policy::nodes::NAME_MAX).collect();
  let kept = kept.trim_end_matches('-');

  if kept.is_empty() { "jake".to_owned() } else { kept.to_owned() }
}
