//! The agent that watches a PC's screen, asked at the model gateway, and its answer read line by line as it comes
//! (docs/tools.md, 「The PC tool」). Its provider, model and thinking are the agent's settings.

use std::fmt;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use futures_util::StreamExt;
use reqwest::{Client, Response};
use serde_json::{Value, json};
use sse_stream::SseStream;

use crate::millis;

/// The model name that asks the agent of the feature `screen-watcher`.
pub const MODEL: &str = "agent:screen-watcher";
/// The model gateway's address where the configuration names none.
pub const ADDRESS: &str = "http://127.0.0.1:18030";
/// The gateway's own key, under the data root.
pub const KEY_FILE: &str = "env/llm-gateway.key";
/// How long the gateway is given to say whether the agent would answer.
const READY_WITHIN: Duration = Duration::from_secs(5);
/// The gateway's codes of an agent that rests, which asking again does not change.
const OFF_CODE: &str = "function-off";
const RESTING_CODES: [&str; 5] = [OFF_CODE, "unknown-agent", "agent-off", "no-road", "road-closed"];

/// The most one answer may run to: a few orders, or what changed.
const ANSWER_TOKENS: u32 = 300;

/// Names a request as a watching's, which the model gateway lends a node to.
const WATCH_HEADER: &str = "x-bmo-watch";
/// How long the gateway held the request in its line, and how many ran on its node beside it.
const WAITED_HEADER: &str = "x-bmo-waited-ms";
const BESIDE_HEADER: &str = "x-bmo-beside";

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

/// The agent this deployment watches screens with.
#[derive(Clone, Debug)]
pub struct Watcher {
  address: String,
  model: String,
  key_file: PathBuf,
  http: Client,
  pub pace: Pace,
}

/// Why the gateway gave no answer.
#[derive(Clone, Debug)]
pub struct Refusal {
  /// The gateway's sentence where it refused with one.
  pub why: String,
  code: Option<String>,
}

impl Refusal {
  pub(crate) fn failed(why: impl Into<String>) -> Self {
    Self {
      why: why.into(),
      code: None,
    }
  }

  async fn of(answer: Response) -> Self {
    let status = answer.status().as_u16();
    let body: Value = answer.json().await.unwrap_or_default();

    Self {
      why: body["error"]["message"]
        .as_str()
        .map_or_else(|| format!("the model answered {status}"), str::to_owned),
      code: body["error"]["code"].as_str().map(str::to_owned),
    }
  }

  /// Whether the feature is switched off.
  pub fn off(&self) -> bool {
    self.code.as_deref() == Some(OFF_CODE)
  }

  /// Whether the agent rests, so that asking again changes nothing.
  pub fn rests(&self) -> bool {
    self.code.as_deref().is_some_and(|code| RESTING_CODES.contains(&code))
  }
}

impl fmt::Display for Refusal {
  fn fmt(&self, to: &mut fmt::Formatter<'_>) -> fmt::Result {
    to.write_str(&self.why)
  }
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

impl Watcher {
  /// The screen watching agent of the gateway at `address`, asked under the gateway's key of `data_root`.
  pub fn screen(address: &str, data_root: &Path) -> Self {
    Self::new(address, MODEL, data_root.join(KEY_FILE))
  }

  /// The model named `model` at the gateway at `address`, asked under the key in `key_file`.
  pub fn new(address: &str, model: &str, key_file: PathBuf) -> Self {
    let address = address.trim_end_matches('/').to_owned();
    let http = bmo_app_transport::apply(Client::builder(), &address)
      .build()
      .expect("a client with no TLS always builds");

    Self {
      address,
      model: model.to_owned(),
      key_file,
      http,
      pace: Pace::default(),
    }
  }

  /// The key asked under; none where this machine holds no gateway key, so nothing is watched.
  pub fn key(&self) -> Result<Option<String>, String> {
    let shown = self.key_file.display();
    let key = match std::fs::read_to_string(&self.key_file) {
      Ok(key) => key,
      Err(why) if why.kind() == ErrorKind::NotFound => return Ok(None),
      Err(why) => return Err(format!("the key file {shown} could not be read: {why}")),
    };

    match key.trim() {
      "" => Err(format!("the key file {shown} is empty")),
      key => Ok(Some(key.to_owned())),
    }
  }

  /// The key to watch under once the gateway says the agent would answer; none where this machine holds no key.
  pub async fn ready(&self) -> Result<Option<String>, Refusal> {
    let Some(key) = self.key().map_err(Refusal::failed)? else {
      return Ok(None);
    };
    let answer = self
      .http
      .get(format!("{}/v1/models/{}", self.address, self.model))
      .bearer_auth(&key)
      .timeout(READY_WITHIN)
      .send()
      .await
      .map_err(|why| Refusal::failed(format!("the model gateway did not answer: {why}")))?;

    if !answer.status().is_success() {
      return Err(Refusal::of(answer).await);
    }

    Ok(Some(key))
  }

  /// The model's answer to `messages`, each piece of it handed to `said` as it comes.
  pub async fn send(
    &self,
    key: &str,
    messages: Vec<Value>,
    mut said: impl FnMut(&str),
  ) -> Result<Reply, Refusal> {
    let body = json!({
      "model": self.model,
      "stream": true,
      "stream_options": { "include_usage": true },
      "temperature": 0,
      "max_tokens": ANSWER_TOKENS,
      "messages": messages,
    });

    let asked = Instant::now();
    let answer = self
      .http
      .post(format!("{}/v1/chat/completions", self.address))
      .bearer_auth(key)
      .header(WATCH_HEADER, "1")
      .json(&body)
      .send()
      .await
      .map_err(|why| Refusal::failed(format!("the model did not answer: {why}")))?;

    if !answer.status().is_success() {
      return Err(Refusal::of(answer).await);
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
      let event = event.map_err(|why| Refusal::failed(format!("the model's answer broke off: {why}")))?;
      let Some(data) = event.data.filter(|data| data != "[DONE]") else {
        continue;
      };
      let data: Value = serde_json::from_str(&data)
        .map_err(|why| Refusal::failed(format!("the model's answer does not read: {why}")))?;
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
