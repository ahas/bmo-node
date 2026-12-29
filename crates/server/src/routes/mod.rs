//! Every route of docs/api.md, grouped by the resource it acts on: a run and a file transfer behind a
//! caller's own token or a unit's key, and every other route behind the service's token or a unit's key.

mod admission;
mod control;
mod files;
mod hubs;
mod machines;
mod nodes;
mod runs;
mod stream;
mod watchings;

use std::sync::Arc;

use axum::extract::{MatchedPath, Request, State};
use axum::http::{HeaderMap, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use bmo_node_client::ErrorCode;
use serde_json::{Value, json};
use store::nodes::Node;
use subtle::ConstantTimeEq;

use self::admission::{Caller, judged, known};
use crate::Service;
use crate::console;
use crate::keys;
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

pub fn router(service: Arc<Service>) -> Router {
  Router::new()
    .route("/health", get(stream::health))
    .route("/viewer", get(viewer))
    .route("/events", get(stream::events))
    .route("/nodes", get(nodes::list).post(nodes::create))
    .route("/nodes/{nodeName}", get(nodes::one).patch(nodes::change).delete(nodes::remove))
    .route("/nodes/{nodeName}/target", get(nodes::target))
    .route("/nodes/{nodeName}/control", post(control::request))
    .route("/nodes/{nodeName}/control/live", post(control::live))
    .route("/nodes/{nodeName}/control/live/{talk}", post(control::say))
    .route("/nodes/{nodeName}/watchings", post(watchings::open))
    .route("/nodes/{nodeName}/watchings/{controller}", delete(watchings::close))
    .route("/nodes/{nodeName}/watchings/{controller}/news", get(watchings::news))
    .route("/nodes/{nodeName}/watchings/{controller}/pause", post(watchings::pause))
    .route("/watchings", get(watchings::list))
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

/// Whether the screen asking is the administrator's, which its panels draw the node's changes for.
async fn viewer(headers: HeaderMap) -> Json<Value> {
  Json(json!({ "administrator": console::screen_role(&headers) == Some(true) }))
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

  if let Some(administrator) = console::screen_role(request.headers())
    && !console::screen_route(request.method(), route.as_deref().unwrap_or_default(), administrator)
  {
    return Reply::new(ErrorCode::Forbidden, "no screen of this role makes this call").into_response();
  }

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
