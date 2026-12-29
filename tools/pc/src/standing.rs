//! The watching a use of the PC keeps standing in the node service, and its news (docs/tools.md, 「Watching the
//! screen」).

use std::time::Duration;

use bmo_node_client::NodeClient;
use bmo_node_client::watchings::{
  ControllerRole, WatchingAsk, WatchingController, WatchingNews, WatchingNewsQuery, WatchingsQuery,
};
use futures_util::StreamExt;
use futures_util::stream::FuturesUnordered;
use node_exec_tool::caller::{Judged, judgement};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::controller::{Controller, Role, named};
use crate::{Answer, Ground, Handed};

/// How long the node service is given to open, close or pause a watching.
const PATIENCE: Duration = Duration::from_secs(10);

/// The arguments of the news entry.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct NewsAsk {
  /// Answer at the next news and not at once.
  #[serde(default)]
  next: bool,
}

async fn within<T, E: std::fmt::Display>(call: impl Future<Output = Result<T, E>>) -> Result<T, String> {
  match tokio::time::timeout(PATIENCE, call).await {
    Ok(answered) => answered.map_err(|why| why.to_string()),
    Err(_) => Err("the node service did not answer in time".to_owned()),
  }
}

/// Opens the watching of `node` for `controller`, or says of the standing one that the PC is in use. Why the screen
/// is not watched, where watching is set up.
pub(crate) async fn open(
  nodes: &NodeClient,
  node: &str,
  account: &str,
  controller: &Controller,
  engine: Option<String>,
) -> Option<String> {
  let role = match controller.role {
    Role::Supervisor => ControllerRole::Supervisor,
    Role::Worker => ControllerRole::Worker,
  };
  let ask = WatchingAsk {
    controller: WatchingController {
      key: controller.key.clone(),
      label: controller.label.clone(),
      role,
    },
    account: account.to_owned(),
    engine,
  };

  match within(nodes.open_watching(node, &ask)).await {
    Ok(state) => state.why,
    Err(why) => Some(why),
  }
}

/// Holds the looks of the watching of `node` back until what is answered is dropped; none where none goes on.
pub(crate) async fn pause(nodes: &NodeClient, node: &str, key: &str) -> Option<impl Sized + use<>> {
  within(nodes.pause_watching(node, key)).await.ok()
}

/// Closes the watching of `node` as the PC work is done: the news it had not told.
pub(crate) async fn close(nodes: &NodeClient, node: &str, key: &str) -> Result<Option<String>, String> {
  within(nodes.close_watching(node, key)).await.map(|news| news.text)
}

/// The news entry: what is new on the screens watched for the caller, told once.
pub(crate) async fn news(handed: &Handed, ground: &Ground) -> Answer {
  match told(handed, ground).await {
    Ok((watching, text)) => {
      let structured = json!({ "watching": watching, "text": text });

      Answer::said(structured.to_string(), structured)
    }
    Err(why) => Answer::refusal(why),
  }
}

async fn told(handed: &Handed, ground: &Ground) -> Result<(bool, Option<String>), String> {
  let asked = match &handed.arguments {
    Value::Null => NewsAsk { next: false },
    arguments => NewsAsk::deserialize(arguments)
      .map_err(|why| format!("the arguments are not the shape this tool takes: {why}"))?,
  };
  let agency = ground.agency.as_ref();
  let controller = named(&handed.session, agency).await?;
  let nodes = ground
    .nodes
    .as_ref()
    .map_err(|why| format!("the node service cannot be reached: {why}"))?;
  let query = WatchingsQuery {
    controller: controller.key.clone(),
  };
  let standing = within(nodes.watchings(&query))
    .await
    .map_err(|why| format!("the watchings could not be read: {why}"))?;
  let mut watched = Vec::new();

  // News is what stands on the person's screen, so the caller is judged on the node at each reading.
  for on in standing.items {
    let judged = judgement(&handed.session, &on.node, agency, ground.owners.as_ref())
      .await
      .map_err(|why| format!("whether the caller still reaches {} could not be read: {why}", on.node))?;

    match judged {
      Judged::Reached(_) => watched.push(on.node),
      Judged::Refused(_) => {
        let _ = close(nodes, &on.node, &controller.key).await;
      }
    }
  }

  let key = controller.key.as_str();
  let read = async |node: String, next: bool| {
    let news = nodes.watching_news(&node, key, &WatchingNewsQuery { next }).await;

    let news = news.map_err(|why| format!("the news of {node} could not be read: {why}"));

    (node, news)
  };
  let mut news: Vec<WatchingNews> = Vec::new();

  if asked.next {
    let mut waiting: FuturesUnordered<_> = watched.iter().map(|node| read(node.clone(), true)).collect();

    // The first to answer ends the wait; the others are read as they stand.
    if let Some((first, answered)) = waiting.next().await {
      drop(waiting);
      news.push(answered?);
      watched.retain(|node| *node != first);
    }
  }

  for node in watched {
    news.push(read(node, false).await.1?);
  }

  let watching = news.iter().any(|one| one.watching);
  let texts: Vec<String> = news.into_iter().filter_map(|one| one.text).collect();

  Ok((watching, (!texts.is_empty()).then(|| texts.join("\n\n"))))
}
