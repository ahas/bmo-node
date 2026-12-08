//! The settle a deployment runs before its flip (docs/api.md, 「Settings an earlier install wrote」), against a
//! stand-in of the account service's relation subjects: a configuration shaped like one an earlier install wrote
//! gains `[relations]` and keeps every other line, a failing account service leaves it as it was, and
//! the saved secrets are copied into the earliest administrator's folder while the service's own files stay out.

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
use node_server::settle::{copy_secrets, saved_names, settle_relations};
use serde_json::{Value, json};

const WEB_TOKEN: &str = "web-server-token";

/// What the stand-in was asked: each question's bearer and body.
type Asked = Arc<Mutex<Vec<(Option<String>, Value)>>>;

/// A stand-in of the account service answering `/relations/subjects` with `subjects`, or 503 where it is down.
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

async fn account(up: bool) -> Account {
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
          asked.lock().unwrap().push((bearer, body.0));

          let answer: Response = if up {
            axum::Json(json!({ "subjects": ["user:12", "unit:7", "user:3"] })).into_response()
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
scope_variable = "BMO_TURN_AGENT"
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
  let account = account(true).await;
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
    vec![(Some(WEB_TOKEN.to_owned()), json!({ "relation": "admin", "object": "platform:root" }))]
  );

  // A file naming the relations already is left as it is.
  assert!(settle_relations(&link, &http).await.unwrap().is_empty());
  assert_eq!(std::fs::read_to_string(&path).unwrap(), settled);
}

#[tokio::test]
async fn an_account_service_that_does_not_answer_leaves_the_configuration_as_it_was() {
  let account = account(false).await;
  let (_root, path, text) = stood(&account.url);

  let refused = settle_relations(&path, &reqwest::Client::new()).await.unwrap_err();

  assert!(refused.contains("is left as it was"), "{refused}");
  assert!(refused.contains("503: the store is down"), "{refused}");
  assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
  assert!(!path.with_extension("toml.settling").exists());
}

#[tokio::test]
async fn the_administrators_saved_secrets_are_copied_once_and_the_service_files_stay_out() {
  let account = account(true).await;
  let (root, path, _) = stood(&account.url);
  let env = root.path().join("env");
  let set = tempfile::tempdir().unwrap();
  let outside = tempfile::tempdir().unwrap();
  let checkout = set.path().join("services/tester");

  std::fs::create_dir_all(&checkout).unwrap();
  std::fs::write(
    set.path().join("presets.toml"),
    "[[repository]]\nname = \"tester\"\nfolder = \"services/tester\"\n",
  )
  .unwrap();
  std::fs::write(checkout.join("install.toml"), "[[token]]\nname = \"t\"\nfile = \"env/service.token\"\n")
    .unwrap();
  std::fs::write(checkout.join("bmo-app.toml"), "[[settings]]\nfile = \"env/app.toml\"\ntext = \"\"\n")
    .unwrap();
  std::fs::write(
    checkout.join("testbed.toml"),
    "[deploy]\nenv_links = [{ link = \"x.toml\", target = \"env/linked.toml\" }]\n",
  )
  .unwrap();
  std::fs::write(
    outside.path().join("install.toml"),
    "[[line]]\nfile = \"env/extra.env\"\nkey = \"K\"\nvalue = \"v\"\n",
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
    "service.token",
    "app.toml",
    "linked.toml",
    "extra.env",
    "saved-a",
    "saved-b",
    ".hidden",
    "x.previous",
  ] {
    std::fs::write(env.join(name), format!("{name} value")).unwrap();
  }
  std::fs::create_dir_all(env.join("folder")).unwrap();
  std::os::unix::fs::symlink(env.join("saved-a"), env.join("linked-a")).unwrap();
  std::fs::create_dir_all(env.join("users/3")).unwrap();
  std::fs::write(env.join("users/3/saved-b"), "his own").unwrap();

  settle_relations(&path, &reqwest::Client::new()).await.unwrap();
  let config = Config::read(&path).unwrap();
  let candidates = saved_names(&config).unwrap().unwrap();
  let lines = copy_secrets(&config, &reqwest::Client::new()).await.unwrap();

  // The settled configuration, the account service's files and the testbed's are no service's declared file here.
  assert_eq!(
    candidates,
    [
      "node.toml",
      "saved-a",
      "saved-b",
      "testbed.env",
      "tester-caller.token",
      "web.env",
      "web.token"
    ]
  );
  // The earliest administrator alone, the lowest id and not the first in the answer, holds the copies.
  assert_eq!(std::fs::read_to_string(env.join("users/3/saved-a")).unwrap(), "saved-a value");
  assert_eq!(std::fs::read_to_string(env.join("users/3/saved-b")).unwrap(), "his own");
  assert!(!env.join("users/12").exists() && !env.join("users/7").exists());
  assert!(!env.join("users/3/service.token").exists());
  assert!(!env.join("users/3/.hidden").exists());
  assert!(!env.join("users/3/linked-a").exists());
  assert_eq!(mode(&env.join("users/3/saved-a")), 0o600);
  assert!(env.join("saved-a").is_file() && env.join("saved-b").is_file());
  assert_eq!(lines.len(), 6);
  assert!(lines.iter().all(|line| !line.contains("value")));

  // A name copied once is not copied again after its owner removes it.
  std::fs::remove_file(env.join("users/3/saved-a")).unwrap();
  assert!(copy_secrets(&config, &reqwest::Client::new()).await.unwrap().is_empty());
  assert!(!env.join("users/3/saved-a").exists());
}

#[tokio::test]
async fn a_machine_with_no_testbed_environment_copies_nothing() {
  let account = account(true).await;
  let (_root, path, _) = stood(&account.url);

  settle_relations(&path, &reqwest::Client::new()).await.unwrap();
  let config = Config::read(&path).unwrap();

  assert_eq!(saved_names(&config).unwrap(), None);
  assert!(copy_secrets(&config, &reqwest::Client::new()).await.unwrap().is_empty());
}
