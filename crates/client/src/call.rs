//! A call for every route of the service (docs/api.md), each sending the route's body and reading its
//! answer as the route's type, and the event stream read as events.

use bmo_app_client::{Calls, Retried};
use futures_util::{Stream, StreamExt};
use reqwest::Method;
use reqwest::header::ACCEPT;
use serde::Serialize;
use sse_stream::SseStream;

use crate::error::ErrorCode;
use crate::events::{Event, EventPage, EventsQuery};
use crate::files::{DownloadQuery, Upload, UploadQuery};
use crate::hardware::{MemorySamplePage, MemorySamplesQuery, ReadingPage, ReadingsQuery};
use crate::machines::{Health, Machine, MachinePage};
use crate::nodes::{
  CONTROL_TALK, ControlAnswer, ControlAsk, ControlLine, HubPage, NewNode, Node, NodeChanges, NodeCheck,
  NodeCheckAsk, NodePage, NodeRemoveQuery, NodesQuery, Target,
};
use crate::runs::{Run, RunAsk};
use crate::watchings::{
  WatchingAsk, WatchingNews, WatchingNewsQuery, WatchingState, Watchings, WatchingsQuery,
};

/// Why a call did not come back with its route's answer.
pub type CallError = bmo_app_client::CallError<ErrorCode>;

pub type CallResult<T> = Result<T, CallError>;

/// Told once a process that a call was made again under the old token.
static RETRIED: Retried =
  Retried::new("the node service refused the key; the call is made once more under the old token");

/// The node service at one base address, asked with one token, and once more with an old one where it refuses
/// the first.
#[derive(Clone)]
pub struct NodeClient {
  calls: Calls<ErrorCode>,
}

impl NodeClient {
  /// A client of the service at `base`, an absolute HTTP address, with a client of its own. The
  /// road is the base's (bmo-app-sdk's `docs/transport.md`): the node service's socket where one
  /// answers beside the port of `base` on this machine, the address itself everywhere else.
  pub fn new(base: &str, token: impl Into<String>) -> Result<Self, String> {
    let http = bmo_app_transport::apply(reqwest::Client::builder(), base)
      .build()
      .map_err(|why| format!("no client can be made: {why}"))?;

    Self::with_http(base, token, http)
  }

  /// A client of the service at `base` over the HTTP client given, which sets how it connects.
  pub fn with_http(base: &str, token: impl Into<String>, http: reqwest::Client) -> Result<Self, String> {
    Ok(Self {
      calls: Calls::new(base, Some(token.into()), http)?,
    })
  }

  /// The same client, its call made once more under `token` where the service answers 401 or 403 to the first: the
  /// old token of a release that takes no key. None, or an empty one, leaves a refusal to stand.
  pub fn with_fallback(mut self, token: Option<String>) -> Self {
    self.calls = self.calls.with_fallback(token, Some(&RETRIED));
    self
  }

  /// A request answered with no body, as a removal is.
  async fn remove(&self, segments: &[&str]) -> CallResult<()> {
    self.remove_asking(segments, &()).await
  }

  async fn remove_asking(&self, segments: &[&str], query: &impl Serialize) -> CallResult<()> {
    self.calls.done(self.calls.request(Method::DELETE, segments).query(query)).await
  }

  /// `GET /health`.
  pub async fn health(&self) -> CallResult<Health> {
    self.calls.get(&["health"]).await
  }

  /// `GET /nodes`.
  pub async fn nodes(&self, query: &NodesQuery) -> CallResult<NodePage> {
    self.calls.get_query(&["nodes"], query).await
  }

  /// `POST /nodes`.
  pub async fn create_node(&self, node: &NewNode) -> CallResult<Node> {
    self.calls.send(Method::POST, &["nodes"], node).await
  }

  /// `GET /nodes/{nodeName}`.
  pub async fn node(&self, node_name: &str) -> CallResult<Node> {
    self.calls.get(&["nodes", node_name]).await
  }

  /// `PATCH /nodes/{nodeName}`.
  pub async fn change_node(&self, node_name: &str, changes: &NodeChanges) -> CallResult<Node> {
    self.calls.send(Method::PATCH, &["nodes", node_name], changes).await
  }

  /// `DELETE /nodes/{nodeName}`.
  pub async fn delete_node(&self, node_name: &str) -> CallResult<()> {
    self.remove(&["nodes", node_name]).await
  }

  /// `DELETE /nodes/{nodeName}` with what the removal asks beside it: a hub node's agent sent a leave first.
  pub async fn delete_node_asking(&self, node_name: &str, query: &NodeRemoveQuery) -> CallResult<()> {
    self.remove_asking(&["nodes", node_name], query).await
  }

  /// `GET /nodes/{nodeName}/target`.
  pub async fn target(&self, node_name: &str) -> CallResult<Target> {
    self.calls.get(&["nodes", node_name, "target"]).await
  }

  /// `POST /nodes/{nodeName}/control`.
  pub async fn control(&self, node_name: &str, ask: &ControlAsk) -> CallResult<ControlAnswer> {
    self.calls.send(Method::POST, &["nodes", node_name, "control"], ask).await
  }

  /// `POST /nodes/{nodeName}/control/live`: the call's number and the PC's lines as their bytes arrive. Dropping
  /// the stream cuts the call.
  pub async fn control_live(
    &self,
    node_name: &str,
    first: &ControlLine,
  ) -> CallResult<(String, impl Stream<Item = CallResult<Vec<u8>>> + use<>)> {
    let request = self.calls.request(Method::POST, &["nodes", node_name, "control", "live"]).json(first);
    let answer = self.calls.sent(request).await?;
    let status = answer.status();

    if !status.is_success() {
      return Err(CallError::not_answered(status.as_u16(), answer.text().await?));
    }

    let Some(talk) = answer.headers().get(CONTROL_TALK).and_then(|talk| talk.to_str().ok()) else {
      return Err(CallError::Unreadable {
        status: status.as_u16(),
        body: format!("the answer has no {CONTROL_TALK} header"),
      });
    };
    let talk = talk.to_owned();
    let bytes = answer
      .bytes_stream()
      .map(|one| one.map(|piece| piece.to_vec()).map_err(CallError::from));

    Ok((talk, bytes))
  }

  /// `POST /nodes/{nodeName}/control/live/{talk}`.
  pub async fn control_live_say(&self, node_name: &str, talk: &str, line: &ControlLine) -> CallResult<()> {
    let segments = ["nodes", node_name, "control", "live", talk];

    self.calls.done(self.calls.request(Method::POST, &segments).json(line)).await
  }

  /// `POST /nodes/{nodeName}/watchings`.
  pub async fn open_watching(&self, node_name: &str, ask: &WatchingAsk) -> CallResult<WatchingState> {
    self.calls.send(Method::POST, &["nodes", node_name, "watchings"], ask).await
  }

  /// `GET /nodes/{nodeName}/watchings/{controller}/news`.
  pub async fn watching_news(
    &self,
    node_name: &str,
    controller: &str,
    query: &WatchingNewsQuery,
  ) -> CallResult<WatchingNews> {
    let segments = ["nodes", node_name, "watchings", controller, "news"];

    self.calls.answer(self.calls.request(Method::GET, &segments).query(query)).await
  }

  /// `POST /nodes/{nodeName}/watchings/{controller}/pause`: the watching's looks are held back until the stream
  /// is dropped.
  pub async fn pause_watching(
    &self,
    node_name: &str,
    controller: &str,
  ) -> CallResult<impl Stream<Item = CallResult<Vec<u8>>> + use<>> {
    let segments = ["nodes", node_name, "watchings", controller, "pause"];
    let answer = self.calls.sent(self.calls.request(Method::POST, &segments)).await?;
    let status = answer.status();

    if !status.is_success() {
      return Err(CallError::not_answered(status.as_u16(), answer.text().await?));
    }

    Ok(
      answer
        .bytes_stream()
        .map(|one| one.map(|piece| piece.to_vec()).map_err(CallError::from)),
    )
  }

  /// `DELETE /nodes/{nodeName}/watchings/{controller}`: the news left untold.
  pub async fn close_watching(&self, node_name: &str, controller: &str) -> CallResult<WatchingNews> {
    let segments = ["nodes", node_name, "watchings", controller];

    self.calls.answer(self.calls.request(Method::DELETE, &segments)).await
  }

  /// `GET /watchings`.
  pub async fn watchings(&self, query: &WatchingsQuery) -> CallResult<Watchings> {
    self.calls.answer(self.calls.request(Method::GET, &["watchings"]).query(query)).await
  }

  /// `POST /nodes/{nodeName}/runs`, asked with a caller's own token or its unit's key.
  pub async fn run(&self, node_name: &str, ask: &RunAsk) -> CallResult<Run> {
    self.calls.send(Method::POST, &["nodes", node_name, "runs"], ask).await
  }

  /// `POST /nodes/{nodeName}/file`, asked with a caller's own token or its unit's key: the bytes of `body` written on the node
  /// as the whole file `query` declares, the service holding none of them itself.
  pub async fn upload_file(
    &self,
    node_name: &str,
    query: &UploadQuery,
    body: impl Into<reqwest::Body>,
  ) -> CallResult<Upload> {
    let request = self.calls.request(Method::POST, &["nodes", node_name, "file"]).query(query).body(body);

    self.calls.answer(request).await
  }

  /// `GET /nodes/{nodeName}/file`, asked with a caller's own token or its unit's key: the file's bytes streamed from the node,
  /// and the byte count the answer declares. The stream ends with the file; where the transfer broke off
  /// part way, it ends short of that count.
  pub async fn download_file(
    &self,
    node_name: &str,
    query: &DownloadQuery,
  ) -> CallResult<(u64, impl Stream<Item = CallResult<Vec<u8>>> + use<>)> {
    let answer = self
      .calls
      .sent(self.calls.request(Method::GET, &["nodes", node_name, "file"]).query(query))
      .await?;
    let status = answer.status();

    if !status.is_success() {
      return Err(CallError::not_answered(status.as_u16(), answer.text().await?));
    }

    let Some(total) = answer.content_length() else {
      return Err(CallError::Unreadable {
        status: status.as_u16(),
        body: "the answer declares no Content-Length".to_owned(),
      });
    };
    let bytes = answer
      .bytes_stream()
      .map(|one| one.map(|piece| piece.to_vec()).map_err(CallError::from));

    Ok((total, bytes))
  }

  /// `POST /node-checks`.
  pub async fn check_nodes(&self, ask: &NodeCheckAsk) -> CallResult<NodeCheck> {
    self.calls.send(Method::POST, &["node-checks"], ask).await
  }

  /// `GET /hubs`.
  pub async fn hubs(&self) -> CallResult<HubPage> {
    self.calls.get(&["hubs"]).await
  }

  /// `GET /machines`.
  pub async fn machines(&self) -> CallResult<MachinePage> {
    self.calls.get(&["machines"]).await
  }

  /// `GET /machines/{machineName}`.
  pub async fn machine(&self, machine_name: &str) -> CallResult<Machine> {
    self.calls.get(&["machines", machine_name]).await
  }

  /// `GET /machines/{machineName}/readings`.
  pub async fn readings(&self, machine_name: &str, query: &ReadingsQuery) -> CallResult<ReadingPage> {
    self.calls.get_query(&["machines", machine_name, "readings"], query).await
  }

  /// `GET /machines/{machineName}/memory`.
  pub async fn memory_samples(
    &self,
    machine_name: &str,
    query: &MemorySamplesQuery,
  ) -> CallResult<MemorySamplePage> {
    self.calls.get_query(&["machines", machine_name, "memory"], query).await
  }

  /// `GET /events` asked as a page, for a caller that polls.
  pub async fn event_page(&self, query: &EventsQuery) -> CallResult<EventPage> {
    let request = self
      .calls
      .request(Method::GET, &["events"])
      .query(query)
      .header(ACCEPT, "application/json");

    self.calls.answer(request).await
  }

  /// `GET /events` as the stream of server-sent events, from the event `query.after` names or from now.
  pub async fn events(
    &self,
    query: &EventsQuery,
  ) -> CallResult<impl Stream<Item = CallResult<Event>> + use<>> {
    let answer = self.calls.sent(self.calls.request(Method::GET, &["events"]).query(query)).await?;
    let status = answer.status();

    if !status.is_success() {
      return Err(CallError::not_answered(status.as_u16(), answer.text().await?));
    }

    let events = SseStream::from_bytes_stream(answer.bytes_stream()).filter_map(|event| async move {
      let event = match event {
        Ok(event) => event,
        Err(why) => {
          return Some(Err(CallError::Unreadable {
            status: 200,
            body: why.to_string(),
          }));
        }
      };
      // A comment line carries no data.
      let data = event.data?;

      Some(serde_json::from_str::<Event>(&data).map_err(|_| CallError::Unreadable {
        status: 200,
        body: data,
      }))
    });

    Ok(events)
  }
}
