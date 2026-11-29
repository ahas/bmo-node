//! A node's owners, read for a run (docs/nodes.md, 「A person's node」): the address the configuration names
//! asked for each run with the token read out of its file for that one request, and the accounts its
//! `owners` list answered. Nothing of the answer is kept.

use std::path::PathBuf;

use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use serde_json::Value;

/// Where a node's owners are read, and the file the token presented there is kept in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnersRead {
  /// The address asked, `{nodeName}` and `{caller}` standing for the node's and the caller's names.
  pub url: String,
  pub token_file: PathBuf,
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

/// An account as the read writes it, a number or a string alike; none for anything else.
fn account(value: &Value) -> Option<String> {
  match value {
    Value::Number(number) => Some(number.to_string()),
    Value::String(text) if !text.is_empty() => Some(text.clone()),
    _ => None,
  }
}

impl OwnersRead {
  /// The address asked for `node` on behalf of `caller`.
  pub fn address(&self, node: &str, caller: &str) -> String {
    self.url.replace("{nodeName}", &encoded(node)).replace("{caller}", &encoded(caller))
  }

  /// The accounts that own `node`, none where it is no one's, or why they could not be read, naming what the
  /// read answered.
  pub async fn owners(
    &self,
    http: &reqwest::Client,
    node: &str,
    caller: &str,
  ) -> Result<Vec<String>, String> {
    let token = std::fs::read_to_string(&self.token_file)
      .map_err(|_| format!("the owners' read's token file {} cannot be read", self.token_file.display()))?;
    let answer = http
      .get(self.address(node, caller))
      .bearer_auth(token.trim())
      .send()
      .await
      .map_err(|why| format!("the owners' read did not answer: {why}"))?;
    let status = answer.status().as_u16();
    let text = answer.text().await.unwrap_or_default();

    if status != 200 {
      return Err(format!("the owners' read answered {status}: {}", said(&text)));
    }

    let body = serde_json::from_str::<Value>(&text).unwrap_or(Value::Null);
    let listed = body
      .get("owners")
      .and_then(Value::as_array)
      .ok_or_else(|| format!("the owners' read answered no owners list: {}", said(&text)))?;

    listed
      .iter()
      .map(|one| {
        account(one).ok_or_else(|| format!("the owners' read answered an owner that is no account: {one}"))
      })
      .collect()
  }
}
