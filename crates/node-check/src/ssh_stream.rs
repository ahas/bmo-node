//! One request and one answer over an ssh login to a Windows PC: the login starts the PC's relay listening on a
//! loopback port and forwards a socket here to it. The request travels that socket, since what a login's
//! standard input does differs by its shell, under a token drawn for this one call.

use std::process::Stdio;
use std::time::Duration;

use policy::ssh::SSH;
use serde_json::json;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;
use tokio::process::{Child, Command};

use crate::forward::Forward;
use crate::hub_stream::{AnswerLine, Unanswered};
use crate::powershell::{powershell_command, readable};
use crate::rows::SshTarget;
use crate::ssh::{SshRun, login_args, read_run};
use crate::{Machine, last_line};

/// How long the login and the relay's start may take before anything is sent.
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

/// What the script said before anything was sent.
enum Start {
  Ready,
  Absent,
  /// The login's output ended with neither.
  Ended,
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
  let unmade = |why: String| Unanswered::Unreached(format!("the channel to the PC was not made: {why}"));
  let forward = Forward::new().map_err(unmade)?;
  let token = drawn_token().map_err(unmade)?;
  let script = format!("{RELAY}& $relay --listen {} {token}", forward.port());
  let command = powershell_command(&script, None);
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

  let answered = match started {
    Ok(Start::Ready) => exchange(&forward, &token, request, wait).await,
    Ok(Start::Absent) => Ok(absent()),
    Ok(Start::Ended) => Err(Unanswered::Unreached(why_ended(&mut child, errors, said).await)),
    Err(_) => Err(Unanswered::Unreached("the PC's relay did not start in time".into())),
  };
  let _ = child.kill().await;

  answered
}

fn drawn_token() -> Result<String, String> {
  let mut drawn = [0; 16];
  getrandom::fill(&mut drawn).map_err(|why| why.to_string())?;

  Ok(format!("{:032x}", u128::from_ne_bytes(drawn)))
}

async fn start(out: &mut (impl AsyncBufReadExt + Unpin)) -> Start {
  let mut line = Vec::new();

  while out.read_until(b'\n', &mut line).await.is_ok_and(|read| read > 0) {
    match line.trim_ascii_end() {
      b"@@ready" => return Start::Ready,
      b"@@absent" => return Start::Absent,
      _ => line.clear(),
    }
  }

  Start::Ended
}

async fn exchange(
  forward: &Forward,
  token: &str,
  request: &str,
  wait: Duration,
) -> Result<String, Unanswered> {
  let mut door = UnixStream::connect(forward.door())
    .await
    .map_err(|why| Unanswered::Unreached(format!("the channel to the PC did not open: {why}")))?;
  let talk = async {
    // The sending half stays open until the answer is read: the relay lets go once it closes.
    door
      .write_all(format!("{token}\n{request}\n").as_bytes())
      .await
      .map_err(|why| Unanswered::Ended(format!("the request could not be sent whole: {why}")))?;

    let mut answer = AnswerLine::default();
    let mut buffer = vec![0; 64 * 1024];

    loop {
      let read = door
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
  };

  tokio::time::timeout(wait, talk)
    .await
    .unwrap_or_else(|_| Err(Unanswered::Ended("no answer came in time".into())))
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
    .unwrap_or_else(|| "the login ended before the PC's relay was ready".into())
}
