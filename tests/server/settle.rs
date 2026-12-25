//! The settle a deployment runs before its flip (docs/api.md, 「Settings an earlier install wrote」), against a
//! stand-in of the account service's relation subjects: a configuration shaped like one an earlier install wrote
//! gains `[relations]` and keeps every other line, a failing account service leaves it as it was, and the secrets
//! saved for account 1 move into its own folder once, with every backup and every service's file left out.

use std::net::{Ipv4Addr, SocketAddr};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use node_server::config::Config;
use node_server::settle::{MIGRATION_RECORD, copy_secrets, drop_callers, saved_names, settle_relations};
use serde_json::{Value, json};

const WEB_TOKEN: &str = "web-server-token";

/// The platform's administrators as the stand-in answers them, account 1 among them and not first.
const ADMINS: &[&str] = &["user:12", "unit:7", "user:1"];

/// What the stand-in was asked: each question's bearer, the key beside it and its body.
type Asked = Arc<Mutex<Vec<(Option<String>, Option<String>, Value)>>>;

/// A stand-in of the account service answering `/relations/subjects` with the subjects given, or 503 where none
/// are given.
struct Account {
  url: String,
  asked: Asked,
  served: tokio::task::JoinHandle<()>,
}

impl Drop for Account {
  fn drop(&mut self) {
    self.served.abort();
  }
}

async fn account(subjects: Option<&'static [&'static str]>) -> Account {
  let asked = Asked::default();
  let app = Router::new()
    .route(
      "/relations/subjects",
      post(
        move |State(asked): State<Asked>, headers: HeaderMap, body: axum::Json<Value>| async move {
          let bearer = headers
            .get("authorization")
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.strip_prefix("Bearer "))
            .map(str::to_owned);
          let key = headers.get("caller-key").and_then(|value| value.to_str().ok()).map(str::to_owned);
          asked.lock().unwrap().push((bearer, key, body.0));

          let answer: Response = if let Some(subjects) = subjects {
            axum::Json(json!({ "subjects": subjects })).into_response()
          } else {
            (StatusCode::SERVICE_UNAVAILABLE, axum::Json(json!({ "error": "the store is down" })))
              .into_response()
          };
          answer
        },
      ),
    )
    .with_state(asked.clone());
  let listener = tokio::net::TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).await.unwrap();
  let url = format!("http://{}", listener.local_addr().unwrap());
  let served = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

  Account { url, asked, served }
}

/// A configuration shaped like the one an earlier install wrote: its keys, an `[owners]` table and a caller's.
fn earlier(root: &Path) -> String {
  format!(
    r#"listen = "127.0.0.1:13107"
token = "service-token"
data_root = "{root}"
machine_label = "tester-box"
scope_variable = "BMO_RUN_AGENT"
monitored_accounts = ["1"]

[owners]
url = "http://127.0.0.1:9"
token_file = "{root}/env/agency.token"

[callers.tester-caller]
token_file = "{root}/env/tester-caller.token"
personal_nodes = true
"#,
    root = root.display()
  )
}

/// A data root with the account service's own settings and token, and the earlier configuration at mode 640.
fn stood(url: &str) -> (tempfile::TempDir, std::path::PathBuf, String) {
  let root = tempfile::tempdir().unwrap();
  let env = root.path().join("env");
  std::fs::create_dir_all(&env).unwrap();
  std::fs::write(env.join("web.env"), format!("WEB_PORT=1\nWEB_ADDRESS={url}\n")).unwrap();
  std::fs::write(env.join("web.token"), WEB_TOKEN).unwrap();
  std::fs::write(env.join("tester-caller.token"), "tester-caller-token").unwrap();

  let text = earlier(root.path());
  let path = env.join("node.toml");
  std::fs::write(&path, &text).unwrap();
  std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o640)).unwrap();
  (root, path, text)
}

fn mode(path: &Path) -> u32 {
  std::fs::metadata(path).unwrap().permissions().mode() & 0o777
}

#[tokio::test]
async fn an_earlier_configuration_gains_the_relations_and_keeps_every_other_line() {
  let account = account(Some(ADMINS)).await;
  let (root, path, text) = stood(&account.url);
  let link = root.path().join("node.toml");
  std::os::unix::fs::symlink(&path, &link).unwrap();
  let http = reqwest::Client::new();

  let lines = settle_relations(&link, &http).await.unwrap();
  let settled = std::fs::read_to_string(&path).unwrap();
  let config = Config::read(&link).unwrap();
  let relations = config.relations().unwrap();

  assert_eq!(lines.len(), 1);
  assert!(settled.starts_with(&text), "{settled}");
  assert_eq!(relations.url, account.url);
  assert_eq!(relations.token_file, root.path().join("env/web.token"));
  assert_eq!(mode(&path), 0o640);
  assert!(std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
  assert!(!path.with_extension("toml.settling").exists());
  assert_eq!(
    account.asked.lock().unwrap().clone(),
    vec![(
      Some(WEB_TOKEN.to_owned()),
      None,
      json!({ "relation": "admin", "object": "platform:root" })
    )]
  );

  // A file naming the relations already is left as it is.
  assert!(settle_relations(&link, &http).await.unwrap().is_empty());
  assert_eq!(std::fs::read_to_string(&path).unwrap(), settled);
}

#[tokio::test]
async fn the_settle_s_questions_carry_the_service_s_key_beside_the_token() {
  let account = account(Some(ADMINS)).await;
  let (root, path, _) = stood(&account.url);
  let identity = root.path().join("env/identity");
  let _set = set_beside(root.path());

  std::fs::create_dir_all(&identity).unwrap();
  std::fs::write(identity.join("node.token"), "the-node-key\n").unwrap();

  settle_relations(&path, &reqwest::Client::new()).await.unwrap();
  copy_secrets(&Config::read(&path).unwrap(), &reqwest::Client::new()).await.unwrap();

  let asked = account.asked.lock().unwrap();

  assert_eq!(asked.len(), 2);
  assert!(
    asked.iter().all(
      |(bearer, key, _)| bearer.as_deref() == Some(WEB_TOKEN) && key.as_deref() == Some("the-node-key")
    ),
    "{asked:?}"
  );
}

#[tokio::test]
async fn an_account_service_that_does_not_answer_leaves_the_configuration_as_it_was() {
  let account = account(None).await;
  let (_root, path, text) = stood(&account.url);

  let refused = settle_relations(&path, &reqwest::Client::new()).await.unwrap_err();

  assert!(refused.contains("is left as it was"), "{refused}");
  assert!(refused.contains("503: the store is down"), "{refused}");
  assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
  assert!(!path.with_extension("toml.settling").exists());
}

/// A set with a preset's repository, a repository installed beside it that no preset lists with a stray copy of it
/// and a folder that does not read, and a checkout the testbed's settings name outside it; and `env/` holding a
/// person's secrets among backups, service files and names the set declares.
fn set_beside(root: &Path) -> (tempfile::TempDir, tempfile::TempDir) {
  let env = root.join("env");
  let set = tempfile::tempdir().unwrap();
  let outside = tempfile::tempdir().unwrap();
  let tester = set.path().join("services/tester");
  let extra = set.path().join("services/extra");
  let copy = set.path().join("services/extra-copy");
  let stray = set.path().join("services/stray");
  let extra_tree = set.path().join("trees/bmo-extra");

  for folder in [&tester.join("deploy"), &extra, &copy, &stray, &extra_tree.join("deploy")] {
    std::fs::create_dir_all(folder).unwrap();
  }
  std::fs::write(
    set.path().join("presets.toml"),
    "[[repository]]\nname = \"bmo-tester\"\nfolder = \"services/tester\"\n",
  )
  .unwrap();
  std::fs::write(
    tester.join("testbed.toml"),
    "name = \"tester\"\n[deploy]\nenv_links = [{ link = \"x\", target = \"env/linked.secret\" }]\n",
  )
  .unwrap();
  std::fs::write(tester.join("deploy/bmo-worker.service"), "").unwrap();
  std::fs::write(tester.join("install.toml"), "[[token]]\nname = \"t\"\nfile = \"env/service.key\"\n")
    .unwrap();
  let extra_testbed = format!("name = \"extra\"\n[deploy]\nroot = \"{}\"\n", extra_tree.display());
  std::fs::write(extra.join("testbed.toml"), &extra_testbed).unwrap();
  std::fs::write(extra.join("bmo-app.toml"), "[[settings]]\nfile = \"env/app.secret\"\ntext = \"\"\n")
    .unwrap();
  // A working copy of the same deploy tree, its manifest broken mid-change, adds nothing and stops nothing.
  std::fs::write(copy.join("testbed.toml"), &extra_testbed).unwrap();
  std::fs::write(copy.join("install.toml"), "[[[").unwrap();
  std::fs::write(stray.join("testbed.toml"), "[[[").unwrap();
  std::fs::write(
    outside.path().join("install.toml"),
    "[[line]]\nfile = \"env/outside.key\"\nkey = \"K\"\nvalue = \"v\"\n[[token]]\nname = \"web.server\"\nfile = \"env/web.token\"\n",
  )
  .unwrap();
  // The testbed's own file holds a line a dotenv reader refuses, which names none of the keys read.
  std::fs::write(
    env.join("testbed.env"),
    format!(
      "BMO_TESTBED_EVENT_HOOK=/bin/true notice\nBMO_TESTBED_SET={}\nBMO_TESTBED_SET_WITH={}\n",
      set.path().display(),
      outside.path().display()
    ),
  )
  .unwrap();

  for name in [
    // A person's secrets.
    "api-key",
    "saved-a",
    "saved-b",
    // Backups.
    "api-key.before-change",
    "api-key.bak-20260101",
    "api-key.old",
    "placement.off-box",
    "placement.on-box",
    "api-key.previous",
    // Settings and scripts.
    "work.toml",
    "bot.env",
    "road.sh",
    // A road to a node and a caller's token.
    "mail-node.token",
    "web-caller.token",
    // Named after a repository or a unit of the set.
    "tester",
    "tester.token",
    "worker-key",
    "extra.key",
    // Declared by the set, and this service's own.
    "service.key",
    "linked.secret",
    "app.secret",
    "outside.key",
    "tunnel-door.keys",
    ".hidden",
  ] {
    std::fs::write(env.join(name), format!("{name} value")).unwrap();
  }
  std::fs::create_dir_all(env.join("folder")).unwrap();
  std::os::unix::fs::symlink(env.join("saved-a"), env.join("linked-a")).unwrap();
  (set, outside)
}

#[tokio::test]
async fn the_secrets_saved_for_account_1_move_once_and_no_backup_or_service_file_goes_with_them() {
  let account = account(Some(ADMINS)).await;
  let (root, path, _) = stood(&account.url);
  let env = root.path().join("env");
  let _set = set_beside(root.path());

  std::fs::create_dir_all(env.join("users/1")).unwrap();
  std::fs::write(env.join("users/1/saved-b"), "his own").unwrap();

  settle_relations(&path, &reqwest::Client::new()).await.unwrap();
  let config = Config::read(&path).unwrap();
  let candidates = saved_names(&config).unwrap().unwrap();
  let lines = copy_secrets(&config, &reqwest::Client::new()).await.unwrap();
  let record: toml::Table =
    toml::from_str(&std::fs::read_to_string(root.path().join(MIGRATION_RECORD)).unwrap()).unwrap();

  assert_eq!(candidates, ["api-key", "saved-a", "saved-b"]);
  assert_eq!(std::fs::read_to_string(env.join("users/1/api-key")).unwrap(), "api-key value");
  assert_eq!(std::fs::read_to_string(env.join("users/1/saved-a")).unwrap(), "saved-a value");
  assert_eq!(std::fs::read_to_string(env.join("users/1/saved-b")).unwrap(), "his own");
  assert!(!env.join("users/12").exists());
  assert_eq!(mode(&env.join("users/1/api-key")), 0o600);
  assert!(env.join("api-key").is_file() && env.join("saved-a").is_file());
  assert_eq!(lines.len(), 2);
  assert!(lines.iter().all(|line| !line.contains("value")));
  assert_eq!(record["account"].as_str(), Some("1"));
  assert!(record["reason"].as_str().unwrap().contains("for account 1"));
  let names = |key: &str| -> Vec<String> {
    record[key]
      .as_array()
      .unwrap()
      .iter()
      .map(|name| name.as_str().unwrap().to_owned())
      .collect()
  };
  assert_eq!(names("copied"), ["api-key", "saved-a"]);
  assert_eq!(names("left"), ["saved-b"]);

  // The migration ran: a later deploy copies nothing, neither a name removed nor a secret saved since.
  std::fs::remove_file(env.join("users/1/saved-a")).unwrap();
  std::fs::write(env.join("saved-c"), "saved-c value").unwrap();
  assert!(copy_secrets(&config, &reqwest::Client::new()).await.unwrap().is_empty());
  assert!(!env.join("users/1/saved-a").exists() && !env.join("users/1/saved-c").exists());
}

#[tokio::test]
async fn where_account_1_is_no_administrator_the_migration_runs_once_copying_nothing() {
  let account = account(Some(&["user:12"])).await;
  let (root, path, _) = stood(&account.url);
  let env = root.path().join("env");
  let _set = set_beside(root.path());

  settle_relations(&path, &reqwest::Client::new()).await.unwrap();
  let config = Config::read(&path).unwrap();
  let lines = copy_secrets(&config, &reqwest::Client::new()).await.unwrap();

  assert_eq!(lines.len(), 1);
  assert!(lines[0].contains("holds no admin"), "{lines:?}");
  assert!(!env.join("users/1").exists());
  assert!(root.path().join(MIGRATION_RECORD).is_file());
  assert!(copy_secrets(&config, &reqwest::Client::new()).await.unwrap().is_empty());
}

#[tokio::test]
async fn a_machine_with_no_testbed_environment_copies_nothing() {
  let account = account(Some(ADMINS)).await;
  let (_root, path, _) = stood(&account.url);

  settle_relations(&path, &reqwest::Client::new()).await.unwrap();
  let config = Config::read(&path).unwrap();

  assert_eq!(saved_names(&config).unwrap(), None);
  assert!(copy_secrets(&config, &reqwest::Client::new()).await.unwrap().is_empty());
}

#[tokio::test]
async fn a_caller_that_is_gone_leaves_the_configuration_and_the_folder_and_keeps_its_token() {
  let (root, path, text) = stood("http://127.0.0.1:9");
  let env = root.path().join("env");
  let folder = env.join("node-callers");

  std::fs::create_dir_all(&folder).unwrap();
  std::fs::write(folder.join("tester-folded.toml"), "token_file = \"/dev/null\"\n").unwrap();

  let names = ["tester-caller".to_owned(), "tester-folded".to_owned()];
  let lines = drop_callers(&path, &names).unwrap();
  let settled = std::fs::read_to_string(&path).unwrap();
  let kept = text.split("[callers.tester-caller]").next().unwrap();

  assert_eq!(lines.len(), 2, "{lines:?}");
  assert_eq!(settled.trim_end(), kept.trim_end());
  assert_eq!(mode(&path), 0o640);
  assert!(!folder.join("tester-folded.toml").exists());
  assert!(env.join("tester-caller.token").exists());
  assert!(drop_callers(&path, &names).unwrap().is_empty());
}
