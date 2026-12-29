//! The watchings of PCs (docs/api.md, 「Watchings」): the service keeps the PC's pictures coming over the node's own
//! road, asks the deployment's model what changed and hands the news over once.

use std::convert::Infallible;
use std::sync::Arc;

use axum::Json;
use axum::body::{Body, Bytes};
use axum::extract::Path;
use axum::http::{Uri, header};
use axum::response::{IntoResponse, Response};
use bmo_node_client::nodes::{LoginShell, NodeKind};
use bmo_node_client::watchings::{
  WatchingAsk, WatchingController, WatchingNews, WatchingNewsQuery, WatchingOn, WatchingState, Watchings,
  WatchingsQuery,
};
use futures_util::{StreamExt, stream};
use node_check::hub_stream::{self, Unanswered};
use node_check::rows::{Hub, SshTarget};
use serde_json::json;
use store::nodes::Node;
use watching::PORT;
use watching::screen::Open;
use watching::watcher::Watcher;

use super::{Shared, node};
use crate::reply::{Answer, Reply, body, query};
use crate::{Service, relations, views};

/// The version of the request the PC reads.
const VERSION: u32 = 1;
/// The widest a picture of a watched screen is sent.
const WIDTH: u32 = 1280;
const WAIT_MS: u64 = 30_000;

/// How the node's PC is reached.
#[derive(Clone)]
enum Road {
  Jake { hub: Hub, agent: String },
  Ssh(SshTarget),
}

fn road(node: &Node) -> Result<Road, Reply> {
  if node.kind == NodeKind::Hub {
    return Ok(Road::Jake {
      hub: Hub {
        url: node.hub_url.clone().ok_or_else(|| Reply::incomplete(&node.name))?,
        token_file: node.token_file.clone().ok_or_else(|| Reply::incomplete(&node.name))?,
      },
      agent: node.agent.clone().ok_or_else(|| Reply::incomplete(&node.name))?,
    });
  }

  if LoginShell::of_code(&node.shell) != Some(LoginShell::Powershell) {
    return Err(Reply::bad_field(format!(
      "the node {} is an ssh node whose login answers in a POSIX shell, which is no Windows PC",
      node.name
    )));
  }

  views::ssh_target(node).map(Road::Ssh)
}

fn lost(why: Unanswered) -> String {
  match why {
    Unanswered::Unreached(why) | Unanswered::Ended(why) => format!("the PC could not be reached: {why}"),
    Unanswered::NotOffered => "the PC offers no PC control".to_owned(),
    Unanswered::Absent => "the PC is off or its desktop app is closed".to_owned(),
  }
}

/// The call that has the PC send its screen: no actions, and a live call of pictures alone. It names no seconds,
/// so a PC too old to know `picturesOnly` refuses it and never takes its mouse.
fn request(controller: &WatchingController, engine: Option<&str>) -> String {
  let mut request = json!({
    "version": VERSION,
    "controller": controller,
    "actions": [],
    "waitMs": WAIT_MS,
    "live": { "width": WIDTH, "picturesOnly": true },
  });

  if let Some(engine) = engine {
    request["engine"] = json!(engine);
  }

  request.to_string()
}

fn opener(service: Arc<Service>, road: Road, request: String) -> Open {
  Box::new(move || {
    let (service, road, request) = (service.clone(), road.clone(), request.clone());

    Box::pin(async move {
      match &road {
        Road::Jake { hub, agent } => hub_stream::open(&service.machine, hub, agent, PORT, &request).await,
        Road::Ssh(target) => service.held.open(&service.machine, target, &request).await,
      }
      .map_err(lost)
    })
  })
}

fn unwatched(why: Option<String>) -> Answer<WatchingState> {
  Ok(Json(WatchingState {
    watching: false,
    why,
  }))
}

pub async fn open(service: Shared, Path(name): Path<String>, bytes: Bytes) -> Answer<WatchingState> {
  let asked: WatchingAsk = body(&bytes)?;

  // The account names the key file the model is asked under.
  if relations::user(&asked.account).is_none() {
    return Err(Reply::bad_field("account is an account's id, a decimal number"));
  }

  if asked.controller.key.is_empty() {
    return Err(Reply::bad_field("controller names a key"));
  }

  let node = node(&service, &name)?;
  let road = road(&node)?;
  let watcher = match Watcher::read(&service.data_root) {
    Ok(Some(watcher)) => watcher,
    Ok(None) => return unwatched(None),
    Err(why) => return unwatched(Some(why)),
  };
  let key = match watcher.key(&asked.account) {
    Ok(key) => key,
    Err(why) => return unwatched(Some(why)),
  };
  let request = request(&asked.controller, asked.engine.as_deref());
  let open = opener(service.0.clone(), road, request);
  let timing = service.watchings.timing;

  service
    .watchings
    .open((node.name, asked.controller.key), node.label, &service.stopping, |watched| {
      tokio::spawn(watched.run(open, watcher, key, timing));
    });

  Ok(Json(WatchingState {
    watching: true,
    why: None,
  }))
}

pub async fn news(
  service: Shared,
  Path((name, controller)): Path<(String, String)>,
  uri: Uri,
) -> Answer<WatchingNews> {
  let asked: WatchingNewsQuery = query(&uri)?;
  let at = (node(&service, &name)?.name, controller);
  let news = if asked.next {
    service.watchings.next_news(&at, &service.stopping).await
  } else {
    service.watchings.news(&at)
  };

  Ok(Json(news))
}

/// Holds the looks of a watching back while the answer's body is read: a caller that leaves lets them go on.
pub async fn pause(
  service: Shared,
  Path((name, controller)): Path<(String, String)>,
) -> Result<Response, Reply> {
  let at = (node(&service, &name)?.name, controller);
  let (pause, watched) = service
    .watchings
    .pause(&at)
    .ok_or_else(|| Reply::not_found("no watching goes on here"))?;
  let mut moves = watched.moves();
  let over = async move {
    while watched.ended().is_none() && moves.changed().await.is_ok() {}

    drop(pause);
  };
  let held = stream::iter([Ok::<_, Infallible>("{}\n")])
    .chain(stream::once(over).filter_map(|()| async { None }))
    .take_until(service.stopping.clone().cancelled_owned());

  Ok(([(header::CONTENT_TYPE, "application/x-ndjson")], Body::from_stream(held)).into_response())
}

pub async fn close(
  service: Shared,
  Path((name, controller)): Path<(String, String)>,
) -> Answer<WatchingNews> {
  Ok(Json(service.watchings.close(&(name, controller))))
}

pub async fn list(service: Shared, uri: Uri) -> Answer<Watchings> {
  let asked: WatchingsQuery = query(&uri)?;
  let items = service
    .watchings
    .of(&asked.controller)
    .into_iter()
    .map(|node| WatchingOn { node })
    .collect();

  Ok(Json(Watchings { items }))
}
