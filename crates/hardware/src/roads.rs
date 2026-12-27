//! A machine's own road for its live run (docs/hardware.md, 「Which machines」): a local shell for this
//! machine, the check's own login for an ssh node — a POSIX shell reading the script from its standard
//! input, or Windows PowerShell handed it as its command — and the hub's exec aimed at the node's own
//! agent for a hub node. Each line the script prints is handed on as it comes, and a run stopped is
//! ended at once. A run on a local shell or an ssh login is sent a beat where asked, an empty line again
//! and again, by which its script tells that the run is still held: on its standard input, or for Windows
//! PowerShell over a channel the same login forwards to a port of the script's.

use std::borrow::Cow;
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use node_check::rows::{Hub, SshTarget};
use node_check::ssh::{SshRun, login_args, read_run};
use node_check::{DETAIL_MOST, Machine, last_line};
use policy::ssh::SSH;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;
use tokio::process::{ChildStdin, Command};
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;

use crate::hub_exec::{Ended, HubExec};
use crate::windows::powershell_command;

/// How often a run held open is sent its beat.
pub const BEAT: Duration = Duration::from_secs(2);

/// The ports a Windows run may be told to take its beats on, drawn at random so one run seldom meets the port
/// of another.
const BEAT_PORTS: std::ops::Range<u32> = 20_000..45_000;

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
  /// Told at the first line that opens a section, by which the script is known to be running.
  began: Option<oneshot::Sender<()>>,
}

impl Lines {
  async fn feed(&mut self, bytes: &[u8], lines: &mpsc::Sender<String>) -> bool {
    self.rest.extend_from_slice(bytes);

    while let Some(cut) = self.rest.iter().position(|&byte| byte == b'\n') {
      let line: Vec<u8> = self.rest.drain(..=cut).collect();

      if line.starts_with(b"@@")
        && let Some(began) = self.began.take()
      {
        let _ = began.send(());
      }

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

async fn read_lines(
  mut out: impl AsyncRead + Unpin,
  lines: &mpsc::Sender<String>,
  began: Option<oneshot::Sender<()>>,
) {
  let mut buffer = vec![0; 16 * 1024];
  let mut split = Lines {
    rest: vec![],
    began,
  };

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

/// The road a run's beats take to its script.
enum Beats {
  /// Its standard input, after the script.
  Input(Duration),
  /// The socket here that its login forwards to the script's port, connected once the script runs.
  Channel(PathBuf, Duration),
}

/// The script handed to a process on its standard input and, where the beats take that road, an empty line
/// after it every beat. It never ends by itself, and the input closes once it is dropped.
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

/// An empty line every beat through the socket at `door`, from the moment the script runs until the far end
/// lets go of it. A channel lost is not made again, since its script ends itself. It never ends by itself.
async fn beat_through(door: PathBuf, began: oneshot::Receiver<()>, beat: Duration) {
  if began.await.is_ok()
    && let Ok(mut door) = UnixStream::connect(door).await
  {
    let mut nothing = [0; 1];

    while door.write_all(b"\n").await.is_ok() {
      // The script says nothing back, so a read that ends is the channel closing.
      if tokio::time::timeout(beat, door.read(&mut nothing)).await.is_ok() {
        break;
      }
    }
  }

  std::future::pending().await
}

/// A process held open with its script on its standard input where it takes one, and its beats where it has
/// any, its lines handed on, killed once the run is stopped; its exit code and what it said on its standard
/// error that can be read.
async fn stream_process(
  program: &str,
  args: &[String],
  script: Option<&str>,
  beats: Option<Beats>,
  lines: &mpsc::Sender<String>,
  stop: &CancellationToken,
) -> Result<(Option<i32>, String), String> {
  let (input_beat, channel) = match beats {
    Some(Beats::Input(beat)) => (Some(beat), None),
    Some(Beats::Channel(door, beat)) => (None, Some((door, beat))),
    None => (None, None),
  };
  let fed = script.is_some() || input_beat.is_some();
  let mut child = Command::new(program)
    .args(args)
    .stdin(if fed { Stdio::piped() } else { Stdio::null() })
    .stdout(Stdio::piped())
    .stderr(Stdio::piped())
    .kill_on_drop(true)
    .spawn()
    .map_err(|why| format!("{program} could not be started: {why}"))?;
  // Parts of this future, never tasks of their own: a child of the killed process may still hold the input,
  // and would be sent beats for good.
  let feed = feed(child.stdin.take(), script, input_beat);
  let (began, running) = oneshot::channel();
  let beats = async {
    match channel {
      Some((door, beat)) => beat_through(door, running, beat).await,
      None => std::future::pending().await,
    }
  };

  let said = child.stderr.take().map(|mut stderr| {
    tokio::spawn(async move {
      let mut said = Vec::new();
      let _ = stderr.read_to_end(&mut said).await;
      readable(&String::from_utf8_lossy(&said))
    })
  });
  let out = child.stdout.take();
  let read = async {
    if let Some(out) = out {
      read_lines(out, lines, Some(began)).await;
    }
  };

  tokio::select! {
    () = read => {}
    () = feed => {}
    () = beats => {}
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

/// The lines of a standard error a person can read: without the XML Windows PowerShell writes its records as,
/// and without lines in another character set than UTF-8.
pub(crate) fn readable(said: &str) -> String {
  said
    .lines()
    .filter(|line| {
      let line = line.trim_start();

      !line.starts_with("#< CLIXML") && !line.starts_with("<Objs") && !line.contains('\u{fffd}')
    })
    .collect::<Vec<_>>()
    .join("\n")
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

fn ended(code: Option<i32>, failure: impl FnOnce() -> String) -> StreamEnd {
  StreamEnd {
    ok: code == Some(0),
    failure: if code == Some(0) { String::new() } else { failure() },
  }
}

fn not_run(why: String) -> StreamEnd {
  StreamEnd {
    ok: false,
    failure: why,
  }
}

/// A script in the road's own language held open on a machine over its own road, each line it prints
/// handed on as it comes, until it ends or `stop` stops it. A local shell and an ssh login are sent a beat
/// every `beat`, where one is given; a hub's exec takes none.
pub async fn stream(
  source: &Source,
  script: &str,
  lines: mpsc::Sender<String>,
  stop: CancellationToken,
  beat: Option<Duration>,
) -> StreamEnd {
  match source {
    Source::Local => {
      let script = shell_input(script, beat);
      let beats = beat.map(Beats::Input);

      match stream_process("sh", &["-s".into()], Some(&script), beats, &lines, &stop).await {
        Ok((code, said)) => ended(code, || {
          last_line(&said).unwrap_or_else(|| format!("the script ended with {}", shown(code)))
        }),
        Err(why) => not_run(why),
      }
    }
    Source::Ssh { target, powershell } => {
      stream_ssh(&Machine::local(), target, *powershell, script, &lines, &stop, beat).await
    }
    Source::Hub {
      hub,
      agent,
      powershell,
    } => stream_through(&HubExec::new(hub.clone(), agent.clone(), *powershell), script, lines, stop).await,
  }
}

/// The forward that carries a Windows run's beats: a socket here, in a folder of the run's own, to a port
/// there.
struct Forward {
  folder: tempfile::TempDir,
  port: u16,
}

impl Forward {
  fn new() -> Result<Self, String> {
    let why = |why: &dyn std::fmt::Display| format!("the channel for the run's beats was not made: {why}");
    let drawn = getrandom::u32().map_err(|error| why(&error))?;
    let port = BEAT_PORTS.start + drawn % (BEAT_PORTS.end - BEAT_PORTS.start);

    Ok(Self {
      folder: tempfile::tempdir().map_err(|error| why(&error))?,
      port: port as u16,
    })
  }

  fn door(&self) -> PathBuf {
    self.folder.path().join("beats")
  }

  fn args(&self) -> [String; 2] {
    ["-L".into(), format!("{}:127.0.0.1:{}", self.door().display(), self.port)]
  }
}

/// A script held open over an ssh login `machine` makes to `target`, as [`stream`] holds one.
pub async fn stream_ssh(
  machine: &Machine,
  target: &SshTarget,
  powershell: bool,
  script: &str,
  lines: &mpsc::Sender<String>,
  stop: &CancellationToken,
  beat: Option<Duration>,
) -> StreamEnd {
  let forward = match beat.filter(|_| powershell).map(|beat| Forward::new().map(|forward| (forward, beat)))
  {
    Some(Ok(forward)) => Some(forward),
    Some(Err(why)) => return not_run(why),
    None => None,
  };
  let (command, stdin, beats) = if powershell {
    let port = forward.as_ref().map(|(forward, _)| forward.port);
    let beats = forward.as_ref().map(|(forward, beat)| Beats::Channel(forward.door(), *beat));

    (powershell_command(script, port), None, beats)
  } else {
    ("sh -s".to_owned(), Some(shell_input(script, beat)), beat.map(Beats::Input))
  };
  let login = match login_args(machine, &SSH.batch, target, Some(&command)) {
    Ok(login) => login,
    Err(why) => return not_run(why),
  };
  let args: Vec<String> = forward.iter().flat_map(|(forward, _)| forward.args()).chain(login).collect();
  let program = machine.ssh.to_string_lossy();

  match stream_process(&program, &args, stdin.as_deref(), beats, lines, stop).await {
    Ok((code, said)) => {
      let met = read_run(&SshRun {
        code,
        stderr: said.clone(),
      });

      ended(code, || {
        met
          .detail
          .or_else(|| last_line(&said))
          .unwrap_or_else(|| format!("ssh ended with {}", shown(code)))
      })
    }
    Err(why) => not_run(why),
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
  let mut split = Lines {
    rest: vec![],
    began: None,
  };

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
