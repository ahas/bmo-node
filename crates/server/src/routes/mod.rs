//! Every route of docs/api.md, grouped by the resource it acts on: a run and a file transfer behind a
//! caller's own token or a unit's key, and every other route behind the service's token or a unit's key.

mod files;
mod hubs;
mod machines;
mod nodes;
mod runs;
mod stream;

use std::sync::Arc;

use axum::Router;
use axum::extract::{MatchedPath, Request, State};
use axum::http::header;
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use bmo_node_client::ErrorCode;
use node_check::rows::Hub;
use policy::nodes::NodeKind;
use store::nodes::Node;
use subtle::ConstantTimeEq;

use crate::Service;
use crate::keys;
use crate::relations;
use crate::reply::Reply;

pub type Shared = State<Arc<Service>>;

/// The route a caller makes a run on.
const RUNS: &str = "/nodes/{nodeName}/runs";

/// The route a caller moves a file on.
const FILE: &str = "/nodes/{nodeName}/file";

/// The routes a caller calls as itself, with its own token or its unit's key (docs/api.md, 「Wire format」).
const AS_CALLER: [&str; 2] = [RUNS, FILE];

/// Who a bearer names: the service's own token names no caller, a caller's names that caller, and any other is
/// taken for the key of a unit, which the account service says whose it is.
enum Bearer {
  Service,
  Caller(String),
  Key(String),
}

/// The caller a route is called as: named by its own token, or by a key whose unit the account service judges. The
/// middleware mints it, and only the routes `AS_CALLER` holds read it.
#[derive(Clone)]
pub enum Caller {
  Token(String),
  Key(String),
}

/// What a caller does on a node behind its own token, as a refusal names it.
#[derive(Clone, Copy)]
pub enum Doing {
  /// One command run there (docs/api.md, 「Runs」).
  Run,
  /// One file's bytes moved there (docs/api.md, 「File transfer」).
  File,
}

impl Doing {
  /// The words for the caller doing it, after "does not let the caller X".
  fn making(self) -> &'static str {
    match self {
      Self::Run => "make a run",
      Self::File => "move a file",
    }
  }

  /// The words for one act of it.
  fn thing(self) -> &'static str {
    match self {
      Self::Run => "a run",
      Self::File => "a file transfer",
    }
  }

  /// The same with none of it standing, in a sentence that lets nothing through.
  fn none(self) -> &'static str {
    match self {
      Self::Run => "no run",
      Self::File => "no file transfer",
    }
  }
}

/// A node a caller was let to: its row, and the road a run or a transfer takes there.
pub struct Reached {
  pub node: Node,
  pub road: Road,
}

/// How a node is reached for a run or a file transfer: through its hub to its agent, or here, on the node that is
/// this machine reached by the service's own user (docs/api.md, 「Runs」).
pub enum Road {
  Hub { hub: Hub, agent: String },
  Here,
}

pub fn router(service: Arc<Service>) -> Router {
  Router::new()
    .route("/health", get(stream::health))
    .route("/events", get(stream::events))
    .route("/nodes", get(nodes::list).post(nodes::create))
    .route("/nodes/{nodeName}", get(nodes::one).patch(nodes::change).delete(nodes::remove))
    .route("/nodes/{nodeName}/target", get(nodes::target))
    .route(RUNS, post(runs::run))
    .route(FILE, post(files::upload).get(files::download))
    .route("/node-checks", post(nodes::check))
    .route("/hubs", get(hubs::list).post(hubs::create))
    .route("/hubs/{hubId}", delete(hubs::remove))
    .route("/machines", get(machines::list))
    .route("/machines/{machineName}", get(machines::one).patch(machines::change))
    .route("/machines/{machineName}/readings", get(machines::readings))
    .route("/machines/{machineName}/memory", get(machines::memory))
    .fallback(no_route)
    .method_not_allowed_fallback(no_route)
    .layer(middleware::from_fn_with_state(service.clone(), bearer))
    .with_state(service)
}

async fn no_route() -> Reply {
  Reply::new(ErrorCode::NoRoute, "no route at this method and path")
}

/// Every route needs a token or a unit's key: a run and a file transfer a caller's own token or a key, every other
/// route the service's token or a key (docs/api.md, 「Wire format」). A path no route answers is let on to the
/// answer saying so.
async fn bearer(State(service): Shared, mut request: Request, next: Next) -> Response {
  let given = request
    .headers()
    .get(header::AUTHORIZATION)
    .and_then(|value| value.to_str().ok())
    .and_then(|value| value.strip_prefix("Bearer "));
  let bearer = given.filter(|given| !given.is_empty()).and_then(|given| {
    if same(given, &service.token) {
      return Some(Bearer::Service);
    }

    service
      .callers
      .iter()
      .find(|caller| same(given, &caller.token))
      .map(|caller| Bearer::Caller(caller.name.clone()))
      .or_else(|| service.keys.as_ref().map(|_| Bearer::Key(given.to_owned())))
  });
  let Some(bearer) = bearer else {
    return Reply::new(ErrorCode::Unauthorized, "the token is missing or wrong").into_response();
  };
  let route = request.extensions().get::<MatchedPath>().map(|path| path.as_str().to_owned());
  let as_caller = route.as_deref().is_some_and(|route| AS_CALLER.contains(&route));

  match (as_caller, bearer) {
    (true, Bearer::Caller(name)) => {
      request.extensions_mut().insert(Caller::Token(name));
    }
    (true, Bearer::Key(key)) => {
      // Whose key it is is asked before the route reads anything; what the unit may do on the node is judged
      // with the person the call is made for.
      if let Err(refusal) = known(&service, &key).await {
        return refusal.into_response();
      }

      request.extensions_mut().insert(Caller::Key(key));
    }
    (false, Bearer::Key(key)) => {
      // A path no route answers is let on to the answer saying so; any other route asks the account service.
      if let Some(route) = route.as_deref() {
        let asked = keys::asked(request.method(), route, request.uri().path());

        if let Err(refusal) = judged(&service, &key, &asked.object, asked.relation, None).await {
          return refusal.into_response();
        }
      }
    }
    (true, Bearer::Service) => {
      return Reply::new(
        ErrorCode::Forbidden,
        "the service's own token names no caller; a run and a file transfer are made with a caller's own \
         token or a unit's key",
      )
      .into_response();
    }
    (false, Bearer::Caller(name)) => {
      return Reply::new(
        ErrorCode::Forbidden,
        format!("the caller {name}'s token makes a run and moves a file and calls no other route"),
      )
      .into_response();
    }
    (false, Bearer::Service) => {}
  }

  next.run(request).await
}

/// Whether the unit the key belongs to holds `relation` on `object`, acting for `person` where one is named, as the
/// account service says; the refusal where it holds nothing, the key is unknown or the account service does not
/// answer.
async fn judged(
  service: &Service,
  key: &str,
  object: &str,
  relation: &str,
  person: Option<&str>,
) -> Result<(), Reply> {
  let Some(keys) = &service.keys else {
    return Err(Reply::new(ErrorCode::Unauthorized, "the token is missing or wrong"));
  };
  let verdict = keys.judge(key, relation, object, person).await.map_err(|why| {
    upstream(format!("Whether the key holds {relation} on {object} could not be read: {why}."))
  })?;

  match verdict.caller {
    Some(_) if verdict.holds => Ok(()),
    _ => Err(forbidden(format!(
      "The key does not hold {relation} on {object}{}.",
      match person {
        Some(person) => format!(" for {person}"),
        None => String::new(),
      }
    ))),
  }
}

/// The refusal where the account service knows no unit by the key.
async fn known(service: &Service, key: &str) -> Result<(), Reply> {
  let Some(keys) = &service.keys else {
    return Err(Reply::new(ErrorCode::Unauthorized, "the token is missing or wrong"));
  };
  let verdict = keys
    .judge(key, "viewer", &format!("{}/health:root", keys::NAMESPACE), None)
    .await
    .map_err(|why| upstream(format!("Whose the key is could not be read: {why}.")))?;

  match verdict.caller {
    Some(_) => Ok(()),
    None => Err(forbidden("The key is no unit's.")),
  }
}

/// What a run and a file transfer check of a node and its caller, in the order docs/api.md states, before
/// the hub is asked anything (「Runs」 and 「File transfer」). A key is judged first, by the account service: its unit
/// may work on the node for the person the call is made for. Who that person is to the node is asked last, of every
/// caller alike.
pub async fn let_through(
  service: &Service,
  name: &str,
  caller: &Caller,
  account: &str,
  doing: Doing,
) -> Result<Reached, Reply> {
  let node = service.store.node_or_agent(name)?.ok_or_else(|| Reply::no_node(name))?;
  let named = node.name.clone();
  let name = named.as_str();

  if let Caller::Key(key) = caller {
    let person = relations::user(account).ok_or_else(|| {
      forbidden(format!("Account {account} names no user, so {} is made on {name}.", doing.none()))
    })?;

    if let Err(refused) = judged(service, key, &keys::own_node_object(name), "editor", Some(&person)).await
      && !acts_for(service, key, name, &person).await?
    {
      return Err(refused);
    }
  }

  if let Caller::Token(caller) = caller {
    let_in(&node, caller, doing)?;
  }

  let road = if node.kind == NodeKind::Hub {
    Road::Hub {
      hub: Hub {
        url: node.hub_url.clone().ok_or_else(|| incomplete(name))?,
        token_file: node.token_file.clone().ok_or_else(|| incomplete(name))?,
      },
      agent: node.agent.clone().ok_or_else(|| incomplete(name))?,
    }
  } else if crate::views::is_this_machine(&node, &service.here)
    && crate::here::runs_as(node.user.as_deref())
  {
    Road::Here
  } else {
    return Err(Reply::new(
      ErrorCode::NotAHubNode,
      format!(
        "The node {name} is an ssh node, which {} does not reach: log in with its target's sshArgs.",
        doing.thing()
      ),
    ));
  };
  let reached = Reached { node, road };

  serves(service, name, account, doing).await?;

  Ok(reached)
}

fn forbidden(error: impl Into<String>) -> Reply {
  Reply::new(ErrorCode::Forbidden, error)
}

/// The refusal saying a hub node's row lacks a field its connection type needs.
fn incomplete(name: &str) -> Reply {
  Reply::new(ErrorCode::Incomplete, format!("{name} is missing a field its connection type needs"))
}

fn upstream(error: impl Into<String>) -> Reply {
  Reply::new(ErrorCode::UpstreamFailed, error)
}

/// Whether `node` lets the caller onto it, or the refusal naming both and what it was asked to do.
fn let_in(node: &Node, caller: &str, doing: Doing) -> Result<(), Reply> {
  if node.lets(caller) {
    return Ok(());
  }

  let callers = match node.callers.as_deref() {
    Some(callers) => format!("its callers are {callers}"),
    None => "it lets no caller".to_owned(),
  };

  Err(forbidden(format!(
    "The node {} does not let the caller {caller} {}: {callers}.",
    node.name,
    doing.making()
  )))
}

/// Whether the unit holds the node and acts for `person`; or the reason it could not be read, where the account
/// service did not answer.
async fn acts_for(service: &Service, key: &str, name: &str, person: &str) -> Result<bool, Reply> {
  let acting = format!("{}/{}", keys::NAMESPACE, person);
  let checked = async {
    judged(service, key, &keys::own_node_object(name), "editor", None).await?;
    judged(service, key, &acting, "act_for", None).await
  };

  match checked.await {
    Ok(()) => Ok(true),
    Err(refusal) if refusal.0.code == ErrorCode::Forbidden => Ok(false),
    Err(unread) => Err(unread),
  }
}

/// Whether the account owns the node or stands among its service users, as the account service's relations
/// answer it, or the refusal saying it does neither (docs/nodes.md, 「Who reaches a node」).
async fn serves(service: &Service, node: &str, account: &str, doing: Doing) -> Result<(), Reply> {
  let Some(relations) = &service.relations else {
    return Err(forbidden(format!(
      "No account service is configured to say who owns the node {node}, so {} is let through.",
      doing.none()
    )));
  };
  let http = service.machine.http_to(&relations.check_address());
  let owners = relations
    .owners_of(&http, node)
    .await
    .map_err(|why| upstream(format!("Who owns the node {node} could not be read: {why}.")))?;

  if owners.is_empty() {
    return Err(forbidden(format!(
      "The node {node} has no owner: the account service holds no {} relation on {}, and a node nobody owns is \
       reached by nobody, so {} is made on it.",
      relations::OWNER,
      relations::node_object(node),
      doing.none()
    )));
  }

  let system = owners.iter().any(|one| one == relations::SYSTEM_ROOT);
  let holds = relations.serves(&http, account, node, system).await.map_err(|why| {
    upstream(format!(
      "Whether account {account} owns the node {node} or stands among its service users could not be read: {why}."
    ))
  })?;

  if holds {
    return Ok(());
  }

  let [first, second] = relations::serving(system);

  Err(forbidden(format!(
    "Account {account} neither {} the node {node} nor stands among its service users: the account service holds \
     no {first} or {second} relation of it on {}, so {} is made on it.",
    if system { "administers" } else { "owns" },
    relations::node_object(node),
    doing.none()
  )))
}

/// A listed node by its name, or the refusal saying none is.
fn node(service: &Service, name: &str) -> Result<Node, Reply> {
  service.store.node(name)?.ok_or_else(|| Reply::no_node(name))
}

/// The node list's events published once a route has moved it.
fn settle(service: &Service) -> Result<(), Reply> {
  Ok(service.settle_nodes()?)
}

/// The token compared whole in constant time, so how long a refusal takes says nothing of how much of
/// the token a caller had right.
fn same(given: &str, token: &str) -> bool {
  given.as_bytes().ct_eq(token.as_bytes()).into()
}
