//! A run and a file transfer on the node that is this machine, made here as the service's own user rather than
//! through a hub (docs/api.md, 「Runs」 and 「File transfer」): the command in the user's login shell, its
//! directory and overlay applied, its whole tree in a process group of its own, and the last of each stream
//! kept as a hub's agent keeps it; a file written at a temporary path beside its own and moved into place once
//! its bytes match the declared count and checksum.

use std::collections::BTreeMap;
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{ExitStatus, Stdio};
use std::time::Duration;

use bmo_node_client::runs::Run;
use futures_util::{Stream, StreamExt};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};

/// The last bytes of each stream a run answers with, as a hub's agent keeps them.
const KEPT_BYTES: usize = 64 * 1024;

/// How long a run here may take before its tree is ended, as long as a hub holds one to.
pub const RUN_CEILING: Duration = Duration::from_secs(600);

/// How long a run's tree is given to leave on the polite signal before it is forced.
const LEAVE_GRACE: Duration = Duration::from_secs(5);

/// The login this machine's node is reached by is the service's own user: a run there is made here only then, so
/// it never runs as another user than the node names.
pub fn runs_as(login: Option<&str>) -> bool {
  let own = std::env::var("USER").ok().filter(|user| !user.is_empty());

  matches!((login, own.as_deref()), (Some(login), Some(own)) if login == own)
}

/// One command run here in the user's login shell, answered as a hub answers a run; refused for a shell this
/// machine does not take a command in.
pub async fn run(
  node: &str,
  shell: &str,
  command: &str,
  cwd: Option<&str>,
  env: &BTreeMap<String, String>,
) -> Result<Run, String> {
  if shell != "linux" {
    return Err(format!(
      "{node} is this machine, which takes a command in its Linux shell alone, not {shell}"
    ));
  }

  let mut launch = tokio::process::Command::new("bash");

  launch
    .arg("-lc")
    .arg(command)
    .envs(env)
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped())
    .process_group(0)
    .kill_on_drop(true);

  if let Some(cwd) = cwd.filter(|cwd| !cwd.is_empty()) {
    launch.current_dir(cwd);
  }

  let mut child = launch.spawn().map_err(|why| format!("the command could not start here: {why}"))?;
  let group = child.id();
  let stdout = tokio::spawn(tail(child.stdout.take()));
  let stderr = tokio::spawn(tail(child.stderr.take()));
  let status = match tokio::time::timeout(RUN_CEILING, child.wait()).await {
    Ok(status) => status.map_err(|why| format!("the command's end could not be read here: {why}"))?,
    Err(_) => end_tree(&mut child, group).await,
  };
  let (stdout, stdout_cut) = stdout.await.unwrap_or_default();
  let (stderr, stderr_cut) = stderr.await.unwrap_or_default();

  Ok(Run {
    node: node.to_owned(),
    shell: shell.to_owned(),
    exit_code: status.code().map(i64::from),
    signal: status.signal().map(signal_name),
    stdout,
    stderr,
    stdout_cut,
    stderr_cut,
  })
}

// A tree past the ceiling ended: the group's terminate signal, then its kill once the grace has passed.
async fn end_tree(child: &mut tokio::process::Child, group: Option<u32>) -> ExitStatus {
  signal_group(group, libc::SIGTERM);

  if let Ok(Ok(status)) = tokio::time::timeout(LEAVE_GRACE, child.wait()).await {
    return status;
  }

  signal_group(group, libc::SIGKILL);
  child.wait().await.unwrap_or_else(|_| ExitStatus::from_raw(libc::SIGKILL))
}

fn signal_group(group: Option<u32>, signal: libc::c_int) {
  let Some(group) = group.and_then(|group| libc::pid_t::try_from(group).ok()) else {
    return;
  };

  // SAFETY: kill only sends a signal; a group already gone answers ESRCH, which changes nothing.
  unsafe {
    libc::kill(-group, signal);
  }
}

// A stream read to its end, its last bytes kept as text, and whether more came than they hold.
async fn tail(pipe: Option<impl AsyncRead + Unpin>) -> (String, bool) {
  let Some(mut pipe) = pipe else { return (String::new(), false) };
  let mut kept: Vec<u8> = Vec::new();
  let mut cut = false;
  let mut buffer = vec![0u8; 16 * 1024];

  while let Ok(read) = pipe.read(&mut buffer).await {
    if read == 0 {
      break;
    }

    kept.extend_from_slice(&buffer[..read]);

    if kept.len() > KEPT_BYTES {
      kept.drain(..kept.len() - KEPT_BYTES);
      cut = true;
    }
  }

  (String::from_utf8_lossy(&kept).into_owned(), cut)
}

/// A signal's conventional name, as a hub's agent says it.
fn signal_name(signal: i32) -> String {
  match signal {
    libc::SIGHUP => "SIGHUP".to_owned(),
    libc::SIGINT => "SIGINT".to_owned(),
    libc::SIGKILL => "SIGKILL".to_owned(),
    libc::SIGTERM => "SIGTERM".to_owned(),
    libc::SIGSEGV => "SIGSEGV".to_owned(),
    libc::SIGABRT => "SIGABRT".to_owned(),
    libc::SIGPIPE => "SIGPIPE".to_owned(),
    other => format!("signal {other}"),
  }
}

/// Where a transfer here failed, in the three ways a hub's transfer fails.
#[derive(Debug)]
pub enum Failed {
  /// A path this machine will not take: no folder there, or a place it may not write or read.
  BadPath(String),
  /// Nothing standing at the path a download named.
  NoFile(String),
  /// The bytes did not verify, or the write broke.
  Broke(String),
}

/// An upload's bytes written beside `path` and moved into place once they match `total` and `checksum`.
pub async fn upload<S, E>(path: &str, total: u64, checksum: &str, mut bytes: S) -> Result<(), Failed>
where
  S: Stream<Item = Result<axum::body::Bytes, E>> + Unpin,
  E: std::fmt::Display,
{
  let target = whole_path(path)?;
  let folder = target.parent().ok_or_else(|| Failed::BadPath("it names no folder".to_owned()))?;

  if !folder.is_dir() {
    return Err(Failed::BadPath(format!("no folder stands at {}", folder.display())));
  }

  let temporary = folder.join(format!(
    ".{}.part-{}",
    target.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default(),
    std::process::id()
  ));
  let written = write_checked(&temporary, total, checksum, &mut bytes).await;

  if let Err(why) = written {
    let _ = tokio::fs::remove_file(&temporary).await;

    return Err(why);
  }

  tokio::fs::rename(&temporary, &target).await.map_err(|why| {
    let _ = std::fs::remove_file(&temporary);

    Failed::BadPath(format!("it could not be put in place: {why}"))
  })
}

async fn write_checked<S, E>(
  temporary: &Path,
  total: u64,
  checksum: &str,
  bytes: &mut S,
) -> Result<(), Failed>
where
  S: Stream<Item = Result<axum::body::Bytes, E>> + Unpin,
  E: std::fmt::Display,
{
  let mut file = tokio::fs::File::create(temporary)
    .await
    .map_err(|why| Failed::BadPath(format!("it may not be written: {why}")))?;
  let mut hasher = Sha256::new();
  let mut count: u64 = 0;

  while let Some(chunk) = bytes.next().await {
    let chunk = chunk.map_err(|why| Failed::Broke(format!("the body broke off: {why}")))?;

    count += chunk.len() as u64;
    hasher.update(&chunk);
    file
      .write_all(&chunk)
      .await
      .map_err(|why| Failed::Broke(format!("the write broke: {why}")))?;
  }

  file.flush().await.map_err(|why| Failed::Broke(format!("the write broke: {why}")))?;

  let made = format!("{:x}", hasher.finalize());

  if count != total || !made.eq_ignore_ascii_case(checksum) {
    return Err(Failed::Broke(format!(
      "the bytes did not verify: {count} of {total} declared, checksum {made}"
    )));
  }

  Ok(())
}

/// A file's bytes read here whole, with their count.
pub async fn download(path: &str) -> Result<(u64, Vec<u8>), Failed> {
  let target = whole_path(path)?;

  match tokio::fs::read(&target).await {
    Ok(bytes) => Ok((bytes.len() as u64, bytes)),
    Err(why) if why.kind() == std::io::ErrorKind::NotFound => Err(Failed::NoFile(why.to_string())),
    Err(why) => Err(Failed::BadPath(format!("it may not be read: {why}"))),
  }
}

// A transfer names a whole path, as a hub's agent takes one.
fn whole_path(path: &str) -> Result<PathBuf, Failed> {
  let target = PathBuf::from(path);

  if target.is_absolute() {
    Ok(target)
  } else {
    Err(Failed::BadPath("it is not a whole path".to_owned()))
  }
}
