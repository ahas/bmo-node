//! A script run on a Windows PC over one ssh login, listening on a loopback port the login forwards a socket here
//! to, and one request asked of the PC's relay that way. What is sent travels that socket, since what a login's
//! standard input does differs by its shell, under a token drawn for the one login.

use std::process::Stdio;
use std::time::Duration;

use policy::ssh::SSH;
use serde_json::json;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;
use tokio::process::{Child, ChildStderr, ChildStdout, Command};

use crate::forward::Forward;
use crate::hub_stream::{AnswerLine, Unanswered};
use crate::powershell::{powershell_command, readable};
use crate::rows::SshTarget;
use crate::ssh::{SshRun, login_args, read_run};
use crate::{Machine, last_line};

/// How long the login and the script's start may take before anything is sent.
const START_WAIT: Duration = Duration::from_secs(60);

/// How long an ssh that closed its output is waited on for its exit and its last words.
const END_WAIT: Duration = Duration::from_secs(5);

/// Where the relay stands on a PC: the version `current.txt` names, under the user's local application data.
const RELAY: &str = r#"
$ErrorActionPreference = 'Stop'
$root = Join-Path (Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'bmo') 'control'
$current = Join-Path $root 'current.txt'
$relay = $null
if (Test-Path -LiteralPath $current) {
  $relay = Join-Path (Join-Path $root "$(Get-Content -LiteralPath $current)".Trim()) 'bmo-control-relay.exe'
}
if (-not $relay -or -not (Test-Path -LiteralPath $relay)) { '@@absent'; exit }
"#;

/// The socket to a script that listens on the PC. Dropping it ends the login.
pub struct Door {
  pub stream: UnixStream,
  /// What the script takes as the first line of what it is sent.
  pub token: String,
  // Held open, so a script that prints more never meets a closed pipe.
  _output: BufReader<ChildStdout>,
  _errors: ChildStderr,
  _login: Child,
  _forward: Forward,
}

/// How a script started on the PC.
pub enum Opened {
  /// It said `@@ready`, and listens.
  Ready(Box<Door>),
  /// It said this other word after `@@`, and takes nothing.
  Said(String),
}

/// Runs what `script` makes of the port and the token on the PC `target` logs in to. A failure has sent the PC
/// nothing.
pub async fn open(
  machine: &Machine,
  target: &SshTarget,
  script: impl FnOnce(u16, &str) -> String,
) -> Result<Opened, Unanswered> {
  let unmade = |why: String| Unanswered::Unreached(format!("the channel to the PC was not made: {why}"));
  let forward = Forward::new().map_err(unmade)?;
  let token = drawn_token().map_err(unmade)?;
  let command = powershell_command(&script(forward.port(), &token), None);
  let login = login_args(machine, &SSH.batch, target, Some(&command)).map_err(Unanswered::Unreached)?;
  let mut child = Command::new(&machine.ssh)
    .args(forward.args())
    .args(login)
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped())
    .kill_on_drop(true)
    .spawn()
    .map_err(|why| Unanswered::Unreached(format!("ssh could not be started: {why}")))?;
  let (Some(out), Some(mut errors)) = (child.stdout.take(), child.stderr.take()) else {
    return Err(Unanswered::Unreached("ssh was started without its output".into()));
  };
  let mut out = BufReader::new(out);
  let mut said = Vec::new();
  let started = {
    let starting = tokio::time::timeout(START_WAIT, start(&mut out));
    let hearing = errors.read_to_end(&mut said);
    tokio::pin!(starting, hearing);

    // The words are read beside the start, so a talkative login never stands still on a full pipe.
    tokio::select! {
      started = &mut starting => started,
      _ = &mut hearing => starting.await,
    }
  };

  match started {
    Ok(Some(word)) if word == "ready" => {
      let stream = UnixStream::connect(forward.door())
        .await
        .map_err(|why| Unanswered::Unreached(format!("the channel to the PC did not open: {why}")))?;

      Ok(Opened::Ready(Box::new(Door {
        stream,
        token,
        _output: out,
        _errors: errors,
        _login: child,
        _forward: forward,
      })))
    }
    Ok(Some(word)) => Ok(Opened::Said(word)),
    Ok(None) => Err(Unanswered::Unreached(why_ended(&mut child, errors, said).await)),
    Err(_) => Err(Unanswered::Unreached("the PC did not answer the login in time".into())),
  }
}

/// Sends `request`, one line with no line end of its own, to the relay on the PC `target` logs in to, and answers
/// the line that comes back within `wait`. A PC that holds no relay answers `engine-absent` itself. Dropping the
/// call ends its ssh.
pub async fn ask(
  machine: &Machine,
  target: &SshTarget,
  request: &str,
  wait: Duration,
) -> Result<String, Unanswered> {
  let relay = |port: u16, token: &str| format!("{RELAY}& $relay --listen {port} {token}");

  match open(machine, target, relay).await? {
    Opened::Ready(door) => exchange(*door, request, wait).await,
    Opened::Said(word) if word == "absent" => Ok(absent()),
    Opened::Said(word) => Err(Unanswered::Unreached(format!("the PC answered the login with @@{word}"))),
  }
}

fn drawn_token() -> Result<String, String> {
  let mut drawn = [0; 16];
  getrandom::fill(&mut drawn).map_err(|why| why.to_string())?;

  Ok(format!("{:032x}", u128::from_ne_bytes(drawn)))
}

/// The first word the script says after `@@`; none where its output ended with none.
async fn start(out: &mut (impl AsyncBufReadExt + Unpin)) -> Option<String> {
  let mut line = Vec::new();

  while out.read_until(b'\n', &mut line).await.is_ok_and(|read| read > 0) {
    if let Some(word) = line.trim_ascii_end().strip_prefix(b"@@") {
      return Some(String::from_utf8_lossy(word).into_owned());
    }

    line.clear();
  }

  None
}

async fn exchange(mut door: Door, request: &str, wait: Duration) -> Result<String, Unanswered> {
  let talk = async {
    // The sending half stays open until the answer is read: the relay lets go once it closes.
    door
      .stream
      .write_all(format!("{}\n{request}\n", door.token).as_bytes())
      .await
      .map_err(|why| Unanswered::Ended(format!("the request could not be sent whole: {why}")))?;

    answer_line(&mut door.stream).await
  };

  tokio::time::timeout(wait, talk)
    .await
    .unwrap_or_else(|_| Err(Unanswered::Ended("no answer came in time".into())))
}

/// The one line a script answers with on its socket.
pub async fn answer_line(stream: &mut UnixStream) -> Result<String, Unanswered> {
  let mut answer = AnswerLine::default();
  let mut buffer = vec![0; 64 * 1024];

  loop {
    let read = stream
      .read(&mut buffer)
      .await
      .map_err(|why| Unanswered::Ended(format!("the channel to the PC failed: {why}")))?;

    if read == 0 {
      return Err(Unanswered::Ended("the channel closed before an answer".into()));
    }

    if let Some(line) = answer.feed(&buffer[..read])? {
      return Ok(line);
    }
  }
}

/// The answer the relay would give, made here since there is none to give it.
fn absent() -> String {
  json!({
    "ok": false,
    "code": "engine-absent",
    "message": "The PC holds no control engine.",
    "did": 0,
  })
  .to_string()
}

/// Why a login ended before the relay was ready, in ssh's or PowerShell's own words where there are some.
async fn why_ended(child: &mut Child, mut errors: impl AsyncRead + Unpin, mut said: Vec<u8>) -> String {
  // A word cut off by the deadline is left out.
  let _ = tokio::time::timeout(END_WAIT, errors.read_to_end(&mut said)).await;
  let code = tokio::time::timeout(END_WAIT, child.wait())
    .await
    .ok()
    .and_then(Result::ok)
    .and_then(|status| status.code());
  let stderr = readable(&String::from_utf8_lossy(&said));
  let met = read_run(&SshRun {
    code,
    stderr: stderr.clone(),
  });

  met
    .detail
    .or_else(|| last_line(&stderr))
    .unwrap_or_else(|| "the login ended before the PC was ready".into())
}
