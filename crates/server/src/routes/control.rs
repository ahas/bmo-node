//! The control engine of an ssh node's PC, reached over the login kept to it (docs/api.md, 「Nodes」): one request
//! and its answer, or a call kept open, whose lines from the PC stream back while further ones are said into it.

use std::convert::Infallible;
use std::sync::{Arc, PoisonError};
use std::time::Duration;

use axum::Json;
use axum::body::{Body, Bytes};
use axum::extract::Path;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use bmo_node_client::nodes::{
  CONTROL_TALK, ControlAnswer, ControlAsk, ControlLine, LoginShell, NodeKind, Unanswered as Unsent,
};
use futures_util::stream::{self, StreamExt};
use node_check::hub_stream::Unanswered;
use node_check::rows::SshTarget;
use node_check::talk::{Talk, is_last};

use super::admission::upstream;
use super::{Shared, node};
use crate::reply::{Answer, Done, Reply, body};
use crate::{Service, views};

/// The login of the node's PC, or why none is reached here or the line may not be sent.
fn login(service: &Service, name: &str, line: &str, field: &str) -> Result<SshTarget, Reply> {
  one_line(line, field)?;

  let node = node(service, name)?;

  if node.kind != NodeKind::Ssh || LoginShell::of_code(&node.shell) != Some(LoginShell::Powershell) {
    return Err(Reply::bad_field(format!(
      "the node {name} is no ssh node whose login answers in PowerShell, the one kind whose PC is reached here"
    )));
  }

  Ok(views::ssh_target(&node)?)
}

// A second line would be a request, or a stop, of its own on the connection every caller shares.
fn one_line(line: &str, field: &str) -> Result<(), Reply> {
  if line.contains(['\n', '\r']) {
    return Err(Reply::bad_field(format!("{field} is one line, with no line break in it")));
  }

  Ok(())
}

fn why(unanswered: Unanswered) -> (Unsent, String) {
  match unanswered {
    Unanswered::Ended(why) => (Unsent::Ended, why),
    Unanswered::Unreached(why) => (Unsent::Unreached, why),
    // Said of a hub's stream alone.
    Unanswered::NotOffered | Unanswered::Absent => {
      (Unsent::Unreached, "the PC could not be reached".to_owned())
    }
  }
}

/// One request carried to the PC. Every refusal comes before anything is sent; after that the answer says how far
/// the request got.
pub async fn request(service: Shared, Path(name): Path<String>, bytes: Bytes) -> Answer<ControlAnswer> {
  let asked: ControlAsk = body(&bytes)?;
  let target = login(&service, &name, &asked.request, "request")?;
  let wait = Duration::from_millis(asked.wait_ms);
  let answered = match service.held.ask(&service.machine, &target, &asked.request, wait).await {
    Ok(answer) => ControlAnswer::Answered { answer },
    Err(unanswered) => {
      let (unanswered, why) = why(unanswered);

      ControlAnswer::Unanswered { unanswered, why }
    }
  };

  Ok(Json(answered))
}

/// A kept call's place in the service, given up with its stream.
struct Open {
  service: Arc<Service>,
  at: (String, String),
}

impl Drop for Open {
  fn drop(&mut self) {
    self.service.talks.lock().unwrap_or_else(PoisonError::into_inner).remove(&self.at);
  }
}

fn number() -> Result<String, Reply> {
  let mut bytes = [0u8; 16];

  getrandom::fill(&mut bytes).map_err(|why| Reply::failed(format!("no number could be drawn: {why}")))?;

  Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// Opens a kept call with `line` as its first, and streams the PC's lines back through the last one. A caller that
/// leaves takes the call with it.
pub async fn live(service: Shared, Path(name): Path<String>, bytes: Bytes) -> Result<Response, Reply> {
  let asked: ControlLine = body(&bytes)?;
  let target = login(&service, &name, &asked.line, "line")?;
  let talk = number()?;
  // Nothing has been sent where this fails.
  let opened = service
    .held
    .open(&service.machine, &target, &asked.line)
    .await
    .map_err(|unanswered| upstream(why(unanswered).1))?;
  let at = (name, talk.clone());

  service
    .talks
    .lock()
    .unwrap_or_else(PoisonError::into_inner)
    .insert(at.clone(), opened.voice());

  let open = Open {
    service: service.0.clone(),
    at,
  };
  let lines = stream::unfold(Some((opened, open)), |kept: Option<(Talk, Open)>| async move {
    let (mut talk, open) = kept?;
    let line = talk.hear().await.ok()?;
    let rest = (!is_last(&line)).then_some((talk, open));

    Some((Ok::<_, Infallible>(format!("{line}\n")), rest))
  });
  let headers = [(header::CONTENT_TYPE.as_str(), "application/x-ndjson".to_owned()), (CONTROL_TALK, talk)];

  // Ends once the service is told to stop, so no call holds the drain open.
  let until_stopped = service.stopping.clone().cancelled_owned();

  Ok((headers, Body::from_stream(lines.take_until(until_stopped))).into_response())
}

/// One further line of a kept call.
pub async fn say(service: Shared, Path((name, talk)): Path<(String, String)>, bytes: Bytes) -> Done {
  let asked: ControlLine = body(&bytes)?;

  one_line(&asked.line, "line")?;

  let said = service
    .talks
    .lock()
    .unwrap_or_else(PoisonError::into_inner)
    .get(&(name, talk))
    .is_some_and(|voice| voice.say(asked.line));

  if !said {
    return Err(Reply::not_found("no call is open under this number on this node"));
  }

  Ok(StatusCode::NO_CONTENT)
}
