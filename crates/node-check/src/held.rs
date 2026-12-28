//! The connection kept to each PC: one ssh login that runs the PC's relay and carries many numbered requests and
//! their answers, so a request pays no login of its own.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use policy::ssh::SSH;
use serde::Deserialize;
use serde_json::json;
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::sync::{mpsc, oneshot};
use tokio::time::timeout;

use crate::Machine;
use crate::hub_stream::{ANSWER_MOST, Unanswered};
use crate::rows::SshTarget;
use crate::ssh_stream::{self, Door, Opened, START_WAIT};

/// What a login runs on the PC to bridge its socket to the relay.
const ASK: &str = include_str!("ssh_ask.ps1");

/// How long a connection with no call is kept, which is as long as an engine lasts unused.
const IDLE: Duration = Duration::from_secs(30 * 60);

/// The most a line of the relay's may hold: an answer and its number.
const LINE_MOST: u64 = ANSWER_MOST as u64 + 32;

/// The connections kept, one to each PC.
#[derive(Default)]
pub struct Held {
  slots: Mutex<HashMap<SshTarget, Arc<Slot>>>,
  numbered: AtomicU64,
}

/// One PC's connection, locked while it is made so that calls arriving together share one login.
type Slot = tokio::sync::Mutex<Option<Link>>;

/// A connection as its callers reach it. It ends once nobody holds a way to it.
#[derive(Clone)]
struct Link {
  calls: mpsc::UnboundedSender<Call>,
}

enum Call {
  Asks(u64, String, oneshot::Sender<String>),
  Left(u64),
}

enum Up {
  Link(Link),
  /// No request can be carried, which this answer says in the relay's place.
  Lacking(String),
}

/// A request on its way, whose number is sent alone where its caller stops waiting.
struct Leaving {
  link: Option<Link>,
  number: u64,
}

impl Drop for Leaving {
  fn drop(&mut self) {
    if let Some(link) = &self.link {
      // A connection that has ended took the request with it.
      let _ = link.calls.send(Call::Left(self.number));
    }
  }
}

impl Held {
  /// Sends `request`, one line with no line end of its own, to the control engine of the PC `target` logs in to, and
  /// answers the line that comes back within `wait`. A PC with no relay, or one that serves a single request, is
  /// answered here. A request that was on its way is never sent again; dropping the call stops it on the PC.
  pub async fn ask(
    &self,
    machine: &Machine,
    target: &SshTarget,
    request: &str,
    wait: Duration,
  ) -> Result<String, Unanswered> {
    let slot = self
      .slots
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .entry(target.clone())
      .or_default()
      .clone();
    let number = self.numbered.fetch_add(1, Ordering::Relaxed);

    // A second time only where the connection had ended before it took the request.
    for _ in 0..2 {
      let link = match reached(&slot, machine, target).await? {
        Up::Link(link) => link,
        Up::Lacking(answer) => return Ok(answer),
      };
      let (back, answer) = oneshot::channel();

      if link.calls.send(Call::Asks(number, request.to_owned(), back)).is_err() {
        continue;
      }

      let mut leaving = Leaving {
        link: Some(link),
        number,
      };
      let answer = timeout(wait, answer)
        .await
        .map_err(|_| Unanswered::Ended("no answer came in time".into()))?
        .map_err(|_| Unanswered::Ended("the connection to the PC ended before an answer".into()))?;

      if let Some(link) = leaving.link.take()
        && lacks_engine(&answer)
      {
        retire(&slot, &link).await;
      }

      return Ok(answer);
    }

    Err(Unanswered::Unreached("the connection to the PC ended as soon as it was made".into()))
  }
}

async fn reached(slot: &Slot, machine: &Machine, target: &SshTarget) -> Result<Up, Unanswered> {
  let mut kept = slot.lock().await;

  if let Some(link) = kept.as_ref().filter(|link| !link.calls.is_closed()) {
    return Ok(Up::Link(link.clone()));
  }

  *kept = None;

  let up = up(machine, target).await?;

  if let Up::Link(link) = &up {
    *kept = Some(link.clone());
  }

  Ok(up)
}

/// Lets no further call take `link`; those on it are still answered.
async fn retire(slot: &Slot, link: &Link) {
  let mut kept = slot.lock().await;

  if kept.as_ref().is_some_and(|kept| kept.calls.same_channel(&link.calls)) {
    *kept = None;
  }
}

async fn up(machine: &Machine, target: &SshTarget) -> Result<Up, Unanswered> {
  let script = |port: u16, token: &str| format!("$port = {port}\n$token = '{token}'\n{ASK}");
  let mut door = match ssh_stream::open_as(machine, &SSH.held, target, script).await? {
    Opened::Ready(door) => door,
    Opened::Said(word) if word == "absent" => {
      return Ok(Up::Lacking(lacking("engine-absent", "The PC holds no control engine.")));
    }
    Opened::Said(word) => {
      return Err(Unanswered::Unreached(format!("the PC answered the login with @@{word}")));
    }
  };
  let ready = async {
    door.stream.write_all(format!("{}\n", door.token).as_bytes()).await?;

    let mut line = Vec::new();

    // Nothing follows the line until something is asked, so nothing is lost with the reader.
    BufReader::new(&mut door.stream).take(64).read_until(b'\n', &mut line).await?;

    Ok::<_, std::io::Error>(line)
  };

  match timeout(START_WAIT, ready).await {
    Ok(Ok(line)) if line == b"@@ready\n" => {
      let (calls, taken) = mpsc::unbounded_channel();

      tokio::spawn(keep(door, taken));

      Ok(Up::Link(Link { calls }))
    }
    // A relay that ends without saying it is ready is one from before it served many requests.
    Ok(Ok(_)) => {
      let message = "The PC's control engine is an older one; nothing was done.";

      Ok(Up::Lacking(lacking("engine-outdated", message)))
    }
    Ok(Err(why)) => Err(Unanswered::Unreached(format!("the channel to the PC failed: {why}"))),
    Err(_) => Err(Unanswered::Unreached("the PC's relay did not come up in time".into())),
  }
}

// Carries the calls to one relay and its answers back, until it ends, nobody holds a way to it or it has lain idle.
// What it was asked and has not answered ends with it, since what ran is not known.
async fn keep(mut door: Box<Door>, mut calls: mpsc::UnboundedReceiver<Call>) {
  {
    let waiting = Mutex::new(HashMap::<u64, oneshot::Sender<String>>::new());
    let held = || waiting.lock().unwrap_or_else(PoisonError::into_inner);
    let (read, mut write) = door.stream.split();
    let taken = async {
      loop {
        let call = match timeout(IDLE, calls.recv()).await {
          Ok(Some(call)) => call,
          Ok(None) => break,
          Err(_) => {
            // Closed before the loop ends, so a call arriving now makes a new connection.
            if held().is_empty() {
              calls.close();
            }

            continue;
          }
        };
        let line = match call {
          Call::Asks(number, request, back) => {
            held().insert(number, back);
            format!("{number} {request}\n")
          }
          Call::Left(number) => {
            held().remove(&number);
            format!("{number}\n")
          }
        };

        if write.write_all(line.as_bytes()).await.is_err() {
          break;
        }
      }
    };
    let answered = async {
      let mut read = BufReader::new(read);

      while let Some((number, answer)) = next_answer(&mut read).await {
        let back = held().remove(&number);

        // A number with nothing after it has no answer, which dropping the way back tells.
        if let (Some(back), Some(answer)) = (back, answer) {
          let _ = back.send(answer);
        }
      }
    };

    tokio::select! {
      () = taken => {}
      () = answered => {}
    }
  }

  drop(calls);
  door.end().await;
}

/// The next line of the relay's: a request's number and its answer. None once there is no whole line.
async fn next_answer(read: &mut (impl AsyncBufRead + Unpin)) -> Option<(u64, Option<String>)> {
  let mut line = Vec::new();

  read.take(LINE_MOST).read_until(b'\n', &mut line).await.ok()?;

  if line.pop() != Some(b'\n') {
    return None;
  }

  let line = String::from_utf8(line).ok()?;

  match line.split_once(' ') {
    Some((number, answer)) => Some((number.parse().ok()?, Some(answer.to_owned()))),
    None => Some((line.parse().ok()?, None)),
  }
}

/// Whether the engine's answer says the connection's relay is not the one to ask again.
fn lacks_engine(answer: &str) -> bool {
  #[derive(Deserialize)]
  struct Coded {
    code: Option<String>,
  }

  serde_json::from_str::<Coded>(answer)
    .is_ok_and(|said| matches!(said.code.as_deref(), Some("engine-absent" | "engine-outdated")))
}

/// The answer the relay would give, made here since there is none to give it.
fn lacking(code: &str, message: &str) -> String {
  json!({ "ok": false, "code": code, "message": message, "did": 0 }).to_string()
}
