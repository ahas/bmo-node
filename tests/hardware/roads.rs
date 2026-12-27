//! A machine's own road: a local run hands on each line and says how it ended, and a run stopped is ended
//! at once. A run with a beat hands its script the beats, and ends with its script while they go on. A
//! Windows node's run is sent them over the channel its ssh login forwards, and a failed one says why in
//! words that can be read.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use hardware::roads::{Source, StreamEnd, stream, stream_ssh};
use node_check::Machine;
use node_check::rows::SshTarget;
use tokio::io::AsyncReadExt;
use tokio::net::UnixListener;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

#[tokio::test]
async fn a_local_run_hands_on_each_line_and_says_how_it_ended() {
  let (lines, mut read) = mpsc::channel(16);
  let end = stream(
    &Source::Local,
    "printf 'one\\r\\ntwo\\nthree'; echo gone >&2; exit 3",
    lines,
    CancellationToken::new(),
    None,
  )
  .await;
  let mut got = Vec::new();

  while let Ok(line) = read.try_recv() {
    got.push(line);
  }

  assert_eq!(got, ["one", "two", "three"]);
  assert_eq!(
    end,
    StreamEnd {
      ok: false,
      failure: "gone".into()
    }
  );
}

#[tokio::test]
async fn a_run_stopped_is_ended_at_once() {
  let (lines, _read) = mpsc::channel(16);
  let stop = CancellationToken::new();

  stop.cancel();

  let end = stream(&Source::Local, "exec sleep 600", lines, stop, None).await;

  assert!(!end.ok);
}

// `head` stands for a child reading the run's input: it takes a beat, never the script's own text.
#[tokio::test]
async fn a_script_reads_the_beats_and_its_run_ends_with_it_while_they_go_on() {
  let (lines, mut read) = mpsc::channel(16);
  let end = tokio::time::timeout(
    Duration::from_secs(30),
    stream(
      &Source::Local,
      "head -n 1\necho after",
      lines,
      CancellationToken::new(),
      Some(Duration::from_millis(20)),
    ),
  )
  .await
  .expect("the run ends with its script");
  let mut got = Vec::new();

  while let Ok(line) = read.try_recv() {
    got.push(line);
  }

  assert!(end.ok, "{end:?}");
  assert_eq!(got, ["", "after"]);
}

/// How long a stand-in is waited for.
const PATIENCE: Duration = Duration::from_secs(30);

/// A machine whose ssh is a shell script doing `body`.
fn ssh_doing(dir: &Path, body: &str) -> Machine {
  let ssh = dir.join("ssh");

  std::fs::write(&ssh, format!("#!/bin/sh\n{body}\n")).unwrap();
  std::fs::set_permissions(&ssh, std::fs::Permissions::from_mode(0o755)).unwrap();

  Machine::new(ssh, dir)
}

fn windows_node() -> SshTarget {
  SshTarget {
    host: "h".into(),
    port: 22,
    user: "u".into(),
    key_path: None,
  }
}

#[tokio::test]
async fn a_windows_run_s_beats_go_through_the_forward_once_the_script_runs_and_stop_with_it() {
  let dir = tempfile::tempdir().unwrap();
  let [args, go] = ["args", "go"].map(|file| dir.path().join(file));
  // `cat` ends only where the run's input is closed.
  let machine = ssh_doing(
    dir.path(),
    &format!(
      "cat >/dev/null\nprintf '%s\\n' \"$@\" > '{args}.new' && mv '{args}.new' '{args}'\n\
       n=0; while [ ! -e '{go}' ] && [ $n -lt 600 ]; do sleep 0.05; n=$((n+1)); done\n\
       echo @@windows\nexec sleep 600",
      args = args.display(),
      go = go.display()
    ),
  );
  let (lines, _read) = mpsc::channel(16);
  let stop = CancellationToken::new();
  let stopped = stop.clone();
  let run = tokio::spawn(async move {
    stream_ssh(
      &machine,
      &windows_node(),
      true,
      "run",
      &lines,
      &stopped,
      Some(Duration::from_millis(20)),
    )
    .await
  });
  let handed = tokio::time::timeout(PATIENCE, async {
    loop {
      if let Ok(handed) = std::fs::read_to_string(&args) {
        return handed;
      }

      tokio::time::sleep(Duration::from_millis(10)).await;
    }
  })
  .await
  .expect("ssh is started");
  let handed: Vec<&str> = handed.lines().collect();

  assert_eq!(handed[0], "-L");

  let (socket, port) = handed[1].split_once(":127.0.0.1:").unwrap();
  let socket = PathBuf::from(socket);

  assert!((20_000..45_000).contains(&port.parse::<u32>().unwrap()), "{port}");
  assert!(handed.last().unwrap().ends_with(&format!(" {port}\"")));

  let door = UnixListener::bind(&socket).unwrap();

  assert!(tokio::time::timeout(Duration::from_millis(100), door.accept()).await.is_err());
  std::fs::write(&go, "").unwrap();

  let (mut beats, _) = tokio::time::timeout(PATIENCE, door.accept()).await.expect("connected").unwrap();
  let mut got = [0; 3];

  tokio::time::timeout(PATIENCE, beats.read_exact(&mut got))
    .await
    .expect("beats")
    .unwrap();
  assert_eq!(&got, b"\n\n\n");

  stop.cancel();

  let mut rest = Vec::new();

  tokio::time::timeout(PATIENCE, beats.read_to_end(&mut rest))
    .await
    .expect("the channel closes")
    .unwrap();
  tokio::time::timeout(PATIENCE, run).await.expect("the run ends").unwrap();
  assert!(!socket.parent().unwrap().exists());
}

// A Korean Windows writes some of its words in code page 949, spelt here byte by byte.
#[tokio::test]
async fn a_failed_run_says_why_though_bytes_of_another_character_set_stand_beside_it() {
  const CP949: &str = "printf '\\276\\313 \\274\\366 \\276\\370\\275\\300\\264\\317\\264\\331\\n' >&2";

  for (body, failure) in [
    (format!("{CP949}\necho 'the probe said why' >&2\n{CP949}\nexit 1"), "the probe said why"),
    (format!("{CP949}\nexit 1"), "ssh ended with 1"),
  ] {
    let dir = tempfile::tempdir().unwrap();
    let machine = ssh_doing(dir.path(), &body);
    let (lines, _read) = mpsc::channel(16);
    let end =
      stream_ssh(&machine, &windows_node(), true, "run", &lines, &CancellationToken::new(), None).await;

    assert_eq!(
      end,
      StreamEnd {
        ok: false,
        failure: failure.into()
      }
    );
  }
}
