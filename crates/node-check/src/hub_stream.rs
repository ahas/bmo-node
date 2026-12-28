//! One request and one answer over a byte stream to a port of an agent's machine, through its hub's
//! `GET /connect`: a JSON line each way. The control token is read out of the hub's token file for that one
//! stream and is part of no answer and no message.

use std::time::Duration;

use futures::{SinkExt, StreamExt};
use serde_json::Value;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::header::{AUTHORIZATION, HeaderValue};
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use tokio_tungstenite::tungstenite::{Error as WsError, Message};
use url::Url;

use crate::hub::hub_token;
use crate::rows::Hub;
use crate::{Machine, last_line};

/// The most of a request one message carries, as the hub's own stream reader sends it.
const CHUNK_BYTES: usize = 64 * 1024;

/// The most an answer's line may hold, pictures among it.
pub(crate) const ANSWER_MOST: usize = 32 * 1024 * 1024;

const CONNECT_WAIT: Duration = Duration::from_secs(20);

/// Why a request has no answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unanswered {
  /// The attached agent offers no stream to the port; nothing was sent.
  NotOffered,
  /// The agent is not attached to its hub; nothing was sent.
  Absent,
  /// The hub could not be asked, or refused the stream; nothing was sent.
  Unreached(String),
  /// The stream ended after the request was on its way, so whether it was carried out is not known.
  Ended(String),
}

/// The one line an answer is, put together from the pieces a stream brings.
#[derive(Default)]
pub(crate) struct AnswerLine(Vec<u8>);

impl AnswerLine {
  /// The whole line, once `bytes` ends it.
  pub(crate) fn feed(&mut self, bytes: &[u8]) -> Result<Option<String>, Unanswered> {
    let end = bytes.iter().position(|byte| *byte == b'\n');

    self.0.extend_from_slice(&bytes[..end.unwrap_or(bytes.len())]);

    if self.0.len() > ANSWER_MOST {
      return Err(Unanswered::Ended("the answer is longer than one may be".into()));
    }

    match end {
      Some(_) => String::from_utf8(std::mem::take(&mut self.0))
        .map(Some)
        .map_err(|_| Unanswered::Ended("the answer is not text".into())),
      None => Ok(None),
    }
  }
}

/// Sends `request`, one line with no line end of its own, to `port` on the machine of `agent`, and answers the
/// line that comes back within `wait`.
pub async fn ask(
  machine: &Machine,
  hub: &Hub,
  agent: &str,
  port: u16,
  request: &str,
  wait: Duration,
) -> Result<String, Unanswered> {
  let token = hub_token(machine, &hub.token_file).map_err(Unanswered::Unreached)?;
  let handshake = handshake(&hub.url, agent, port, &token).map_err(Unanswered::Unreached)?;
  let connecting = tokio_tungstenite::connect_async_with_config(handshake, None, true);
  let socket = match tokio::time::timeout(CONNECT_WAIT, connecting).await {
    Ok(Ok((socket, _))) => socket,
    Ok(Err(WsError::Http(refusal))) => {
      return Err(refused(refusal.status().as_u16(), refusal.body().as_deref()));
    }
    Ok(Err(why)) => {
      return Err(Unanswered::Unreached(format!(
        "the hub at {} did not answer: {}",
        hub.url,
        last_line(&why.to_string()).unwrap_or_default()
      )));
    }
    Err(_) => return Err(Unanswered::Unreached(format!("the hub at {} did not answer in time", hub.url))),
  };
  let exchange = async {
    let (mut sink, mut source) = socket.split();
    let line = format!("{request}\n");

    for chunk in line.as_bytes().chunks(CHUNK_BYTES) {
      sink
        .send(Message::Binary(chunk.to_vec().into()))
        .await
        .map_err(|why| Unanswered::Ended(format!("the request could not be sent whole: {why}")))?;
    }

    // The sending half stays open until the answer is read: the hub ends the stream once it closes.
    let mut answer = AnswerLine::default();

    while let Some(message) = source.next().await {
      let bytes = match message {
        Ok(Message::Binary(bytes)) => bytes,
        Ok(Message::Close(Some(frame))) if frame.code != CloseCode::Normal => {
          return Err(Unanswered::Ended(format!("the stream to the PC failed: {}", frame.reason)));
        }
        Ok(Message::Close(_)) => break,
        Ok(_) => continue,
        Err(why) => return Err(Unanswered::Ended(format!("the hub's connection failed: {why}"))),
      };
      if let Some(line) = answer.feed(&bytes)? {
        return Ok(line);
      }
    }

    Err(Unanswered::Ended("the stream closed before an answer".into()))
  };

  tokio::time::timeout(wait, exchange)
    .await
    .unwrap_or_else(|_| Err(Unanswered::Ended("no answer came in time".into())))
}

/// The upgrade request for a stream to `port` of `agent`, under the hub's token.
fn handshake(
  hub: &str,
  agent: &str,
  port: u16,
  token: &str,
) -> Result<tokio_tungstenite::tungstenite::handshake::client::Request, String> {
  let unusable = || format!("the hub's address {hub} cannot be connected to");
  let mut url = Url::parse(&format!("{hub}/connect")).map_err(|_| unusable())?;

  if url.scheme() != "http" {
    return Err(format!("the hub at {hub} is not an http address, the one kind a stream is opened to"));
  }

  url.set_scheme("ws").map_err(|()| unusable())?;
  url.query_pairs_mut().append_pair("agent", agent).append_pair("port", &port.to_string());

  let mut request = url.as_str().into_client_request().map_err(|_| unusable())?;
  let bearer = HeaderValue::from_str(&format!("Bearer {token}"))
    .map_err(|_| "the hub's token cannot be sent as a header".to_owned())?;

  request.headers_mut().insert(AUTHORIZATION, bearer);

  Ok(request)
}

/// What a hub's refusal of the upgrade says, by the code in its body where the body came with it.
fn refused(status: u16, body: Option<&[u8]>) -> Unanswered {
  let body: Value = body.and_then(|body| serde_json::from_slice(body).ok()).unwrap_or_default();

  match body["code"].as_str() {
    Some("port-not-offered") => Unanswered::NotOffered,
    Some("unknown-agent" | "no-agent") => Unanswered::Absent,
    _ => Unanswered::Unreached(match body["error"].as_str() {
      Some(error) => {
        format!("the hub refused the stream ({status}): {}", last_line(error).unwrap_or_default())
      }
      None => format!("the hub refused the stream ({status})"),
    }),
  }
}
