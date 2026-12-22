//! What the two hosted tools share of one call: its answer, the call read from standard input and answered on
//! standard output, and the node service and account service the data root's `env/node.toml` names.

use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use bmo_node_client::NodeClient;
use node_server::config::Config;
use node_server::relations::Relations;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::caller::Owners;

/// The host's tool result: a person's reading first, and what a program reads beside it.
#[derive(Debug, Serialize)]
pub struct Answer {
  pub content: Vec<Value>,
  #[serde(rename = "isError")]
  pub is_error: bool,
  #[serde(rename = "structuredContent", skip_serializing_if = "Option::is_none")]
  pub structured: Option<Value>,
}

impl Answer {
  pub fn said(text: String, structured: Value) -> Self {
    Self {
      content: vec![json!({ "type": "text", "text": text })],
      is_error: false,
      structured: Some(structured),
    }
  }

  /// A refusal saying why in English, and the step past it.
  pub fn refusal(why: impl Into<String>) -> Self {
    Self {
      content: vec![json!({ "type": "text", "text": why.into() })],
      is_error: true,
      structured: None,
    }
  }

  /// The answer's text, as a person reads it.
  pub fn text(&self) -> String {
    self
      .content
      .iter()
      .filter_map(|one| one.get("text").and_then(Value::as_str))
      .collect::<Vec<_>>()
      .join("\n")
  }
}

/// The node service's client and the account service's relations as the data root's configuration names them,
/// each called under the unit's key where there is one, else under its token.
pub fn services(
  data_root: &Path,
  key: Option<String>,
) -> (Result<NodeClient, String>, Result<Owners, String>) {
  let config = Config::read(&data_root.join("env/node.toml"));
  let owners = match &config {
    Ok(config) => config
      .relations()
      .map(|relations| {
        Owners::new(Relations {
          key: key.clone(),
          ..relations
        })
      })
      .ok_or_else(|| {
        "the node service's configuration names no account service to say who owns a node".to_owned()
      }),
    Err(why) => Err(why.clone()),
  };

  (config.and_then(|config| node_client(&config, key)), owners)
}

/// The node service's client under the unit's key where there is one, the service token behind it for a node
/// service that refuses the key; the service token alone where there is none.
fn node_client(config: &Config, key: Option<String>) -> Result<NodeClient, String> {
  let address = config.local_address();

  match key {
    Some(key) => {
      NodeClient::new(&address, key).map(|client| client.with_fallback(Some(config.token.clone())))
    }
    None => NodeClient::new(&address, config.token.clone()),
  }
}

/// The call this process was handed, answered on standard output by `answer` over the data root the
/// environment names, where it names one.
pub async fn run_call<Handed: DeserializeOwned>(
  answer: impl AsyncFnOnce(Handed, Option<&Path>) -> Answer,
) -> ExitCode {
  let mut raw = String::new();

  if let Err(why) = std::io::stdin().read_to_string(&mut raw) {
    eprintln!("the call could not be read: {why}");
    return ExitCode::FAILURE;
  }

  let data_root = std::env::var_os("BMO_DATA_DIR").filter(|root| !root.is_empty()).map(PathBuf::from);

  write(&answer_to(&raw, data_root.as_deref(), answer).await)
}

/// The answer to the call `raw` holds, read as the tool's own shape and answered over `data_root`.
async fn answer_to<Handed: DeserializeOwned>(
  raw: &str,
  data_root: Option<&Path>,
  answer: impl AsyncFnOnce(Handed, Option<&Path>) -> Answer,
) -> Answer {
  match serde_json::from_str::<Handed>(raw) {
    Ok(handed) => answer(handed, data_root).await,
    Err(why) => Answer::refusal(format!("the call does not read: {why}")),
  }
}

fn write(answer: &Answer) -> ExitCode {
  let written = serde_json::to_string(answer)
    .map_err(std::io::Error::from)
    .and_then(|text| std::io::stdout().lock().write_all(text.as_bytes()));

  match written {
    Ok(()) => ExitCode::SUCCESS,
    Err(why) => {
      eprintln!("the answer could not be written: {why}");
      ExitCode::FAILURE
    }
  }
}
