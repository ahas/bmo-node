//! The deployed configuration an earlier install wrote, brought to what this release reads before it starts on
//! it, and the secrets saved under env/ copied into the earliest administrator's folder (docs/api.md, 「Settings an
//! earlier install wrote」). The deployment runs it before the flip; a failure stops the flip.

use std::collections::BTreeSet;
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use crate::config::{Config, home_path};

/// The object the platform's administrators hold `admin` on.
pub const PLATFORM: &str = "platform:root";

/// The relation a platform administrator holds on the platform.
pub const ADMIN: &str = "admin";

/// The account service's own settings file under the data root, whose `WEB_ADDRESS` is its address.
pub const WEB_ENV: &str = "env/web.env";

/// The account service's own token file under the data root, the one its own server presents.
pub const WEB_TOKEN: &str = "env/web.token";

/// The testbed's environment file under the data root, naming the set's checkouts whose declarations say which
/// files under `env/` are a service's own.
pub const TESTBED_ENV: &str = "env/testbed.env";

/// Where node keeps, per account, the names it has copied into that account's folder once, under the data root.
pub const COPIED: &str = "node/copied-secrets";

/// What one settle did, a line each: the keys added and every name copied, never a value.
pub async fn settle(config_path: &Path, http: &reqwest::Client) -> Result<Vec<String>, String> {
  let mut lines = settle_relations(config_path, http).await?;
  let config = Config::read(config_path)?;

  lines.extend(copy_secrets(&config, http).await?);
  Ok(lines)
}

/// The `[relations]` table added where the file names none: the account service's address out of its own
/// `web.env`, and the path of its own `web.token`, never the token. Every other table and key stands as written.
/// The new file is written beside the old one with its mode, read back as this release's configuration, and put in
/// its place only once the account service answers with that token.
pub async fn settle_relations(config_path: &Path, http: &reqwest::Client) -> Result<Vec<String>, String> {
  let path = std::fs::canonicalize(config_path)
    .map_err(|why| format!("the configuration {} could not be found: {why}", config_path.display()))?;
  let text = std::fs::read_to_string(&path)
    .map_err(|why| format!("the configuration {} could not be read: {why}", path.display()))?;
  let table: toml::Table = toml::from_str(&text)
    .map_err(|why| format!("the configuration {} does not read: {why}", path.display()))?;

  if table.contains_key("relations") {
    return Ok(Vec::new());
  }

  let data_root = table
    .get("data_root")
    .and_then(toml::Value::as_str)
    .ok_or_else(|| format!("the configuration {} names no data_root", path.display()))?;
  let root = home_path(data_root);
  let address = web_address(&root.join(WEB_ENV))?;

  if !root.join(WEB_TOKEN).is_file() {
    return Err(format!(
      "the account service's token file {} does not stand",
      root.join(WEB_TOKEN).display()
    ));
  }

  let token_file = format!("{}/{WEB_TOKEN}", data_root.trim_end_matches('/'));
  let mut relations = toml::Table::new();
  relations.insert("url".into(), toml::Value::String(address));
  relations.insert("token_file".into(), toml::Value::String(token_file));
  let mut added = toml::Table::new();
  added.insert("relations".into(), toml::Value::Table(relations));
  let added =
    toml::to_string(&added).map_err(|why| format!("the relations table could not be written: {why}"))?;
  let separator = if text.is_empty() || text.ends_with("\n\n") {
    ""
  } else if text.ends_with('\n') {
    "\n"
  } else {
    "\n\n"
  };

  let beside = path.with_extension("toml.settling");
  let mode = std::fs::metadata(&path)
    .map_err(|why| format!("the configuration {} could not be read: {why}", path.display()))?
    .permissions()
    .mode();
  written(&beside, &format!("{text}{separator}{added}"), mode)?;

  let checked = async {
    let settled = Config::read(&beside)?;
    let relations = settled.relations().ok_or("the settled configuration names no relations")?;
    relations.accounts(http, ADMIN, PLATFORM).await
  };

  if let Err(why) = checked.await {
    let _ = std::fs::remove_file(&beside);
    return Err(format!("the configuration {} is left as it was: {why}", path.display()));
  }

  std::fs::rename(&beside, &path)
    .map_err(|why| format!("the settled configuration could not replace {}: {why}", path.display()))?;
  Ok(vec![format!(
    "bmo-node: the configuration {} names the account service's relations now",
    path.display()
  )])
}

// The account service's address its own settings file names.
fn web_address(web_env: &Path) -> Result<String, String> {
  let unread = |why: dotenvy::Error| {
    format!("the account service's settings {} could not be read: {why}", web_env.display())
  };

  for item in dotenvy::from_path_iter(web_env).map_err(unread)? {
    let (key, value) = item.map_err(unread)?;

    if key == "WEB_ADDRESS" && !value.trim().is_empty() {
      return Ok(value.trim().to_owned());
    }
  }

  Err(format!("the account service's settings {} name no WEB_ADDRESS", web_env.display()))
}

// A file written whole with the mode given.
fn written(path: &Path, text: &str, mode: u32) -> Result<(), String> {
  let mut file = std::fs::OpenOptions::new()
    .write(true)
    .create(true)
    .truncate(true)
    .mode(mode)
    .open(path)
    .map_err(|why| format!("{} could not be written: {why}", path.display()))?;

  file
    .write_all(text.as_bytes())
    .and_then(|()| file.set_permissions(std::fs::Permissions::from_mode(mode)))
    .and_then(|()| file.sync_all())
    .map_err(|why| format!("{} could not be written: {why}", path.display()))
}

/// The secrets an administrator saved before each account kept its own, copied into `env/users/<account>/` of the
/// earliest account holding `admin` on the platform, the lowest id, which set the platform up: every plain file
/// directly under `env/` whose name the secret store lists and which no installed service declares as its own. The originals stay; a name already in the
/// folder, or copied there once before, is not copied again. A machine with no testbed environment copies nothing.
pub async fn copy_secrets(config: &Config, http: &reqwest::Client) -> Result<Vec<String>, String> {
  let root = config.data_root();
  let env = root.join("env");
  let Some(checkouts) = set_checkouts(&root.join(TESTBED_ENV))? else {
    return Ok(Vec::new());
  };
  let Some(relations) = config.relations() else {
    return Err("the configuration names no relations, so no administrator can be read".to_owned());
  };

  let saved = saved_secrets(&env, &declared_files(&checkouts)?)?;
  let mut lines = Vec::new();

  // Ids are decimal numbers of any length, so the shorter is the lower and equal lengths compare as text.
  let earliest = relations
    .accounts(http, ADMIN, PLATFORM)
    .await?
    .into_iter()
    .min_by(|one, other| one.len().cmp(&other.len()).then_with(|| one.cmp(other)));

  let Some(account) = earliest else {
    return Ok(lines);
  };
  let folder = env.join("users").join(&account);
  std::fs::DirBuilder::new()
    .recursive(true)
    .mode(0o700)
    .create(&folder)
    .map_err(|why| format!("the folder {} could not be made: {why}", folder.display()))?;

  let record = root.join(COPIED).join(&account);
  let mut copied = read_names(&record)?;

  for name in &saved {
    if copied.contains(name) || folder.join(name).symlink_metadata().is_ok() {
      continue;
    }

    let content = std::fs::read(env.join(name))
      .map_err(|why| format!("the saved secret {name} could not be read: {why}"))?;
    let target = folder.join(name);
    let mut file = std::fs::OpenOptions::new()
      .write(true)
      .create_new(true)
      .mode(0o600)
      .open(&target)
      .map_err(|why| format!("{} could not be written: {why}", target.display()))?;
    file
      .write_all(&content)
      .and_then(|()| file.sync_all())
      .map_err(|why| format!("{} could not be written: {why}", target.display()))?;

    copied.insert(name.clone());
    write_names(&record, &copied)?;
    lines.push(format!("bmo-node: copied the saved secret {name} into env/users/{account}"));
  }

  Ok(lines)
}

/// The names `copy_secrets` would copy, copying nothing and asking nothing; none on a machine with no testbed
/// environment.
pub fn saved_names(config: &Config) -> Result<Option<Vec<String>>, String> {
  let root = config.data_root();

  match set_checkouts(&root.join(TESTBED_ENV))? {
    Some(checkouts) => saved_secrets(&root.join("env"), &declared_files(&checkouts)?).map(Some),
    None => Ok(None),
  }
}

// The set's checkouts the testbed's environment file names: every repository folder `presets.toml` lists under
// `BMO_TESTBED_SET`, and each checkout `BMO_TESTBED_SET_WITH` names; none where the file does not stand.
fn set_checkouts(testbed_env: &Path) -> Result<Option<Vec<PathBuf>>, String> {
  if !testbed_env.is_file() {
    return Ok(None);
  }

  let text = std::fs::read_to_string(testbed_env)
    .map_err(|why| format!("the testbed's settings {} could not be read: {why}", testbed_env.display()))?;
  let mut set = None;
  let mut with = Vec::new();

  // The testbed's file holds lines a dotenv reader refuses, an unquoted command among them, which the testbed's
  // own reader takes; so each line is handed to the reader alone, and a line it refuses names none of these keys.
  for line in text.lines() {
    let Some(Ok((key, value))) = dotenvy::from_read_iter(line.as_bytes()).next() else {
      continue;
    };

    match key.as_str() {
      "BMO_TESTBED_SET" => set = Some(home_path(value.trim())),
      "BMO_TESTBED_SET_WITH" => {
        with = value
          .split(':')
          .filter(|part| !part.trim().is_empty())
          .map(|part| home_path(part.trim()))
          .collect();
      }
      _ => {}
    }
  }

  let Some(set) = set else {
    return Err(format!("the testbed's settings {} name no BMO_TESTBED_SET", testbed_env.display()));
  };
  let presets = set.join("presets.toml");
  let presets: toml::Table =
    read_toml(&presets)?.ok_or_else(|| format!("the set's presets {} do not stand", presets.display()))?;
  let mut checkouts: Vec<PathBuf> = presets
    .get("repository")
    .and_then(toml::Value::as_array)
    .into_iter()
    .flatten()
    .filter_map(|repository| repository.get("folder").and_then(toml::Value::as_str))
    .map(|folder| set.join(folder))
    .collect();

  checkouts.extend(with);
  Ok(Some(checkouts))
}

// Every name under `env/` a checkout declares as a service's own: a token, a settings file or a line's file its
// `install.toml` or `bmo-app.toml` names, and every target its `testbed.toml` links a release to.
fn declared_files(checkouts: &[PathBuf]) -> Result<BTreeSet<String>, String> {
  let mut declared = BTreeSet::new();
  let mut name = |file: &str| {
    if let Some(name) = file.strip_prefix("env/").filter(|name| !name.contains('/')) {
      declared.insert(name.to_owned());
    }
  };

  for checkout in checkouts {
    for manifest in ["install.toml", "bmo-app.toml"] {
      let Some(table) = read_toml(&checkout.join(manifest))? else {
        continue;
      };

      for kind in ["token", "settings", "line"] {
        table
          .get(kind)
          .and_then(toml::Value::as_array)
          .into_iter()
          .flatten()
          .filter_map(|entry| entry.get("file").and_then(toml::Value::as_str))
          .for_each(&mut name);
      }
    }

    if let Some(table) = read_toml(&checkout.join("testbed.toml"))? {
      table
        .get("deploy")
        .and_then(|deploy| deploy.get("env_links"))
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|link| link.get("target").and_then(toml::Value::as_str))
        .for_each(&mut name);
    }
  }

  Ok(declared)
}

// A TOML file's table, none where it does not stand.
fn read_toml(path: &Path) -> Result<Option<toml::Table>, String> {
  match std::fs::read_to_string(path) {
    Ok(text) => toml::from_str(&text)
      .map(Some)
      .map_err(|why| format!("{} does not read: {why}", path.display())),
    Err(why) if why.kind() == std::io::ErrorKind::NotFound => Ok(None),
    Err(why) => Err(format!("{} could not be read: {why}", path.display())),
  }
}

/// Whether the secret store lists a file of this name: letters, digits, dots, hyphens and underscores, at most
/// 200, no leading dot, and not a kept previous value.
pub fn is_secret_name(name: &str) -> bool {
  (1..=200).contains(&name.len())
    && !name.starts_with('.')
    && !name.ends_with(".previous")
    && name
      .bytes()
      .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_'))
}

// The plain files directly under `env/` the secret store lists and no declaration names, by name.
fn saved_secrets(env: &Path, declared: &BTreeSet<String>) -> Result<Vec<String>, String> {
  let mut saved = Vec::new();

  for entry in
    std::fs::read_dir(env).map_err(|why| format!("{} could not be read: {why}", env.display()))?
  {
    let entry = entry.map_err(|why| format!("{} could not be read: {why}", env.display()))?;
    let Ok(name) = entry.file_name().into_string() else {
      continue;
    };
    let plain = entry.file_type().is_ok_and(|kind| kind.is_file());

    if plain && is_secret_name(&name) && !declared.contains(&name) {
      saved.push(name);
    }
  }

  saved.sort();
  Ok(saved)
}

// The names a record holds, one a line; none where it does not stand.
fn read_names(record: &Path) -> Result<BTreeSet<String>, String> {
  match std::fs::read_to_string(record) {
    Ok(text) => Ok(text.lines().filter(|line| !line.is_empty()).map(str::to_owned).collect()),
    Err(why) if why.kind() == std::io::ErrorKind::NotFound => Ok(BTreeSet::new()),
    Err(why) => Err(format!("{} could not be read: {why}", record.display())),
  }
}

// A record written whole, one name a line.
fn write_names(record: &Path, names: &BTreeSet<String>) -> Result<(), String> {
  if let Some(folder) = record.parent() {
    std::fs::create_dir_all(folder)
      .map_err(|why| format!("{} could not be made: {why}", folder.display()))?;
  }

  let text: String = names.iter().map(|name| format!("{name}\n")).collect();
  written(record, &text, 0o600)
}
