//! A question a node tool puts to a person through the job service, and whether that person settled it with a
//! choice: the removal of a node is asked of the person it belongs to before it is made (docs/tools.md, 「The node
//! tools」). A command run on a node asks nobody: reaching the node is the whole of its permission.

use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use bmo_node_client::retry;
use serde_json::{Value, json};

use crate::key::unit_key;

/// A question as the tool puts it: in the asker's name, to the person of the account named, where one is, and in
/// these words.
#[derive(Clone, Copy, Debug)]
pub struct Asked<'a> {
  pub asker: &'a str,
  /// The account whose person answers; none where agency names no account the machine belongs to.
  pub answerer: Option<&'a str>,
  pub text: &'a str,
}

/// The job service as the tool asks it: its address and token as the data root's `env/agency.env` names them.
pub struct Questions {
  base: String,
  token: String,
  /// The job service token the configuration names, which a call goes once more under where the job service
  /// refuses the key the first carries.
  fallback: Option<String>,
  http: reqwest::Client,
}

/// Whether a call made once more under the old token has been told of in this process.
static RETRY_SAID: AtomicBool = AtomicBool::new(false);

impl Questions {
  /// The job service at `base`, asked with `token`, on the road the base transport gives it
  /// (bmo-app-sdk's `docs/transport.md`): its socket where one answers beside its port on this
  /// machine, the address itself for a job service elsewhere.
  pub fn new(base: &str, token: &str) -> Self {
    Self {
      base: base.trim_end_matches('/').to_owned(),
      token: token.to_owned(),
      fallback: None,
      http: bmo_app_transport::apply(reqwest::Client::builder().timeout(Duration::from_secs(20)), base)
        .build()
        .expect("a client with no TLS always builds"),
    }
  }

  /// The same job service, its call made once more under `token` where it answers 401 or 403 to the first.
  pub fn with_fallback(mut self, token: Option<String>) -> Self {
    self.fallback = token.filter(|token| !token.is_empty());
    self
  }

  /// The job service agency's configuration names, a variable of this process's own environment standing first.
  /// Where the data root holds the unit's key it is the bearer, and the token is the one a refusal of the key is
  /// retried under; with no key the token is the bearer.
  pub fn read(data_root: &Path) -> Result<Self, String> {
    Self::read_in(data_root, std::env::vars().collect())
  }

  /// As `read`, over the variables `environment` names in place of this process's own.
  pub fn read_in(data_root: &Path, environment: Vec<(String, String)>) -> Result<Self, String> {
    let file = data_root.join("env/agency.env");
    let mut pairs: Vec<(String, String)> = match dotenvy::from_path_iter(&file) {
      Ok(pairs) => pairs.filter_map(Result::ok).collect(),
      Err(why) => return Err(format!("{} cannot be read: {why}", file.display())),
    };

    pairs.extend(environment);

    let named =
      |key: &str| pairs.iter().rev().find(|(name, _)| name == key).map(|(_, value)| value.clone());
    let base = named("BMO_JOB_URL").ok_or_else(|| format!("{} names no job service", file.display()))?;
    let old = named("BMO_JOB_TOKEN");
    let (token, fallback) = match unit_key(data_root) {
      Some(key) => (key, old),
      None => (old.ok_or_else(|| format!("{} names no job service token", file.display()))?, None),
    };

    let http =
      bmo_app_transport::apply(reqwest::Client::builder().timeout(Duration::from_secs(20)), base.as_str())
        .build()
        .expect("a client with no TLS always builds");

    Ok(Self {
      base: base.trim_end_matches('/').to_owned(),
      token,
      fallback: fallback.filter(|token| !token.is_empty()),
      http,
    })
  }

  /// The person asked the question, with the two choices given; `recommended`, one of them word for word, is the
  /// answer the asker would take by itself, beside `recommended_why`, the one line saying why it would, which is
  /// what settles the question once the asked person's wait runs out. The question's number answered.
  pub async fn ask_choosing(
    &self,
    asked: Asked<'_>,
    choices: [&str; 2],
    recommended: &str,
    recommended_why: &str,
  ) -> Result<i64, String> {
    let mut body = json!({
      "askerName": asked.asker,
      "text": asked.text,
      "choices": choices,
      "addressee": "person",
      "recommendation": { "answer": recommended, "why": recommended_why },
    });

    // The job service names the account whose person answers, so the question reaches the machine's owner and not
    // whoever the asker's own work leads to (bmo-job's `docs/api.md`, 「The addressee」).
    if let Some(account) = asked.answerer {
      body["addresseeAccount"] = json!(account);
    }

    let request = self.http.post(format!("{}/questions", self.base)).bearer_auth(&self.token).json(&body);
    let answer = retry::send(request, self.fallback.as_deref(), &RETRY_SAID, "the job service")
      .await
      .map_err(|why| format!("the job service did not answer: {why}"))?;
    let status = answer.status().as_u16();
    let read: Value = answer.json().await.unwrap_or(Value::Null);

    read["id"]
      .as_i64()
      .filter(|_| status == 201)
      .ok_or_else(|| format!("the job service answered {status}: {read}"))
  }

  /// Whether question `id` asks `text` and a person settled it choosing `choice`. A question still open, answered
  /// otherwise, settled by its recommendation or by a supervisor is no such choice.
  pub async fn chosen(&self, id: i64, text: &str, choice: &str) -> Result<bool, String> {
    let question = self.get(&format!("/questions/{id}")).await?;

    if question["text"].as_str() != Some(text) || question["state"] != "answered" {
      return Ok(false);
    }

    let replies = self.get(&format!("/questions/{id}/replies")).await?;

    Ok(replies["items"].as_array().into_iter().flatten().any(|reply| {
      reply["settles"] == true && reply["source"] == "person" && reply["choice"].as_str() == Some(choice)
    }))
  }

  async fn get(&self, path: &str) -> Result<Value, String> {
    let request = self.http.get(format!("{}{path}", self.base)).bearer_auth(&self.token);
    let answer = retry::send(request, self.fallback.as_deref(), &RETRY_SAID, "the job service")
      .await
      .map_err(|why| format!("the job service did not answer: {why}"))?;
    let status = answer.status().as_u16();

    if status != 200 {
      return Err(format!("the job service answered {status} to {path}"));
    }

    answer
      .json()
      .await
      .map_err(|why| format!("the job service's answer does not read: {why}"))
  }
}
