//! A byte stream to a port of an agent's machine, through its hub's `GET /connect`: JSON lines, one each way for
//! one request and answer, or many for a call kept open. The control token is read out of the hub's token file
//! for that one stream and is part of no answer and no message.

use std::time::Duration;

use futures::{Sink, SinkExt, Stream, StreamExt};
use serde_json::Value;
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::header::{AUTHORIZATION, HeaderValue};
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use tokio_tungstenite::tungstenite::{Error as WsError, Message};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};
use url::Url;

use crate::hub::hub_token;
use crate::rows::Hub;
use crate::talk::{Carrier, Talk, is_last};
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

/// The lines a stream brings, put together from its pieces.
#[derive(Default)]
pub struct AnswerLine {
  held: Vec<u8>,
  /// How much of `held` is known to hold no line end.
  scanned: usize,
}

impl AnswerLine {
  /// The next whole line once `bytes` are taken in; what follows it waits for the next call.
  pub fn feed(&mut self, bytes: &[u8]) -> Result<Option<String>, Unanswered> {
    self.held.extend_from_slice(bytes);

    let end = self.held[self.scanned..]
      .iter()
      .position(|byte| *byte == b'\n')
      .map(|at| self.scanned + at);

    if end.unwrap_or(self.held.len()) > ANSWER_MOST {
      return Err(Unanswered::Ended("the answer is longer than one may be".into()));
    }

    let Some(end) = end else {
      self.scanned = self.held.len();
      return Ok(None);
    };
    let rest = self.held.split_off(end + 1);
    let mut line = std::mem::replace(&mut self.held, rest);

    self.scanned = 0;
    line.pop();
    String::from_utf8(line)
      .map(Some)
      .map_err(|_| Unanswered::Ended("the answer is not text".into()))
  }
}

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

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
  let socket = connect(machine, hub, agent, port).await?;
  let exchange = async {
    let (mut sink, mut source) = socket.split();

    send(&mut sink, request).await?;

    // The sending half stays open until the answer is read: the hub ends the stream once it closes.
    let mut answer = AnswerLine::default();

    loop {
      if let Some(line) = next_line(&mut source, &mut answer).await? {
        return Ok(line);
      }
    }
  };

  tokio::time::timeout(wait, exchange)
    .await
    .unwrap_or_else(|_| Err(Unanswered::Ended("no answer came in time".into())))
}

/// The same stream kept open, `request` its first line.
pub async fn open(
  machine: &Machine,
  hub: &Hub,
  agent: &str,
  port: u16,
  request: &str,
) -> Result<Talk, Unanswered> {
  let socket = connect(machine, hub, agent, port).await?;
  let (talk, carrier) = Talk::pair();

  talk.say(request.to_owned());
  tokio::spawn(carry(socket, carrier));

  Ok(talk)
}

async fn carry(socket: Socket, carrier: Carrier) {
  let (mut sink, mut source) = socket.split();
  let Carrier { mut said, heard } = carrier;
  let saying = async {
    while let Some(line) = said.recv().await {
      // A stream that takes nothing more is told of by what is heard.
      if send(&mut sink, &line).await.is_err() {
        std::future::pending::<()>().await;
      }
    }
  };
  let hearing = async {
    let mut lines = AnswerLine::default();

    loop {
      let line = match next_line(&mut source, &mut lines).await {
        Ok(Some(line)) => Ok(line),
        Ok(None) => continue,
        Err(why) => Err(why),
      };
      let over = line.as_ref().map_or(true, |line| is_last(line));

      if heard.send(line).is_err() || over {
        break;
      }
    }
  };

  tokio::select! {
    () = saying => {}
    () = hearing => {}
  }
}

async fn connect(machine: &Machine, hub: &Hub, agent: &str, port: u16) -> Result<Socket, Unanswered> {
  let token = hub_token(machine, &hub.token_file).map_err(Unanswered::Unreached)?;
  let handshake = handshake(&hub.url, agent, port, &token).map_err(Unanswered::Unreached)?;
  let connecting = tokio_tungstenite::connect_async_with_config(handshake, None, true);

  match tokio::time::timeout(CONNECT_WAIT, connecting).await {
    Ok(Ok((socket, _))) => Ok(socket),
    Ok(Err(WsError::Http(refusal))) => Err(refused(refusal.status().as_u16(), refusal.body().as_deref())),
    Ok(Err(why)) => Err(Unanswered::Unreached(format!(
      "the hub at {} did not answer: {}",
      hub.url,
      last_line(&why.to_string()).unwrap_or_default()
    ))),
    Err(_) => Err(Unanswered::Unreached(format!("the hub at {} did not answer in time", hub.url))),
  }
}

async fn send(
  sink: &mut (impl Sink<Message, Error = WsError> + Unpin),
  line: &str,
) -> Result<(), Unanswered> {
  let line = format!("{line}\n");

  for chunk in line.as_bytes().chunks(CHUNK_BYTES) {
    sink
      .send(Message::Binary(chunk.to_vec().into()))
      .await
      .map_err(|why| Unanswered::Ended(format!("the request could not be sent whole: {why}")))?;
  }

  Ok(())
}

/// The next line of the stream's, or none where more of it has to arrive first. Safe to drop while it waits.
async fn next_line(
  source: &mut (impl Stream<Item = Result<Message, WsError>> + Unpin),
  lines: &mut AnswerLine,
) -> Result<Option<String>, Unanswered> {
  if let Some(line) = lines.feed(&[])? {
    return Ok(Some(line));
  }

  let ended = || Unanswered::Ended("the stream closed before an answer".into());

  match source.next().await {
    Some(Ok(Message::Binary(bytes))) => lines.feed(&bytes),
    Some(Ok(Message::Close(Some(frame)))) if frame.code != CloseCode::Normal => {
      Err(Unanswered::Ended(format!("the stream to the PC failed: {}", frame.reason)))
    }
    Some(Ok(Message::Close(_))) | None => Err(ended()),
    Some(Ok(_)) => Ok(None),
    Some(Err(why)) => Err(Unanswered::Ended(format!("the hub's connection failed: {why}"))),
  }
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
