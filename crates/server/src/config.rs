//! The service's configuration (docs/api.md, 「Configuration」): a TOML file read at start and held for
//! the service's life.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use policy::nodes::{PersonalCallers, is_node_name};
use serde::Deserialize;

use crate::relations::Relations;
use crate::stop::DRAIN;

/// A caller with a token of its own, which makes a run as itself (docs/api.md, 「Runs」).
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CallerConfig {
  /// The file holding the caller's bearer token.
  pub token_file: String,
  /// Whether every personal hub node is written with the caller as it joins the list.
  #[serde(default)]
  pub personal_nodes: bool,
}

/// The folder under the data root each caller declares itself in where the configuration names none.
pub const CALLERS_FOLDER: &str = "env/node-callers";

/// The callers a folder declares, one `<name>.toml` each, or why the service does not start; no folder declares
/// none.
pub fn declared_callers(folder: &Path) -> Result<BTreeMap<String, CallerConfig>, String> {
  let mut declared = BTreeMap::new();
  let entries = match std::fs::read_dir(folder) {
    Ok(entries) => entries,
    Err(why) if why.kind() == std::io::ErrorKind::NotFound => return Ok(declared),
    Err(why) => return Err(format!("the callers' folder {} could not be read: {why}", folder.display())),
  };

  for entry in entries {
    let path = entry
      .map_err(|why| format!("the callers' folder {} could not be read: {why}", folder.display()))?
      .path();

    if path.extension().and_then(|extension| extension.to_str()) != Some("toml") {
      continue;
    }

    let name = path.file_stem().and_then(|stem| stem.to_str()).unwrap_or_default().to_owned();
    let text = std::fs::read_to_string(&path)
      .map_err(|why| format!("the caller's declaration {} could not be read: {why}", path.display()))?;
    let caller: CallerConfig = toml::from_str(&text)
      .map_err(|why| format!("the caller's declaration {} does not read: {why}", path.display()))?;

    declared.insert(name, caller);
  }

  Ok(declared)
}

/// The account service whose relations say who owns a node (docs/nodes.md, 「Who reaches a node」).
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RelationsConfig {
  /// The account service's base address, under which `/relations/check` answers.
  pub url: String,
  /// The file holding the bearer token presented there.
  pub token_file: String,
}

/// The model gateway a watching's agent is asked at.
#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GatewayConfig {
  /// Its base address, under which the OpenAI routes stand at `/v1`.
  pub address: String,
}

impl Default for GatewayConfig {
  fn default() -> Self {
    Self {
      address: watching::watcher::ADDRESS.to_owned(),
    }
  }
}

/// A caller named by its own token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Caller {
  pub name: String,
  pub token: String,
}

/// A path as a setting writes it, `~/` standing for the home, or why it cannot be had: a path under `~/` where
/// the environment names no `HOME`.
pub fn home_path(path: &str) -> Result<PathBuf, String> {
  let Some(rest) = path.strip_prefix("~/") else {
    return Ok(PathBuf::from(path));
  };

  match std::env::var_os("HOME").filter(|home| !home.is_empty()) {
    Some(home) => Ok(PathBuf::from(home).join(rest)),
    None => Err(format!("the path {path} stands under ~/, and the environment names no HOME")),
  }
}

/// A path setting with its `~/` read as the home, written back as the path it stands for.
fn resolved(path: &mut String) -> Result<(), String> {
  *path = home_path(path)?.to_string_lossy().into_owned();
  Ok(())
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
  /// Where the service answers, as `host:port`.
  pub listen: String,
  /// The service's own bearer token, which a caller without a key presents.
  pub token: String,
  /// The shared data root; node's own files stand in its `node/` folder.
  pub data_root: String,
  /// How this machine is shown, where none is set the system's host name.
  #[serde(default)]
  pub machine_label: Option<String>,
  /// The environment variable a process's scope is read from; where none is set, no process has a scope.
  #[serde(default)]
  pub scope_variable: Option<String>,
  /// How long a call under way is given to finish once the service is told to stop, in milliseconds.
  #[serde(default)]
  pub drain_ms: Option<u64>,
  /// The model gateway, the machine's own where none is set.
  #[serde(default)]
  pub gateway: GatewayConfig,
  /// The callers with a token of their own, by name; none makes a run or moves a file where none is set.
  #[serde(default)]
  pub callers: BTreeMap<String, CallerConfig>,
  /// The account service asked whether an account owns a node, for a run, a file transfer and every hosted tool's
  /// call; nothing is let through where none is set.
  #[serde(default)]
  pub relations: Option<RelationsConfig>,
  /// The folder each caller declares itself in, one `<name>.toml` holding a caller's table; where none is set,
  /// `env/node-callers` under the data root.
  #[serde(default)]
  pub callers_dir: Option<String>,
  /// The callers the folder declares, read with the file.
  #[serde(skip)]
  pub declared: BTreeMap<String, CallerConfig>,
  /// A list of monitored accounts a file may still hold, read and never used: whether a node is monitored is
  /// its own row's (docs/hardware.md, 「Which machines」).
  #[serde(default, rename = "monitored_accounts")]
  _monitored_accounts: Option<toml::Value>,
  /// The owners' read a file written before the relations may still name, read and never used: who owns a node
  /// is the account service's relations alone.
  #[serde(default, rename = "owners")]
  _owners: Option<toml::Value>,
}

impl Config {
  /// The configuration a file holds.
  pub fn read(path: &Path) -> Result<Self, String> {
    let text = std::fs::read_to_string(path)
      .map_err(|why| format!("the configuration {} could not be read: {why}", path.display()))?;

    let mut config: Self = toml::from_str(&text)
      .map_err(|why| format!("the configuration {} does not read: {why}", path.display()))?;

    resolved(&mut config.data_root)?;
    if let Some(dir) = &mut config.callers_dir {
      resolved(dir)?;
    }
    if let Some(relations) = &mut config.relations {
      resolved(&mut relations.token_file)?;
    }

    config.declared = declared_callers(&config.callers_folder())?;
    Ok(config)
  }

  /// The folder each caller declares itself in.
  pub fn callers_folder(&self) -> PathBuf {
    match &self.callers_dir {
      Some(dir) => PathBuf::from(dir),
      None => self.data_root().join(CALLERS_FOLDER),
    }
  }

  /// Every caller, the configuration's own table and the folder's declarations, by name; a name both hold is the
  /// table's.
  pub fn every_caller(&self) -> BTreeMap<String, CallerConfig> {
    let mut every = self.declared.clone();
    every.extend(self.callers.clone());
    every
  }

  /// The callers the folder alone declares for personal nodes, which the store offers to the personal nodes
  /// listed already (docs/nodes.md, 「A node's callers」).
  pub fn declared_personal(&self) -> Vec<String> {
    self
      .declared
      .iter()
      .filter(|(name, caller)| caller.personal_nodes && !self.callers.contains_key(*name))
      .map(|(name, _)| name.clone())
      .collect()
  }

  /// How long a call under way is given to finish once the service is told to stop.
  pub fn drain(&self) -> Duration {
    self.drain_ms.map_or(DRAIN, Duration::from_millis)
  }

  /// The data root, its `~/` read as the home when the file was read.
  pub fn data_root(&self) -> PathBuf {
    PathBuf::from(&self.data_root)
  }

  /// Every caller with its token read out of its file, or why the service does not start: a name the rule
  /// refuses, a file that cannot be read or holds no token, or a token that is the service's own or another
  /// caller's.
  pub fn callers(&self) -> Result<Vec<Caller>, String> {
    let mut callers: Vec<Caller> = Vec::new();

    for (name, caller) in &self.every_caller() {
      if !is_node_name(name) {
        return Err(format!(
          "the caller \"{name}\" is not lowercase letters, digits and hyphens of at most 32 characters"
        ));
      }

      let path = home_path(&caller.token_file)?;
      let token = std::fs::read_to_string(&path)
        .map_err(|why| {
          format!("the caller {name}'s token file {} could not be read: {why}", path.display())
        })?
        .trim()
        .to_owned();

      if token.is_empty() {
        return Err(format!("the caller {name}'s token file {} holds no token", path.display()));
      }

      if token == self.token || callers.iter().any(|other| other.token == token) {
        return Err(format!(
          "the caller {name}'s token is the service's own or another caller's; each caller holds its own"
        ));
      }

      callers.push(Caller {
        name: name.clone(),
        token,
      });
    }

    Ok(callers)
  }

  /// The callers every personal hub node is written with as it joins the list (docs/nodes.md, 「A node's
  /// callers」), or why the service does not start: a name the rule refuses.
  pub fn personal_callers(&self) -> Result<PersonalCallers, String> {
    PersonalCallers::try_from(
      self
        .every_caller()
        .iter()
        .filter(|(_, caller)| caller.personal_nodes)
        .map(|(name, _)| name.clone())
        .collect::<Vec<_>>(),
    )
  }

  /// The account service's relations, where the configuration names them.
  pub fn relations(&self) -> Option<Relations> {
    self.relations.as_ref().map(|relations| Relations {
      url: relations.url.clone(),
      token_file: PathBuf::from(&relations.token_file),
      key: None,
    })
  }

  /// The address a caller on this machine reaches the service at: an unspecified host as the loopback.
  pub fn local_address(&self) -> String {
    let (host, port) = self.listen.rsplit_once(':').unwrap_or((self.listen.as_str(), ""));
    let host = match host {
      "0.0.0.0" | "" => "127.0.0.1",
      "[::]" | "::" => "[::1]",
      other => other,
    };

    format!("http://{host}:{port}")
  }
}
