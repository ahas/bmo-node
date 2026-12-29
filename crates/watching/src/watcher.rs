//! The model that watches a PC's screen: where it is asked, as `env/pc-live.toml` names it, and its answer read
//! line by line as it comes (docs/tools.md, 「The PC tool」).

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use futures_util::StreamExt;
use reqwest::Client;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use sse_stream::SseStream;

use crate::millis;

/// The most one answer may run to: a few orders, or what changed.
const ANSWER_TOKENS: u32 = 300;

/// Names a request as a watching's, which the model gateway lends a node to.
const WATCH_HEADER: &str = "x-bmo-watch";
/// How long the gateway held the request in its line, and how many ran on its node beside it.
const WAITED_HEADER: &str = "x-bmo-waited-ms";
const BESIDE_HEADER: &str = "x-bmo-beside";

#[derive(Debug, Default, Deserialize)]
struct Settings {
  #[serde(default)]
  address: String,
  #[serde(default)]
  model: String,
  /// Under `env/`; `{account}` stands for the caller's account.
  #[serde(default)]
  key_file: String,
  /// What else each request of the model carries.
  #[serde(default)]
  body: Map<String, Value>,
}

/// How a watching is timed.
#[derive(Clone, Copy, Debug)]
pub struct Pace {
  /// The least time from one look to the next.
  pub gap: Duration,
  /// How long a screen that stays as it is goes unlooked at.
  pub idle: Duration,
  /// The oldest picture an answer is acted on: an answer from a look begun longer ago is late.
  pub stale: Duration,
  /// How long the watching goes on with no answer in time.
  pub late: Duration,
  /// How often the PC is told the watching goes on.
  pub seen: Duration,
  /// How long after a stroke the next of the same answer waits: the PC refuses a press where the screen changed
  /// since the picture named, and the stroke's own ink is such a change until a picture holds it.
  pub settle: Duration,
  /// How long the PC is given for its last line once told to end.
  pub last: Duration,
}

impl Default for Pace {
  fn default() -> Self {
    Self {
      gap: Duration::from_millis(400),
      idle: Duration::from_secs(3),
      stale: Duration::from_secs(4),
      late: Duration::from_secs(15),
      seen: Duration::from_secs(3),
      settle: Duration::from_millis(300),
      last: Duration::from_secs(30),
    }
  }
}

/// The model this deployment watches screens with.
#[derive(Clone, Debug)]
pub struct Watcher {
  address: String,
  model: String,
  key_file: String,
  body: Map<String, Value>,
  secrets: PathBuf,
  http: Client,
  pub pace: Pace,
}

/// What one request of the model cost; a part nothing told is absent.
#[derive(Clone, Copy, Debug, Default)]
pub struct Cost {
  pub waited_ms: Option<u64>,
  pub beside: Option<u64>,
  /// From the request to the first words of the answer.
  pub first_ms: Option<u64>,
  pub total_ms: u64,
  /// The prompt's tokens the model server had read already.
  pub cached_tokens: Option<u64>,
}

/// An answer read to its end.
#[derive(Debug)]
pub struct Reply {
  /// The words whole, as they came.
  pub words: String,
  /// Whether the length limit cut them off.
  pub cut: bool,
  pub cost: Cost,
}

/// One look: what the model is told, and the screen as a JPEG in base64.
pub struct Look {
  pub told: String,
  pub state: String,
  pub picture: String,
}

impl Watcher {
  /// The model `env/pc-live.toml` of the data root names; none where there is no file or it names no model.
  pub fn read(data_root: &Path) -> Result<Option<Self>, String> {
    let secrets = data_root.join("env");
    let text = match std::fs::read_to_string(secrets.join("pc-live.toml")) {
      Ok(text) => text,
      Err(why) if why.kind() == ErrorKind::NotFound => return Ok(None),
      Err(why) => return Err(format!("env/pc-live.toml could not be read: {why}")),
    };
    let settings: Settings =
      toml::from_str(&text).map_err(|why| format!("env/pc-live.toml does not read: {why}"))?;

    if settings.model.is_empty() {
      return Ok(None);
    }

    if settings.address.is_empty() || settings.key_file.is_empty() {
      return Err("env/pc-live.toml names a model and no address or key_file".to_owned());
    }

    let address = settings.address.trim_end_matches('/').to_owned();
    let http = bmo_app_transport::apply(Client::builder(), &address)
      .build()
      .expect("a client with no TLS always builds");

    Ok(Some(Self {
      address,
      http,
      model: settings.model,
      key_file: settings.key_file,
      body: settings.body,
      secrets,
      pace: Pace::default(),
    }))
  }

  /// The key `account` asks the model under.
  pub fn key(&self, account: &str) -> Result<String, String> {
    let name = self.key_file.replace("{account}", account);
    let key = std::fs::read_to_string(self.secrets.join(&name))
      .map_err(|why| format!("the key file {name} could not be read: {why}"))?;

    match key.trim() {
      "" => Err(format!("the key file {name} is empty")),
      key => Ok(key.to_owned()),
    }
  }

  /// The model's answer to one look, each line handed to `said` as it ends.
  pub async fn ask(&self, key: &str, look: Look, mut said: impl FnMut(&str)) -> Result<(), String> {
    let messages = vec![
      json!({ "role": "system", "content": look.told }),
      json!({ "role": "user", "content": [
        { "type": "text", "text": look.state },
        picture_part(&look.picture),
      ] }),
    ];
    let mut line = String::new();
    let reply = self
      .send(key, messages, |piece| {
        line.push_str(piece);

        while let Some(end) = line.find('\n') {
          said(line[..end].trim());
          line.drain(..=end);
        }
      })
      .await?;

    // A line the length limit cut off is not the order the model meant.
    if !reply.cut {
      said(line.trim());
    }

    Ok(())
  }

  /// The model's answer to `messages`, each piece of it handed to `said` as it comes.
  pub async fn send(
    &self,
    key: &str,
    messages: Vec<Value>,
    mut said: impl FnMut(&str),
  ) -> Result<Reply, String> {
    let mut body = Map::from_iter(
      [
        ("model", json!(self.model)),
        ("stream", json!(true)),
        ("stream_options", json!({ "include_usage": true })),
        ("temperature", json!(0)),
        ("max_tokens", json!(ANSWER_TOKENS)),
        ("messages", Value::Array(messages)),
      ]
      .map(|(name, value)| (name.to_owned(), value)),
    );
    body.extend(self.body.clone());

    let asked = Instant::now();
    let answer = self
      .http
      .post(format!("{}/chat/completions", self.address))
      .bearer_auth(key)
      .header(WATCH_HEADER, "1")
      .json(&body)
      .send()
      .await
      .map_err(|why| format!("the model did not answer: {why}"))?;

    if !answer.status().is_success() {
      return Err(format!("the model answered {}", answer.status().as_u16()));
    }

    let number = |name: &str| answer.headers().get(name)?.to_str().ok()?.parse().ok();
    let mut reply = Reply {
      words: String::new(),
      cut: false,
      cost: Cost {
        waited_ms: number(WAITED_HEADER),
        beside: number(BESIDE_HEADER),
        ..Cost::default()
      },
    };
    let mut events = std::pin::pin!(SseStream::from_bytes_stream(answer.bytes_stream()));

    while let Some(event) = events.next().await {
      let event = event.map_err(|why| format!("the model's answer broke off: {why}"))?;
      let Some(data) = event.data.filter(|data| data != "[DONE]") else {
        continue;
      };
      let data: Value =
        serde_json::from_str(&data).map_err(|why| format!("the model's answer does not read: {why}"))?;
      let piece = data["choices"][0]["delta"]["content"].as_str().unwrap_or_default();

      if !piece.is_empty() {
        reply.cost.first_ms.get_or_insert_with(|| millis(asked.elapsed()));
        reply.words.push_str(piece);
        said(piece);
      }

      reply.cut |= data["choices"][0]["finish_reason"] == "length";

      if let Some(cached) = data["usage"]["prompt_tokens_details"]["cached_tokens"].as_u64() {
        reply.cost.cached_tokens = Some(cached);
      }
    }

    reply.cost.total_ms = millis(asked.elapsed());

    Ok(reply)
  }
}

/// A screen as a request carries it.
pub(crate) fn picture_part(picture: &str) -> Value {
  json!({ "type": "image_url", "image_url": { "url": format!("data:image/jpeg;base64,{picture}") } })
}
