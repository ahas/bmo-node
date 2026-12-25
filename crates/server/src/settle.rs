//! The deployed configuration an earlier install wrote, brought to what this release reads before it starts on
//! it, and the secrets saved under env/ for account 1 copied once into its own folder (docs/api.md, 「Settings an
//! earlier install wrote」). The deployment runs it before the flip; a failure stops the flip.

use std::collections::BTreeSet;
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use serde::Serialize;
use toml_edit::DocumentMut;

use crate::config::{Config, home_path};
use crate::keys;
use crate::relations::Relations;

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

/// The migration's record under the data root: written once it ran, it keeps a later deploy from copying again.
pub const MIGRATION_RECORD: &str = "node/secrets-migration.toml";

/// The account the secrets saved under `env/` move to: the console saved them for account 1, the platform's
/// administrator, before each account kept its own under `env/users/<account>/`.
pub const MIGRATION_ACCOUNT: &str = "1";

/// Why the secrets move to that account, as the record keeps it.
pub const MIGRATION_REASON: &str = "the console saved these secrets under env/ for account 1, the platform's administrator, before each account kept its own";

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
  let root = home_path(data_root)?;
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
    let relations = keyed(&settled).ok_or("the settled configuration names no relations")?;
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

/// The named callers taken out, each its `[callers.<name>]` table in the configuration and its declaration in the
/// callers' folder; every other line stands, and so does each token file, which is the caller's own.
pub fn drop_callers(config_path: &Path, names: &[String]) -> Result<Vec<String>, String> {
  let path = std::fs::canonicalize(config_path)
    .map_err(|why| format!("the configuration {} could not be found: {why}", config_path.display()))?;
  let text = std::fs::read_to_string(&path)
    .map_err(|why| format!("the configuration {} could not be read: {why}", path.display()))?;
  let mut held: DocumentMut = text
    .parse()
    .map_err(|why| format!("the configuration {} does not read: {why}", path.display()))?;
  let folder = Config::read(&path)?.callers_folder();
  let mut lines = Vec::new();

  if let Some(callers) = held.get_mut("callers").and_then(|item| item.as_table_like_mut()) {
    for name in names {
      if callers.remove(name).is_some() {
        lines.push(format!("bmo-node: the caller {name} is no longer in the configuration"));
      }
    }
  }

  if !lines.is_empty() {
    let beside = path.with_extension("toml.settling");
    let mode = std::fs::metadata(&path)
      .map_err(|why| format!("the configuration {} could not be read: {why}", path.display()))?
      .permissions()
      .mode();
    written(&beside, &held.to_string(), mode)?;

    if let Err(why) = Config::read(&beside) {
      let _ = std::fs::remove_file(&beside);
      return Err(format!("the configuration {} is left as it was: {why}", path.display()));
    }

    std::fs::rename(&beside, &path)
      .map_err(|why| format!("the settled configuration could not replace {}: {why}", path.display()))?;
  }

  for name in names {
    let declared = folder.join(format!("{name}.toml"));

    match std::fs::remove_file(&declared) {
      Ok(()) => lines.push(format!("bmo-node: the caller {name}'s declaration is removed")),
      Err(why) if why.kind() == std::io::ErrorKind::NotFound => {}
      Err(why) => return Err(format!("{} could not be removed: {why}", declared.display())),
    }
  }

  Ok(lines)
}

// The account service's relations as a deployment's step asks them: under the token, and under this service's key
// beside it where the data root holds one, which the identity step makes ahead of this one.
fn keyed(config: &Config) -> Option<Relations> {
  config.relations().map(|relations| Relations {
    key: bmo_chain::identity_key(&config.data_root(), keys::NAMESPACE).ok(),
    ..relations
  })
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

/// The secrets saved under `env/` before each account kept its own, moved once into `env/users/<account>/` of the
/// account they were saved for (docs/api.md, 「Settings an earlier install wrote」): every plain file directly under
/// `env/` that is a person's secret rather than a service's file or a backup. The originals stay. The migration
/// runs once: it records what it did in `node/secrets-migration.toml`, and a deploy that finds the record copies
/// nothing. A machine with no testbed environment has no set to tell a service's file by, and copies nothing.
pub async fn copy_secrets(config: &Config, http: &reqwest::Client) -> Result<Vec<String>, String> {
  let root = config.data_root();
  let record = root.join(MIGRATION_RECORD);

  if record.exists() {
    return Ok(Vec::new());
  }

  let Some(saved) = saved_names(config)? else {
    return Ok(Vec::new());
  };
  let Some(relations) = keyed(config) else {
    return Err(
      "the configuration names no relations, so the account the secrets move to cannot be read".to_owned(),
    );
  };
  let mut migration = Migration {
    account: MIGRATION_ACCOUNT.to_owned(),
    reason: MIGRATION_REASON.to_owned(),
    copied: Vec::new(),
    left: Vec::new(),
  };
  let mut lines = Vec::new();

  // The account is asked for once more, so a machine whose account 1 holds no administrator's standing hands it
  // nothing: the migration is recorded as run, copying nothing.
  if !relations
    .accounts(http, ADMIN, PLATFORM)
    .await?
    .iter()
    .any(|account| account == MIGRATION_ACCOUNT)
  {
    migration.reason = format!(
      "{MIGRATION_REASON}; account {MIGRATION_ACCOUNT} holds no admin on {PLATFORM} here, so nothing was copied"
    );
    migration.left = saved;
    write_record(&record, &migration)?;
    lines.push(format!(
      "bmo-node: account {MIGRATION_ACCOUNT} holds no admin on {PLATFORM}, so no saved secret was copied"
    ));
    return Ok(lines);
  }

  let env = root.join("env");
  let folder = env.join("users").join(MIGRATION_ACCOUNT);
  std::fs::DirBuilder::new()
    .recursive(true)
    .mode(0o700)
    .create(&folder)
    .map_err(|why| format!("the folder {} could not be made: {why}", folder.display()))?;

  for name in saved {
    let target = folder.join(&name);

    if target.symlink_metadata().is_ok() {
      migration.left.push(name);
      continue;
    }

    let content = std::fs::read(env.join(&name))
      .map_err(|why| format!("the saved secret {name} could not be read: {why}"))?;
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

    lines.push(format!("bmo-node: copied the saved secret {name} into env/users/{MIGRATION_ACCOUNT}"));
    migration.copied.push(name);
  }

  write_record(&record, &migration)?;
  Ok(lines)
}

/// What the migration did, kept in its record: the account the secrets moved to and why, the names copied, and
/// the names left because the account's folder held them already. Names only, never a value.
#[derive(Debug, Serialize)]
struct Migration {
  account: String,
  reason: String,
  copied: Vec<String>,
  left: Vec<String>,
}

// The record written whole, once the copies stand.
fn write_record(record: &Path, migration: &Migration) -> Result<(), String> {
  if let Some(folder) = record.parent() {
    std::fs::create_dir_all(folder)
      .map_err(|why| format!("{} could not be made: {why}", folder.display()))?;
  }

  let text = toml::to_string(migration)
    .map_err(|why| format!("the migration's record could not be written: {why}"))?;
  written(record, &text, 0o600)
}

/// Whether the migration ran on this data root already.
pub fn migrated(config: &Config) -> bool {
  config.data_root().join(MIGRATION_RECORD).exists()
}

/// The names the migration would copy, copying nothing and asking nothing; none on a machine with no testbed
/// environment.
pub fn saved_names(config: &Config) -> Result<Option<Vec<String>>, String> {
  let root = config.data_root();
  let Some(set) = read_set(&root.join(TESTBED_ENV))? else {
    return Ok(None);
  };

  saved_secrets(&root.join("env"), &declared_files(&set.checkouts)?, &set.services).map(Some)
}

/// What the set the testbed's environment names holds: its checkouts, and the names its repositories and units go
/// by, which a service's own file is named after.
struct Set {
  checkouts: Vec<PathBuf>,
  services: BTreeSet<String>,
}

// The set the testbed's environment file names: every repository `presets.toml` lists under `BMO_TESTBED_SET`,
// and each checkout `BMO_TESTBED_SET_WITH` names, with the names they go by: a repository's name with and without
// its `bmo-` prefix, its folder's, its testbed declaration's `name`, and each unit its `deploy/` holds. None where
// the file does not stand.
fn read_set(testbed_env: &Path) -> Result<Option<Set>, String> {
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
      "BMO_TESTBED_SET" => set = Some(home_path(value.trim())?),
      "BMO_TESTBED_SET_WITH" => {
        with = value
          .split(':')
          .filter(|part| !part.trim().is_empty())
          .map(|part| home_path(part.trim()))
          .collect::<Result<_, _>>()?;
      }
      _ => {}
    }
  }

  let Some(root) = set else {
    return Err(format!("the testbed's settings {} name no BMO_TESTBED_SET", testbed_env.display()));
  };
  let presets = root.join("presets.toml");
  let presets: toml::Table =
    read_toml(&presets)?.ok_or_else(|| format!("the set's presets {} do not stand", presets.display()))?;
  let mut set = Set {
    checkouts: Vec::new(),
    services: BTreeSet::new(),
  };

  for repository in presets.get("repository").and_then(toml::Value::as_array).into_iter().flatten() {
    if let Some(name) = repository.get("name").and_then(toml::Value::as_str) {
      set.named(name);
    }

    if let Some(folder) = repository.get("folder").and_then(toml::Value::as_str) {
      set.checkouts.push(root.join(folder));
    }
  }

  set.checkouts.extend(with);

  for checkout in set.checkouts.clone() {
    named_after_checkout(&mut set, &checkout, true)?;
  }

  // A repository installed here without a preset naming it still owns its files: every checkout two folders
  // under the set whose testbed declaration names a deploy tree that stands on this machine.
  // One checkout stands for each deploy tree, a preset's first, so a working copy beside a repository's own
  // checkout adds nothing of its own.
  let mut trees: BTreeSet<PathBuf> = set
    .checkouts
    .iter()
    .filter_map(|checkout| deploy_tree(checkout).ok().flatten())
    .collect();

  for (checkout, tree) in installed_beside(&root) {
    if trees.insert(tree) {
      named_after_checkout(&mut set, &checkout, false)?;
      set.checkouts.push(checkout);
    }
  }

  Ok(Some(set))
}

// The checkouts two folders under the set's root whose testbed declaration's deploy tree stands here, each with
// that tree, in the folders' order.
fn installed_beside(root: &Path) -> Vec<(PathBuf, PathBuf)> {
  let mut installed = Vec::new();
  let Ok(groups) = std::fs::read_dir(root) else {
    return installed;
  };

  for group in groups.flatten().filter(|group| group.file_type().is_ok_and(|kind| kind.is_dir())) {
    let Ok(checkouts) = std::fs::read_dir(group.path()) else {
      continue;
    };

    // A folder that holds no testbed declaration, or one that does not read, is no installed repository; a
    // stray copy among the set's folders never stops the deploy.
    for checkout in checkouts.flatten().filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir())) {
      let checkout = checkout.path();

      if let Some(tree) = deploy_tree(&checkout).ok().flatten().filter(|tree| tree.exists()) {
        installed.push((checkout, tree));
      }
    }
  }

  installed.sort();
  installed
}

// The deploy tree a checkout's testbed declaration names, `<root>/<link>`; none where it declares no deploy.
fn deploy_tree(checkout: &Path) -> Result<Option<PathBuf>, String> {
  let Some(table) = read_toml(&checkout.join("testbed.toml"))? else {
    return Ok(None);
  };
  let deploy = table.get("deploy");
  let root = deploy.and_then(|deploy| deploy.get("root")).and_then(toml::Value::as_str);
  let link = deploy
    .and_then(|deploy| deploy.get("link"))
    .and_then(toml::Value::as_str)
    .unwrap_or("deploy");

  root.map(|root| Ok(home_path(root)?.join(link))).transpose()
}

// The names a checkout goes by: its testbed declaration's `name`, its deploy tree's folder, each unit its
// `deploy/` holds, and, for a checkout the presets or the testbed's settings name, its own folder's.
fn named_after_checkout(set: &mut Set, checkout: &Path, own_folder: bool) -> Result<(), String> {
  if own_folder && let Some(folder) = checkout.file_name().and_then(|name| name.to_str()) {
    set.named(folder);
  }

  if let Some(name) = read_toml(&checkout.join("testbed.toml"))?
    .and_then(|table| table.get("name").and_then(toml::Value::as_str).map(str::to_owned))
  {
    set.named(&name);
  }

  if let Some(tree) = deploy_tree(checkout)?
    && let Some(folder) = tree.parent().and_then(Path::file_name).and_then(|name| name.to_str())
  {
    set.named(folder);
  }

  let Ok(entries) = std::fs::read_dir(checkout.join("deploy")) else {
    return Ok(());
  };

  for entry in entries.flatten() {
    let path = entry.path();

    if path.extension().and_then(|extension| extension.to_str()) == Some("service")
      && let Some(unit) = path.file_stem().and_then(|stem| stem.to_str())
    {
      set.named(unit);
    }
  }

  Ok(())
}

impl Set {
  // A name the set goes by, with and without the `bmo-` prefix the set's repositories and units carry.
  fn named(&mut self, name: &str) {
    let name = name.trim().to_ascii_lowercase();

    if let Some(bare) = name.strip_prefix("bmo-").filter(|bare| !bare.is_empty()) {
      self.services.insert(bare.to_owned());
    }

    if !name.is_empty() {
      self.services.insert(name);
    }
  }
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

// The files this service keeps under `env/` itself without a declaration: the tunnel door's list of keys
// (docs/llm-bridge.md).
const OWN_FILES: [&str; 1] = ["tunnel-door.keys"];

// What a backup's name holds: a copy kept before or beside a change, never a secret of its own.
const BACKUP_MARKS: [&str; 7] = [".before-", ".bak", ".old", ".off-", ".on-", ".previous", "~"];

// The endings of a service's settings and scripts.
const SERVICE_ENDINGS: [&str; 3] = [".toml", ".env", ".sh"];

// The words a service's road to a node or a caller's token is named by.
const SERVICE_WORDS: [&str; 2] = ["node", "caller"];

/// Whether a file under `env/` is a person's saved secret rather than a backup or a service's file: no backup's
/// mark, no settings or script ending, neither `node` nor `caller` in it, not named after a repository or a unit
/// of the set, as that name alone or followed by `.` or `-`, and none of this service's own files.
pub fn is_person_secret(name: &str, services: &BTreeSet<String>) -> bool {
  let lower = name.to_ascii_lowercase();
  let after_service = services.iter().any(|service| {
    lower == *service
      || lower
        .strip_prefix(service.as_str())
        .is_some_and(|rest| rest.starts_with('.') || rest.starts_with('-'))
  });

  !BACKUP_MARKS.iter().any(|mark| lower.contains(mark))
    && !SERVICE_ENDINGS.iter().any(|ending| lower.ends_with(ending))
    && !SERVICE_WORDS.iter().any(|word| lower.contains(word))
    && !after_service
    && !OWN_FILES.contains(&lower.as_str())
}

// The plain files directly under `env/` the secret store lists, no declaration names and that are a person's
// secret, by name.
fn saved_secrets(
  env: &Path,
  declared: &BTreeSet<String>,
  services: &BTreeSet<String>,
) -> Result<Vec<String>, String> {
  let mut saved = Vec::new();

  for entry in
    std::fs::read_dir(env).map_err(|why| format!("{} could not be read: {why}", env.display()))?
  {
    let entry = entry.map_err(|why| format!("{} could not be read: {why}", env.display()))?;
    let Ok(name) = entry.file_name().into_string() else {
      continue;
    };
    let plain = entry.file_type().is_ok_and(|kind| kind.is_file());

    if plain && is_secret_name(&name) && !declared.contains(&name) && is_person_secret(&name, services) {
      saved.push(name);
    }
  }

  saved.sort();
  Ok(saved)
}
