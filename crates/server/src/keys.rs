//! The units that call under a key of their own, and the relations this service keeps for them (docs/nodes.md,
//! 「Who reaches a node」): the relations its design allows, declared on the account service as the service starts; the
//! account service asked what the unit behind a key may do; and the owner of every node written as a relation on
//! the node's own object, `node/node:<name>`.

use std::collections::BTreeSet;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use axum::http::Method;
use bmo_chain::{CALLER_KEY, Chain, Designed, Verdict};
use bmo_node_client::nodes::Ownership;
use serde_json::{Value, json};
use store::nodes::Node;
use tokio::sync::Notify;

use crate::relations::{Relations, said, user};

/// The namespace of this service's objects, and of the key it calls the account service under.
pub const NAMESPACE: &str = "node";

/// The relations this service's design allows, each with why; compiled in and declared as the service starts.
pub const RELATIONS: &str = include_str!("../../../relations.toml");

/// How long the account service is asked again after it did not answer.
pub const PAUSE: Duration = Duration::from_secs(5);

/// How long one ask of the account service waits.
const WAIT: Duration = Duration::from_secs(10);

/// The object a node stands as in this service's own namespace.
pub fn own_node_object(node: &str) -> String {
  format!("{NAMESPACE}/node:{node}")
}

/// What a route asks of a key: the relation and the object of the route's kind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asked {
  pub relation: &'static str,
  pub object: String,
}

/// What the call at this method and route asks of the account service: a read asks `viewer`, any other method
/// `editor`, on the node list for the nodes, the checks and the hubs, on the node itself for its login and its PC, on the machine
/// for the hardware, and on the one object each of health and events stands as.
pub fn asked(method: &Method, route: &str, path: &str) -> Asked {
  // A watching's news is what stands on a person's screen and is told once, so reading it is no viewing.
  let read = (method == Method::GET || method == Method::HEAD) && !route.ends_with("/news");
  let relation = if read { "viewer" } else { "editor" };
  let name = path.trim_matches('/').split('/').nth(1).map(decoded);
  let object = match route {
    "/health" => format!("{NAMESPACE}/health:root"),
    "/events" => format!("{NAMESPACE}/stream:events"),
    "/nodes/{nodeName}/target"
    | "/nodes/{nodeName}/control"
    | "/nodes/{nodeName}/control/live"
    | "/nodes/{nodeName}/control/live/{talk}"
    | "/nodes/{nodeName}/watchings"
    | "/nodes/{nodeName}/watchings/{controller}"
    | "/nodes/{nodeName}/watchings/{controller}/news"
    | "/nodes/{nodeName}/watchings/{controller}/pause" => own_node_object(name.as_deref().unwrap_or("*")),
    "/machines" => format!("{NAMESPACE}/machine:*"),
    route if route.starts_with("/machines/") => {
      format!("{NAMESPACE}/machine:{}", name.as_deref().unwrap_or("*"))
    }
    _ => format!("{NAMESPACE}/list:nodes"),
  };

  Asked { relation, object }
}

fn decoded(segment: &str) -> String {
  percent_encoding::percent_decode_str(segment).decode_utf8_lossy().into_owned()
}

/// The account service as this service asks it and writes to it: the relations it names, and the key it calls under.
#[derive(Clone)]
pub struct Keys {
  relations: Relations,
  data_root: PathBuf,
  moved: Arc<Notify>,
  kept: Arc<Mutex<BTreeSet<String>>>,
  writing: Arc<tokio::sync::Mutex<()>>,
}

impl std::fmt::Debug for Keys {
  fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    formatter
      .debug_struct("Keys")
      .field("relations", &self.relations)
      .finish_non_exhaustive()
  }
}

/// Why a step with the account service did not end, and whether asking again may end it.
#[derive(Debug)]
pub struct Failed {
  pub why: String,
  pub retry: bool,
}

impl Failed {
  fn unreached(why: String) -> Self {
    Self { why, retry: true }
  }

  fn refused(why: String) -> Self {
    Self { why, retry: false }
  }
}

impl Keys {
  /// The account service the configuration names, with the data root the key stands under.
  pub fn new(relations: Relations, data_root: PathBuf) -> Self {
    Self {
      relations,
      data_root,
      moved: Arc::new(Notify::new()),
      kept: Arc::default(),
      writing: Arc::default(),
    }
  }

  /// The key this service calls the account service under, from the data root's `env/identity`.
  pub fn key(&self) -> Result<String, String> {
    bmo_chain::identity_key(&self.data_root, NAMESPACE)
  }

  /// The attachment of a service listening at `listening`, stated once the account service answers.
  pub async fn attach(&self, listening: SocketAddr) -> Result<(), String> {
    let token = std::fs::read_to_string(&self.relations.token_file).map_err(|_| {
      format!(
        "the account service's token file {} cannot be read",
        self.relations.token_file.display()
      )
    })?;

    crate::attach::announce(&self.relations.url, token.trim(), &self.key()?, listening, PAUSE).await
  }

  /// The relations of the design, read from the file compiled in.
  pub fn designed() -> Result<Vec<Designed>, String> {
    bmo_chain::read_designed(RELATIONS)
  }

  // The account service asked with the token its file holds now, so a changed token is taken up at once, and under
  // the key the data root holds now.
  fn chain(&self) -> Result<Chain, String> {
    let token = std::fs::read_to_string(&self.relations.token_file).map_err(|_| {
      format!(
        "the account service's token file {} cannot be read",
        self.relations.token_file.display()
      )
    })?;

    Ok(
      Chain::new(&self.relations.url, token.trim(), NAMESPACE, WAIT)
        .with_road(|builder, address| bmo_app_transport::apply(builder.no_proxy(), address))
        .keyed(self.key().ok()),
    )
  }

  /// Whether the unit the key belongs to holds `relation` on `object`, acting for `person` (`user:<id>`) where one is
  /// named, and which unit it is.
  pub async fn judge(
    &self,
    key: &str,
    relation: &str,
    object: &str,
    person: Option<&str>,
  ) -> Result<Verdict, String> {
    self.chain()?.check_caller(key, relation, object, person).await
  }

  /// The relations of the design declared once the account service answers; the line saying how it ended.
  pub async fn declare(&self) -> String {
    let lines = match Self::designed() {
      Ok(lines) => lines,
      Err(why) => return format!("the relations were not declared: {why}"),
    };
    let declared = async {
      let key = self.key()?;

      self
        .chain()?
        .declare_when_answered(&key, &lines, PAUSE)
        .await
        .map_err(|why| why.to_string())
    };

    match declared.await {
      Ok(()) => format!("the {} relations of the design are declared", lines.len()),
      Err(why) => format!("the relations were not declared: {why}"),
    }
  }

  /// Said when the list of nodes moved, so the owners written for it are brought up to it.
  pub fn moved(&self) {
    self.moved.notify_one();
  }

  /// Waits until the list of nodes has moved.
  pub async fn waits_for_a_move(&self) {
    self.moved.notified().await;
  }

  /// The owner every listed node stands under, written as a relation on its object in this service's namespace: a
  /// person's own PC the account it belongs to, and a machine of the platform `system:root`. An owner written before
  /// and no longer the node's is taken away, and so is the owner of a node no longer listed. A node whose owner the
  /// account service refuses keeps no later node from its own; the refusals are the error, the first named.
  pub async fn keep_owners(&self, nodes: &[Node]) -> Result<(), Failed> {
    let _one_at_a_time = self.writing.lock().await;
    let key = self.key().map_err(Failed::refused)?;
    let gone: Vec<String> = {
      let kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);

      kept
        .iter()
        .filter(|name| !nodes.iter().any(|node| &node.name == *name))
        .cloned()
        .collect()
    };
    let mut refused: Vec<String> = Vec::new();

    for name in &gone {
      match self.settle_owner(&key, name, None).await {
        Ok(()) => {
          self.kept.lock().unwrap_or_else(PoisonError::into_inner).remove(name);
        }
        Err(failed) if failed.retry => return Err(failed),
        Err(failed) => refused.push(format!("{}: {}", own_node_object(name), failed.why)),
      }
    }

    for node in nodes {
      self.kept.lock().unwrap_or_else(PoisonError::into_inner).insert(node.name.clone());

      match self.settle_owner(&key, &node.name, owner_of(node).as_deref()).await {
        Ok(()) => {}
        Err(failed) if failed.retry => return Err(failed),
        Err(failed) => refused.push(format!("{}: {}", own_node_object(&node.name), failed.why)),
      }
    }

    match refused.first() {
      Some(first) => Err(Failed::refused(format!("{} refused, the first {first}", refused.len()))),
      None => Ok(()),
    }
  }

  // The node's owner relations brought to `owner` alone among the persons and `system:root`.
  async fn settle_owner(&self, key: &str, node: &str, owner: Option<&str>) -> Result<(), Failed> {
    let object = own_node_object(node);
    let standing = self.owners(key, &object).await?;

    for subject in standing.iter().filter(|subject| Some(subject.as_str()) != owner) {
      self.write(key, reqwest::Method::DELETE, subject, &object).await?;
    }

    if let Some(owner) = owner
      && !standing.iter().any(|subject| subject == owner)
    {
      self.write(key, reqwest::Method::PUT, owner, &object).await?;
    }

    Ok(())
  }

  // The persons and `system:root` the account service lists as written owners of the object.
  async fn owners(&self, key: &str, object: &str) -> Result<Vec<String>, Failed> {
    let body = self
      .send(
        reqwest::Method::POST,
        "subjects",
        key,
        &json!({ "relation": "owner", "object": object }),
      )
      .await?;
    let subjects = body.get("subjects").and_then(Value::as_array).ok_or_else(|| {
      Failed::refused(format!(
        "the account service answered the relation subjects no subjects: {}",
        said(&body.to_string())
      ))
    })?;

    Ok(
      subjects
        .iter()
        .filter_map(Value::as_str)
        .filter(|subject| {
          *subject == "system:root" || subject.strip_prefix("user:").is_some_and(|id| user(id).is_some())
        })
        .map(str::to_owned)
        .collect(),
    )
  }

  async fn write(
    &self,
    key: &str,
    method: reqwest::Method,
    subject: &str,
    object: &str,
  ) -> Result<(), Failed> {
    self
      .send(method, "", key, &json!({ "subject": subject, "relation": "owner", "object": object }))
      .await
      .map(drop)
  }

  // One call on the account service's relations, under the key.
  async fn send(
    &self,
    method: reqwest::Method,
    what: &str,
    key: &str,
    body: &Value,
  ) -> Result<Value, Failed> {
    let token = std::fs::read_to_string(&self.relations.token_file).map_err(|_| {
      Failed::refused(format!(
        "the account service's token file {} cannot be read",
        self.relations.token_file.display()
      ))
    })?;
    let base = self.relations.url.trim_end_matches('/');
    let address = if what.is_empty() {
      format!("{base}/relations")
    } else {
      format!("{base}/relations/{what}")
    };
    let http = bmo_app_transport::apply(reqwest::Client::builder().no_proxy().timeout(WAIT), base)
      .build()
      .map_err(|why| Failed::refused(format!("no HTTP client: {why}")))?;
    let ask = http
      .request(method, address)
      .bearer_auth(token.trim())
      .header(CALLER_KEY, key)
      .json(body);

    let answer = ask
      .send()
      .await
      .map_err(|why| Failed::unreached(format!("the account service did not answer: {why}")))?;
    let status = answer.status().as_u16();
    let text = answer.text().await.unwrap_or_default();

    if status >= 500 {
      return Err(Failed::unreached(format!("the account service answered {status}: {}", said(&text))));
    }

    if !(200..300).contains(&status) {
      return Err(Failed::refused(format!("the account service answered {status}: {}", said(&text))));
    }

    Ok(serde_json::from_str(&text).unwrap_or(Value::Null))
  }
}

/// The subject that owns the node: the account a personal node belongs to, `system:root` for a machine of the
/// platform; none for a personal node that names no account.
pub fn owner_of(node: &Node) -> Option<String> {
  match node.ownership {
    Ownership::Shared => Some("system:root".to_owned()),
    Ownership::Personal => node.account.as_deref().and_then(user),
  }
}
