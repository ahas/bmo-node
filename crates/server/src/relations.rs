//! Whether an account owns a node, asked of the account service's relation tuples (docs/nodes.md, 「Who reaches a
//! node」): one `POST /relations/check` of `owner` on the node's object for the account's user, with the token read
//! out of its file for that one request. The service keeps no rule of its own and nothing of the answer.

use std::path::PathBuf;

use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use serde_json::{Value, json};

/// The object a node stands as among the relations: agency files a node under its owners and writes their
/// `owner` tuples on it (agency's `docs/person-nodes.md`, 「An organisation's nodes」).
pub fn node_object(node: &str) -> String {
  format!("agency/node:{node}")
}

/// The object the node list itself stands as: `editor` on it lets an account register a machine no record names
/// yet, which no owner can be written on before it is listed.
pub const NODE_LIST: &str = "node/list:nodes";

/// The relation that lets an account add to the node list.
pub const EDITOR: &str = "editor";

/// The relation that lets an account onto a node: a written owner, the account's own or one of a unit it stands
/// in, which no standing on the platform holds by itself.
pub const OWNER: &str = "owner";

/// The subject an account stands as, or none where its id is no decimal number, which names no user.
pub fn user(account: &str) -> Option<String> {
  (!account.is_empty() && account.bytes().all(|byte| byte.is_ascii_digit()))
    .then(|| format!("user:{account}"))
}

/// The account service's relations: its base address and the file the token presented there is kept in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Relations {
  pub url: String,
  pub token_file: PathBuf,
  /// The key of the unit asking, this service's or a hosted tool's, which a question carries beside the token;
  /// none where the data root holds no key, which asks under the token alone.
  pub key: Option<String>,
}

// What a name is escaped by in a path segment or a query value: every character but the ones RFC 3986 leaves
// unreserved, which go as they are, since agency matches a path segment as it was written and never decodes it.
const ESCAPED: &AsciiSet = &NON_ALPHANUMERIC.remove(b'-').remove(b'.').remove(b'_').remove(b'~');

/// A name written into an address to agency, escaped where it must be and as it is otherwise, so a node's name
/// such as `u1-cdd7da85` reaches agency as the very name its records hold.
pub fn encoded(value: &str) -> String {
  utf8_percent_encode(value, ESCAPED).to_string()
}

// How much of an answer's body a reason quotes at most, in characters.
const QUOTED: usize = 200;

/// What an answer's body said, for a reason to name: its `error` where it is the error shape a unit of the
/// platform answers, else its text as it came, cut to a length a reason carries, or that it was empty.
pub fn said(body: &str) -> String {
  let error = serde_json::from_str::<Value>(body)
    .ok()
    .and_then(|value| value.get("error").and_then(Value::as_str).map(str::to_owned));
  let text = error.unwrap_or_else(|| body.trim().to_owned());

  match text.chars().count() {
    0 => "an empty body".to_owned(),
    count if count > QUOTED => format!("{}…", text.chars().take(QUOTED).collect::<String>()),
    _ => text,
  }
}

impl Relations {
  /// The address a check is posted to.
  pub fn check_address(&self) -> String {
    format!("{}/relations/check", self.url.trim_end_matches('/'))
  }

  /// Whether `account` owns `node` as the account service answers it, or why it could not be read.
  pub async fn owns(&self, http: &reqwest::Client, account: &str, node: &str) -> Result<bool, String> {
    self.holds(http, account, OWNER, &node_object(node)).await
  }

  /// Whether `account` holds `relation` on `object` as the account service answers it, or why it could not be
  /// read, naming what it answered. An account that names no user holds nothing, and is not asked.
  pub async fn holds(
    &self,
    http: &reqwest::Client,
    account: &str,
    relation: &str,
    object: &str,
  ) -> Result<bool, String> {
    let Some(subject) = user(account) else {
      return Ok(false);
    };
    let body = self
      .asked(http, "check", json!({ "subject": subject, "relation": relation, "object": object }))
      .await?;

    body.get("allowed").and_then(Value::as_bool).ok_or_else(|| {
      format!(
        "the account service answered the relation check no allowed: {}",
        said(&body.to_string())
      )
    })
  }

  /// The accounts holding `relation` on `object` as written tuples, by id, as the account service answers them;
  /// a subject that is no user, a unit among them, is left out.
  pub async fn accounts(
    &self,
    http: &reqwest::Client,
    relation: &str,
    object: &str,
  ) -> Result<Vec<String>, String> {
    let body = self.asked(http, "subjects", json!({ "relation": relation, "object": object })).await?;
    let subjects = body.get("subjects").and_then(Value::as_array).ok_or_else(|| {
      format!(
        "the account service answered the relation subjects no subjects: {}",
        said(&body.to_string())
      )
    })?;

    Ok(
      subjects
        .iter()
        .filter_map(Value::as_str)
        .filter_map(|subject| subject.strip_prefix("user:"))
        .filter(|account| user(account).is_some())
        .map(str::to_owned)
        .collect(),
    )
  }

  // One question posted to `/relations/<what>` with the token read out of its file for it: the answer's body, or
  // why it could not be read, naming what the account service answered.
  async fn asked(&self, http: &reqwest::Client, what: &str, question: Value) -> Result<Value, String> {
    let token = std::fs::read_to_string(&self.token_file).map_err(|_| {
      format!("the account service's token file {} cannot be read", self.token_file.display())
    })?;
    let address = format!("{}/relations/{what}", self.url.trim_end_matches('/'));
    let mut ask = http.post(address).bearer_auth(token.trim()).json(&question);

    // Under the caller's key where the data root holds one; the account service still takes the token.
    if let Some(key) = self.key.as_deref() {
      ask = ask.header(bmo_chain::CALLER_KEY, key);
    }

    let answer = ask
      .send()
      .await
      .map_err(|why| format!("the account service did not answer the relation {what}: {why}"))?;
    let status = answer.status().as_u16();
    let text = answer.text().await.unwrap_or_default();

    if status != 200 {
      return Err(format!("the account service answered the relation {what} {status}: {}", said(&text)));
    }

    serde_json::from_str(&text)
      .map_err(|_| format!("the account service answered the relation {what} no JSON: {}", said(&text)))
  }
}
