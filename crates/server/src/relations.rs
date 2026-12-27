//! Who owns a node, who may use the services on it, and the tuples that say so, asked of and written to the
//! account service's relation store (docs/nodes.md, 「Who reaches a node」): checks are posted as one
//! `POST /relations/check` or a batched `POST /relations/checks`, subjects are read by `POST
//! /relations/subjects`, and the tuples this service speaks are written and removed by `PUT /relations` and
//! `DELETE /relations`, each with the token read out of its file for that one request. The service keeps no
//! rule of its own and nothing of the answer.

use std::path::PathBuf;

use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use serde_json::{Value, json};

/// The object a node stands as among the relations: agency files a node under its owners and writes their
/// `owner` tuples on it, and this service writes the platform's own owner and the service users on it
/// (agency's `docs/person-nodes.md`, 「An organisation's nodes」; docs/nodes.md, 「Who reaches a node」).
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

/// The relation of a node's service users: the accounts and units assigned to use the services that run on
/// the node, which pass a run and a file transfer made for them beside the owners (docs/nodes.md, 「Who
/// reaches a node」). It stands alone: no owner holds it and it reaches no node by itself.
pub const MEMBER: &str = "member";

/// The relation that governs a node the platform itself owns: the account service answers it for the platform's
/// administrators, whom no `owner` reaches to a node (docs/nodes.md, 「Who reaches a node」).
pub const ADMIN: &str = "admin";

/// The platform's own subject, which holds `owner` alone on a node the platform keeps for no person or unit
/// (docs/nodes.md, 「Who reaches a node」).
pub const SYSTEM_ROOT: &str = "system:root";

/// The subject an account stands as, or none where its id is no decimal number, which names no user.
pub fn user(account: &str) -> Option<String> {
  (!account.is_empty() && account.bytes().all(|byte| byte.is_ascii_digit()))
    .then(|| format!("user:{account}"))
}

/// Whether `subject` names someone a node may take as a service user: a user or an organisation unit, each by
/// its decimal id. The platform's own subject is no service user; it owns nodes alone.
pub fn is_service_subject(subject: &str) -> bool {
  match subject.split_once(':') {
    Some(("user" | "unit", id)) => !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit()),
    _ => false,
  }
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

/// The two relations that let an account have a run made or a file moved on a node: `member` and `admin` on a
/// node the platform owns, `owner` and `member` on any other.
pub fn serving(system: bool) -> [&'static str; 2] {
  if system { [MEMBER, ADMIN] } else { [OWNER, MEMBER] }
}

impl Relations {
  /// The address a check is posted to.
  pub fn check_address(&self) -> String {
    format!("{}/relations/check", self.url.trim_end_matches('/'))
  }

  /// Whether `account` may have a run made or a file moved on `node`: on a node a person or a unit owns, it owns
  /// the node or stands among its service users; on a node the platform owns (`system`), it stands among its
  /// service users or is an administrator, as the account service answers it in one batched check, or why it
  /// could not be read. An account that names no user does neither, and is not asked.
  pub async fn serves(
    &self,
    http: &reqwest::Client,
    account: &str,
    node: &str,
    system: bool,
  ) -> Result<bool, String> {
    let Some(subject) = user(account) else {
      return Ok(false);
    };
    let object = node_object(node);
    let relations = serving(system);
    let checks: Vec<Value> = relations
      .into_iter()
      .map(|relation| json!({ "subject": subject, "relation": relation, "object": object }))
      .collect();
    let body = self.asked(http, "checks", json!({ "checks": checks })).await?;
    let allowed = body.get("allowed").and_then(Value::as_array).ok_or_else(|| {
      format!(
        "the account service answered the relation checks no allowed: {}",
        said(&body.to_string())
      )
    })?;

    Ok(allowed.iter().any(|one| one.as_bool() == Some(true)))
  }

  /// The subjects holding `owner` on `node` as written tuples, each as the account service answers it: a
  /// `user:<id>`, a `unit:<id>` or `system:root` where the platform owns the node. Whether the list is empty,
  /// holds `system:root` or holds a person or a unit is what tells an ownerless node, a system node and an
  /// owned node apart (docs/nodes.md, 「Who reaches a node」).
  pub async fn owners_of(&self, http: &reqwest::Client, node: &str) -> Result<Vec<String>, String> {
    self.subjects_of(http, OWNER, &node_object(node)).await
  }

  /// The subjects holding `member` on `node` as written tuples: its service users, `user:<id>` and `unit:<id>`.
  pub async fn members_of(&self, http: &reqwest::Client, node: &str) -> Result<Vec<String>, String> {
    self.subjects_of(http, MEMBER, &node_object(node)).await
  }

  /// Writes `subject` as a service user of `node`.
  pub async fn grant_member(
    &self,
    http: &reqwest::Client,
    node: &str,
    subject: &str,
  ) -> Result<(), String> {
    self.write(http, reqwest::Method::PUT, subject, MEMBER, &node_object(node)).await
  }

  /// Takes `subject` off the service users of `node`, changing nothing where it is not one.
  pub async fn revoke_member(
    &self,
    http: &reqwest::Client,
    node: &str,
    subject: &str,
  ) -> Result<(), String> {
    self.write(http, reqwest::Method::DELETE, subject, MEMBER, &node_object(node)).await
  }

  /// Writes the platform's own owner on `node`.
  pub async fn grant_system_owner(&self, http: &reqwest::Client, node: &str) -> Result<(), String> {
    self.write(http, reqwest::Method::PUT, SYSTEM_ROOT, OWNER, &node_object(node)).await
  }

  /// Takes the platform's own owner off `node`, changing nothing where it does not stand.
  pub async fn revoke_system_owner(&self, http: &reqwest::Client, node: &str) -> Result<(), String> {
    self.write(http, reqwest::Method::DELETE, SYSTEM_ROOT, OWNER, &node_object(node)).await
  }

  /// Takes the tuples this service speaks off `node`: its service users and the platform's own owner, each
  /// where it stands. The owners agency writes for a person or a unit are agency's and stay.
  pub async fn clear_node(&self, http: &reqwest::Client, node: &str) -> Result<(), String> {
    let object = node_object(node);

    for subject in self.members_of(http, node).await? {
      self.write(http, reqwest::Method::DELETE, &subject, MEMBER, &object).await?;
    }

    for subject in self.owners_of(http, node).await? {
      if subject == SYSTEM_ROOT {
        self.write(http, reqwest::Method::DELETE, &subject, OWNER, &object).await?;
      }
    }

    Ok(())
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
    Ok(
      self
        .subjects_of(http, relation, object)
        .await?
        .into_iter()
        .filter_map(|subject| subject.strip_prefix("user:").map(str::to_owned))
        .filter(|account| user(account).is_some())
        .collect(),
    )
  }

  /// The sender numbers the account service links to `account`: the numbers its person's words stand under in
  /// the rooms.
  pub async fn senders(&self, http: &reqwest::Client, account: &str) -> Result<Vec<i64>, String> {
    let token = self.token()?;
    let address = format!("{}/users/{}/senders", self.url.trim_end_matches('/'), encoded(account));
    let mut ask = http.get(address).bearer_auth(token);

    if let Some(key) = self.key.as_deref() {
      ask = ask.header(bmo_chain::CALLER_KEY, key);
    }

    let answer = ask
      .send()
      .await
      .map_err(|why| format!("the account service did not answer the account's senders: {why}"))?;
    let status = answer.status().as_u16();
    let text = answer.text().await.unwrap_or_default();
    let senders = serde_json::from_str::<Value>(&text).ok().filter(|_| status == 200).and_then(|body| {
      body
        .get("senders")?
        .as_array()
        .map(|senders| senders.iter().filter_map(Value::as_i64).collect())
    });

    senders.ok_or_else(|| {
      format!("the account service answered the account's senders {status}: {}", said(&text))
    })
  }

  // Every subject holding `relation` on `object`, as the account service answers them.
  async fn subjects_of(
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

    Ok(subjects.iter().filter_map(Value::as_str).map(str::to_owned).collect())
  }

  // One tuple written to or taken off `/relations`: the answer must be 204, and any other is the reason naming
  // what the account service answered. Writing a tuple that stands already, and removing one that does not,
  // change nothing and answer 204.
  async fn write(
    &self,
    http: &reqwest::Client,
    method: reqwest::Method,
    subject: &str,
    relation: &str,
    object: &str,
  ) -> Result<(), String> {
    let token = self.token()?;
    let what = if method == reqwest::Method::PUT { "write" } else { "removal" };
    let answer = http
      .request(method, format!("{}/relations", self.url.trim_end_matches('/')))
      .bearer_auth(token)
      .json(&json!({ "subject": subject, "relation": relation, "object": object }))
      .send()
      .await
      .map_err(|why| format!("the account service did not answer the relation {what}: {why}"))?;
    let status = answer.status().as_u16();

    if status != 204 {
      return Err(format!(
        "the account service answered the relation {what} {status}: {}",
        said(&answer.text().await.unwrap_or_default())
      ));
    }

    Ok(())
  }

  // One question posted to `/relations/<what>` with the token read out of its file for it: the answer's body, or
  // why it could not be read, naming what the account service answered.
  async fn asked(&self, http: &reqwest::Client, what: &str, question: Value) -> Result<Value, String> {
    let token = self.token()?;
    let address = format!("{}/relations/{what}", self.url.trim_end_matches('/'));
    let mut ask = http.post(address).bearer_auth(token).json(&question);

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

  // The bearer token, read out of its file for the one request that needs it.
  fn token(&self) -> Result<String, String> {
    std::fs::read_to_string(&self.token_file)
      .map(|token| token.trim().to_owned())
      .map_err(|_| format!("the account service's token file {} cannot be read", self.token_file.display()))
  }
}
