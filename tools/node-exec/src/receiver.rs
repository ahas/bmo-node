//! One message of a room, as the receiver keeps it (bmo-receiver's `docs/api.md`, 「Messages」): who sent it,
//! whether an agent did, and when. The receiver's address is the one the data root's `env/agency.env` names.

use std::path::Path;

use bmo_node_client::retry;
use node_server::relations::said;
use serde::Deserialize;

use crate::agency_env::{AgencyEnv, bearer};

static RETRY_SAID: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// What the receiver says of one message.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Line {
  pub sender_id: Option<i64>,
  /// The agent whose words these are; none on a person's line.
  pub agent_name: Option<String>,
  /// Epoch milliseconds.
  pub sent_at: i64,
}

pub struct Receiver {
  base: String,
  token: String,
  fallback: Option<String>,
  http: reqwest::Client,
}

impl Receiver {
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

  /// The receiver the data root names, asked under the unit's key where the data root holds one, with the
  /// receiver's token behind it.
  pub fn read(data_root: &Path) -> Result<Self, String> {
    let env = AgencyEnv::read(data_root, std::env::vars().collect())?;
    let named = |key: &str| env.named(key).ok_or_else(|| format!("{} names no {key}", env.file.display()));
    let base = named("BMO_RECEIVER_URL")?;
    let old = named("BMO_RECEIVER_TOKEN_FILE").and_then(|path| {
      std::fs::read_to_string(&path)
        .map(|text| text.trim().to_owned())
        .map_err(|_| format!("the receiver's token file {path} cannot be read"))
    });
    let (token, fallback) = bearer(data_root, old)?;
    let mut receiver = Self::new(base, token);

    receiver.fallback = fallback.filter(|token| !token.is_empty());
    Ok(receiver)
  }

  /// The message `message` of the room `room`, or why it could not be read.
  pub async fn message(&self, room: i64, message: i64) -> Result<Line, String> {
    let address = format!("{}/rooms/{room}/messages/{message}", self.base);
    let request = self.http.get(address).bearer_auth(&self.token);
    let answer = retry::send(request, self.fallback.as_deref(), &RETRY_SAID, "receiver")
      .await
      .map_err(|why| format!("the receiver did not answer: {why}"))?;
    let status = answer.status().as_u16();
    let text = answer.text().await.unwrap_or_default();

    serde_json::from_str(&text)
      .ok()
      .filter(|_| status == 200)
      .ok_or_else(|| format!("the receiver answered {status} to the message: {}", said(&text)))
  }
}
