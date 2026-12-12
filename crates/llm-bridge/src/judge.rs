//! A bearer the door's list does not hold, judged as a unit's key (docs/llm-bridge.md): the account service the node
//! service's configuration names is asked whether the unit behind it holds `editor` on the door. Whatever cannot be
//! read or asked admits nothing.

use std::path::{Path, PathBuf};
use std::time::Duration;

use bmo_chain::Chain;

/// The namespace of the node service, which the door is part of: the unit it asks the account service as.
const NAMESPACE: &str = "node";

/// The object the door stands as in the node service's namespace, and what a unit must hold on it.
pub const DOOR: &str = "node/door:tunnel";
pub const RELATION: &str = "editor";

/// How long the account service is waited for.
const WAIT: Duration = Duration::from_secs(10);

// A setting's path, `~/` standing for the home.
fn home_path(path: &str) -> PathBuf {
  match path.strip_prefix("~/") {
    Some(rest) => PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(rest),
    None => PathBuf::from(path),
  }
}

// The account service of the configuration's `[relations]` table and its token; no fault quotes the file.
fn account(config: &Path) -> Result<(String, String), String> {
  let unread = |what: &str| format!("{}: {what}", config.display());
  let text = std::fs::read_to_string(config).map_err(|_| unread("cannot be read"))?;
  let table: toml::Table = toml::from_str(&text).map_err(|_| unread("does not read"))?;
  let named = |name: &str| table.get("relations")?.get(name)?.as_str();
  let (Some(url), Some(token_file)) = (named("url"), named("token_file")) else {
    return Err(unread("names no account service"));
  };
  let token = std::fs::read_to_string(home_path(token_file))
    .map_err(|_| unread("the account service's token file cannot be read"))?;

  Ok((url.to_owned(), token.trim().to_owned()))
}

/// Whether the account service answers that the unit behind `key` holds the door, the configuration, the token and
/// the node service's own key under `data_root` read afresh; it is asked under that key where one is held.
pub async fn admits(config: &Path, data_root: &Path, key: &str) -> Result<bool, String> {
  let (url, token) = account(config)?;
  let verdict = Chain::new(&url, &token, NAMESPACE, WAIT)
    .with_road(|builder, address| bmo_app_transport::apply(builder.no_proxy(), address))
    .keyed(bmo_chain::identity_key(data_root, NAMESPACE).ok())
    .check_caller(key, RELATION, DOOR, None)
    .await?;

  Ok(verdict.holds)
}
