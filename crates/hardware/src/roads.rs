//! A machine's own road for its live run (docs/hardware.md, 「Which machines」): a local shell for this
//! machine, the check's own login for an ssh node — a POSIX shell reading the script from its standard
//! input, or Windows PowerShell handed it as its command — and the hub's exec aimed at the node's own
//! agent for a hub node. Each line the script prints is handed on as it comes, and a run stopped is
//! ended at once. A run on a local shell or an ssh login is sent a beat on its standard input where asked,
//! an empty line again and again, by which its script tells that the run is still held.

use std::borrow::Cow;
use std::process::Stdio;
use std::time::Duration;

use node_check::rows::{Hub, SshTarget};
use node_check::ssh::{SshRun, login_args, read_run};
use node_check::{DETAIL_MOST, Machine, last_line};
use policy::ssh::SSH;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::process::{ChildStdin, Command};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::hub_exec::{Ended, HubExec};

/// How often a run held open is sent its beat.
pub const BEAT: Duration = Duration::from_secs(2);

/// What a machine is read by.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
  Local,
  Ssh {
    target: SshTarget,
    powershell: bool,
  },
  /// A hub node, `powershell` where its agent runs on a Windows host and takes a PowerShell command.
  Hub {
    hub: Hub,
    agent: String,
    powershell: bool,
  },
}

impl Source {
  /// Whether the road takes a script in Windows PowerShell rather than a POSIX shell.
  pub fn powershell(&self) -> bool {
    matches!(
      self,
      Self::Ssh {
        powershell: true,
        ..
      } | Self::Hub {
        powershell: true,
        ..
      }
    )
  }

  /// How long one live run lasts where the road itself stops a run: through a hub, inside the five
  /// minutes the hub gives an exec. None on a local shell or an ssh login, where a run lasts until its
  /// stream ends.
  pub fn run_seconds(&self) -> Option<i64> {
    match self {
      Self::Hub { .. } => Some(4 * 60),
      _ => None,
    }
  }

  /// What tells one road from another, so a machine whose road changed is read anew.
  pub fn road(&self) -> String {
    format!("{self:?}")
  }
}

/// How a run held open ended: whether its script ended well, and what the road met where it did not.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StreamEnd {
  pub ok: bool,
  pub failure: String,
}

/// Lines out of a stream of bytes, each without its carriage return, the last one handed on even
/// where nothing ends it; whether whoever reads them is still there.
struct Lines {
  rest: Vec<u8>,
}

impl Lines {
  async fn feed(&mut self, bytes: &[u8], lines: &mpsc::Sender<String>) -> bool {
    self.rest.extend_from_slice(bytes);

    while let Some(cut) = self.rest.iter().position(|&byte| byte == b'\n') {
      let line: Vec<u8> = self.rest.drain(..=cut).collect();

      if lines.send(text(&line[..line.len() - 1])).await.is_err() {
        return false;
      }
    }

    true
  }

  async fn finish(self, lines: &mpsc::Sender<String>) {
    if !self.rest.is_empty() {
      let _ = lines.send(text(&self.rest)).await;
    }
  }
}

fn text(line: &[u8]) -> String {
  String::from_utf8_lossy(line.strip_suffix(b"\r").unwrap_or(line)).into_owned()
}

async fn read_lines(mut out: impl AsyncRead + Unpin, lines: &mpsc::Sender<String>) {
  let mut buffer = vec![0; 16 * 1024];
  let mut split = Lines { rest: vec![] };

  loop {
    match out.read(&mut buffer).await {
      Ok(0) | Err(_) => break,
      Ok(read) => {
        if !split.feed(&buffer[..read], lines).await {
          return;
        }
      }
    }
  }

  split.finish(lines).await;
}

/// The script handed to a process on its standard input and, where the run has a beat, an empty line after it
/// every beat. It never ends by itself, and the input closes once it is dropped.
async fn feed(stdin: Option<ChildStdin>, script: Option<&str>, beat: Option<Duration>) {
  if let Some(mut stdin) = stdin {
    // A child gone before it was handed everything says so through its exit.
    let mut open = match script {
      Some(script) => stdin.write_all(script.as_bytes()).await.is_ok(),
      None => true,
    };

    if let Some(beat) = beat {
      while open {
        open = stdin.write_all(b"\n").await.is_ok();
        tokio::time::sleep(beat).await;
      }
    }
  }

  std::future::pending().await
}

/// A process held open with its script on its standard input where it takes one, and its beat where it has
/// one, its lines handed on, killed once the run is stopped; its exit code and what it said on its standard
/// error.
async fn stream_process(
  program: &str,
  args: &[String],
  script: Option<&str>,
  beat: Option<Duration>,
  lines: &mpsc::Sender<String>,
  stop: &CancellationToken,
) -> Result<(Option<i32>, String), String> {
  let fed = script.is_some() || beat.is_some();
  let mut child = Command::new(program)
    .args(args)
    .stdin(if fed { Stdio::piped() } else { Stdio::null() })
    .stdout(Stdio::piped())
    .stderr(Stdio::piped())
    .kill_on_drop(true)
    .spawn()
    .map_err(|why| format!("{program} could not be started: {why}"))?;
  // Part of this future, never a task of its own: a child of the killed process may still hold the input,
  // and would be sent beats for good.
  let feed = feed(child.stdin.take(), script, beat);

  let said = child.stderr.take().map(|mut stderr| {
    tokio::spawn(async move {
      let mut said = String::new();
      let _ = stderr.read_to_string(&mut said).await;
      said
    })
  });
  let out = child.stdout.take();
  let read = async {
    if let Some(out) = out {
      read_lines(out, lines).await;
    }
  };

  tokio::select! {
    () = read => {}
    () = feed => {}
    () = stop.cancelled() => {
      let _ = child.kill().await;
    }
  }

  let code = child.wait().await.ok().and_then(|status| status.code());
  let said = match said {
    Some(task) => task.await.unwrap_or_default(),
    None => String::new(),
  };

  Ok((code, said))
}

/// The script as a POSIX shell takes it on its standard input. Where beats follow it, it stands in one group
/// ending in `exit`: the shell has read it whole before anything in it reads the input, and ends with it
/// though the input stays open.
fn shell_input(script: &str, beat: Option<Duration>) -> Cow<'_, str> {
  match beat {
    Some(_) => format!("{{\n{script}\nexit\n}}\n").into(),
    None => script.into(),
  }
}

/// A script in the road's own language held open on a machine over its own road, each line it prints
/// handed on as it comes, until it ends or `stop` stops it. A local shell and an ssh login are sent a beat on
/// their standard input every `beat`, where one is given; a hub's exec takes none.
pub async fn stream(
  source: &Source,
  script: &str,
  lines: mpsc::Sender<String>,
  stop: CancellationToken,
  beat: Option<Duration>,
) -> StreamEnd {
  let ended = |code: Option<i32>, failure: String| StreamEnd {
    ok: code == Some(0),
    failure: if code == Some(0) { String::new() } else { failure },
  };

  match source {
    Source::Local => {
      let script = shell_input(script, beat);

      match stream_process("sh", &["-s".into()], Some(&script), beat, &lines, &stop).await {
        Ok((code, said)) => ended(
          code,
          last_line(&said).unwrap_or_else(|| format!("the script ended with {}", shown(code))),
        ),
        Err(why) => StreamEnd {
          ok: false,
          failure: why,
        },
      }
    }
    Source::Ssh { target, powershell } => {
      let machine = Machine::local();
      let (command, stdin) = if *powershell {
        (super::windows::powershell_command(script), None)
      } else {
        ("sh -s".to_owned(), Some(shell_input(script, beat)))
      };
      let args = match login_args(&machine, &SSH.batch, target, Some(&command)) {
        Ok(args) => args,
        Err(why) => {
          return StreamEnd {
            ok: false,
            failure: why,
          };
        }
      };

      let program = machine.ssh.to_string_lossy();

      match stream_process(&program, &args, stdin.as_deref(), beat, &lines, &stop).await {
        Ok((code, said)) => {
          let met = read_run(&SshRun {
            code,
            stderr: said.clone(),
          });

          ended(
            code,
            met
              .detail
              .or_else(|| last_line(&said))
              .unwrap_or_else(|| format!("ssh ended with {}", shown(code))),
          )
        }
        Err(why) => StreamEnd {
          ok: false,
          failure: why,
        },
      }
    }
    Source::Hub {
      hub,
      agent,
      powershell,
    } => stream_through(&HubExec::new(hub.clone(), agent.clone(), *powershell), script, lines, stop).await,
  }
}

/// A script held open on a hub node through its hub, each line it prints handed on as it comes, until it
/// ends or `stop` stops it.
pub async fn stream_through(
  road: &HubExec,
  script: &str,
  lines: mpsc::Sender<String>,
  stop: CancellationToken,
) -> StreamEnd {
  let mut running = road.run(script.to_owned());
  let mut split = Lines { rest: vec![] };

  loop {
    tokio::select! {
      chunk = running.output.recv() => match chunk {
        Some(chunk) => {
          if !split.feed(&chunk, &lines).await {
            break;
          }
        }
        None => break,
      },
      // Whoever stops listening stops the exec: the road cancels it on the hub at once.
      () = stop.cancelled() => break,
    }
  }

  if stop.is_cancelled() {
    return StreamEnd {
      ok: false,
      failure: "the run was stopped".into(),
    };
  }

  split.finish(&lines).await;

  match running.ended.await {
    Ok(Ended::Code(0, _)) => StreamEnd {
      ok: true,
      failure: String::new(),
    },
    Ok(Ended::Code(code, said)) => StreamEnd {
      ok: false,
      failure: last_line(&said).unwrap_or_else(|| format!("the script ended with {code}")),
    },
    Ok(Ended::Failed(why)) => StreamEnd {
      ok: false,
      failure: why.chars().take(DETAIL_MOST).collect(),
    },
    Err(_) => StreamEnd {
      ok: false,
      failure: "the hub's stream closed without the command's end".into(),
    },
  }
}

fn shown(code: Option<i32>) -> String {
  code.map_or_else(|| "no code".to_owned(), |code| code.to_string())
}
