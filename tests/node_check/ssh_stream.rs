//! The login kept to a PC: the handed command run by `pwsh` against a relay stood in for, and the numbered requests
//! carried over it, with a relay the test plays.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use node_check::Machine;
use node_check::held::Held;
use node_check::hub_stream::Unanswered;
use node_check::talk::Talk;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpStream, UnixListener, UnixStream};
use tokio::task::JoinHandle;

use crate::support::ssh::{KeptPc, PATIENCE, ssh_doing, windows_node};

type Call = JoinHandle<Result<String, Unanswered>>;

fn asking(held: &Arc<Held>, machine: &Machine, request: &str, wait: Duration) -> Call {
  let (held, machine, request) = (held.clone(), machine.clone(), request.to_owned());

  tokio::spawn(async move { held.ask(&machine, &windows_node(), &request, wait).await })
}

async fn answered(call: Call) -> Result<String, Unanswered> {
  tokio::time::timeout(PATIENCE, call).await.expect("answered").unwrap()
}

async fn heard(talk: &mut Talk) -> Result<String, Unanswered> {
  tokio::time::timeout(PATIENCE, talk.hear()).await.expect("a line")
}

async fn appeared(path: &Path) -> String {
  tokio::time::timeout(PATIENCE, async {
    loop {
      if let Ok(text) = std::fs::read_to_string(path) {
        return text;
      }

      tokio::time::sleep(Duration::from_millis(10)).await;
    }
  })
  .await
  .expect("the file appears")
}

/// A PC run by `pwsh`, `dir` standing for its local application data, whose relay answers each numbered request
/// and notes what it is started with, what it hears and that its input ended.
struct Scripted {
  held: Arc<Held>,
  call: Call,
  /// What the login forwards, this side of it, and the port there.
  door: UnixStream,
  caller: TcpStream,
  dir: tempfile::TempDir,
}

async fn scripted() -> Scripted {
  let dir = tempfile::tempdir().unwrap();
  let at = dir.path().display().to_string();
  let [args, go] = ["args", "go"].map(|file| dir.path().join(file));
  let build = dir.path().join("bmo/control/abc");
  let relay = build.join("BMO-Specter-Link.exe");

  std::fs::create_dir_all(&build).unwrap();
  std::fs::write(dir.path().join("bmo/control/current.txt"), "abc\r\n").unwrap();
  std::fs::write(
    &relay,
    format!(
      "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{at}/started'\necho @@ready\n\
       while IFS= read -r line; do\n  printf '%s\\n' \"$line\" >> '{at}/heard'\n  \
       printf '%s {{\"ok\":true}}\\n' \"${{line%% *}}\"\ndone\necho > '{at}/ended'\n"
    ),
  )
  .unwrap();
  std::fs::set_permissions(&relay, std::fs::Permissions::from_mode(0o755)).unwrap();

  let machine = ssh_doing(
    dir.path(),
    &format!(
      "printf '%s\\n' \"$2\" > '{at}/args.new' && mv '{at}/args.new' '{at}/args'\nfor last; do :; done\n\
       while [ -d '{at}' ] && [ ! -e '{at}/go' ]; do sleep 0.05; done\nexport XDG_DATA_HOME='{at}'\n\
       eval \"exec pwsh ${{last#powershell }}\""
    ),
  );
  let held = Arc::new(Held::default());
  let call = asking(&held, &machine, r#"{"version":1}"#, PATIENCE);
  let forward = appeared(&args).await;
  let (socket, port) = forward.trim_end().split_once(":127.0.0.1:").unwrap();
  let door = UnixListener::bind(PathBuf::from(socket)).unwrap();

  std::fs::write(&go, "").unwrap();

  let (door, _) = tokio::time::timeout(PATIENCE, door.accept()).await.expect("connected").unwrap();
  let caller = TcpStream::connect(("127.0.0.1", port.parse().unwrap())).await.unwrap();

  Scripted {
    held,
    call,
    door,
    caller,
    dir,
  }
}

#[tokio::test]
async fn the_script_carries_the_socket_and_the_relay_both_ways_and_ends_the_relay_with_the_connection() {
  let Scripted {
    held,
    call,
    mut door,
    mut caller,
    dir,
  } = scripted().await;
  let carried = tokio::spawn(async move { tokio::io::copy_bidirectional(&mut door, &mut caller).await });

  assert_eq!(answered(call).await, Ok(r#"{"ok":true}"#.to_owned()));
  assert_eq!(std::fs::read_to_string(dir.path().join("started")).unwrap(), "--serve\n");
  assert_eq!(std::fs::read_to_string(dir.path().join("heard")).unwrap(), "0 {\"version\":1}\n");

  drop(held);
  appeared(&dir.path().join("ended")).await;
  carried.abort();
}

#[tokio::test]
async fn a_token_that_is_not_the_login_s_starts_no_relay() {
  let Scripted {
    held: _held,
    call,
    door,
    mut caller,
    dir,
  } = scripted().await;
  let mut door = BufReader::new(door);
  let mut token = String::new();

  tokio::time::timeout(PATIENCE, door.read_line(&mut token))
    .await
    .expect("a line")
    .unwrap();
  caller
    .write_all(format!("{}\n", "0".repeat(token.trim_end().len())).as_bytes())
    .await
    .unwrap();

  let mut said = String::new();
  let read = tokio::time::timeout(PATIENCE, BufReader::new(caller).read_line(&mut said))
    .await
    .expect("the script lets go")
    .unwrap_or(0);

  assert_eq!(read, 0, "{said}");
  assert!(!dir.path().join("started").exists());
  call.abort();
}

#[tokio::test]
async fn requests_share_one_login_and_each_gets_the_answer_of_its_number() {
  let dir = tempfile::tempdir().unwrap();
  let (mut pc, machine) = KeptPc::new(dir.path());
  let held = Arc::new(Held::default());
  let first = asking(&held, &machine, "first", PATIENCE);
  let second = asking(&held, &machine, "second", PATIENCE);
  let mut login = pc.login().await;

  login.ready().await;

  let mut heard = [login.heard().await, login.heard().await];

  heard.sort_by(|one, other| one.1.cmp(&other.1));
  login.answer(heard[1].0, "to-second").await;
  login.answer(heard[0].0, "to-first").await;

  assert_eq!(answered(first).await, Ok("to-first".to_owned()));
  assert_eq!(answered(second).await, Ok("to-second".to_owned()));
  assert_eq!(pc.started(), 1);
}

#[tokio::test]
async fn a_request_cut_off_once_sent_has_ended_and_only_the_next_one_logs_in_anew() {
  let dir = tempfile::tempdir().unwrap();
  let (mut pc, machine) = KeptPc::new(dir.path());
  let held = Arc::new(Held::default());
  let cut = asking(&held, &machine, "cut", PATIENCE);
  let mut login = pc.login().await;

  login.ready().await;
  login.heard().await;
  drop(login);

  assert!(matches!(answered(cut).await, Err(Unanswered::Ended(_))));
  assert_eq!(pc.started(), 1);

  let next = asking(&held, &machine, "next", PATIENCE);
  let mut login = pc.login().await;

  login.ready().await;

  let (number, request) = login.heard().await;

  assert_eq!(request.as_deref(), Some("next"));
  login.answer(number, "done").await;
  assert_eq!(answered(next).await, Ok("done".to_owned()));
}

#[tokio::test]
async fn a_kept_call_s_lines_go_both_ways_beside_other_calls_and_dropping_it_sends_its_number_alone() {
  let dir = tempfile::tempdir().unwrap();
  let (mut pc, machine) = KeptPc::new(dir.path());
  let held = Arc::new(Held::default());
  let opening = {
    let (held, machine) = (held.clone(), machine.clone());

    tokio::spawn(async move { held.open(&machine, &windows_node(), "watch").await })
  };
  let mut login = pc.login().await;

  login.ready().await;

  let (number, request) = login.heard().await;
  let mut talk = opening.await.unwrap().unwrap();

  assert_eq!(request.as_deref(), Some("watch"));

  let lines = [r#"{"live":"frame","n":1}"#, r#"{"live":"frame","n":2}"#];

  for line in lines {
    login.answer(number, line).await;
  }

  let other = asking(&held, &machine, "other", PATIENCE);
  let (asked, _) = login.heard().await;

  login.answer(asked, "done").await;
  assert_eq!(answered(other).await, Ok("done".to_owned()));

  for line in lines {
    assert_eq!(heard(&mut talk).await, Ok(line.to_owned()));
  }

  talk.say("seen".to_owned());
  assert_eq!(login.heard().await, (number, Some("seen".to_owned())));
  drop(talk);
  assert_eq!(login.heard().await, (number, None));
  assert_eq!(pc.started(), 1);
}

#[tokio::test]
async fn an_answer_that_wants_another_engine_is_followed_by_a_new_login() {
  let dir = tempfile::tempdir().unwrap();
  let (mut pc, machine) = KeptPc::new(dir.path());
  let held = Arc::new(Held::default());
  let outdated = r#"{"ok":false,"code":"engine-outdated"}"#;
  let first = asking(&held, &machine, "first", PATIENCE);
  let mut login = pc.login().await;

  login.ready().await;

  let (number, _) = login.heard().await;

  login.answer(number, outdated).await;
  assert_eq!(answered(first).await, Ok(outdated.to_owned()));

  let second = asking(&held, &machine, "second", PATIENCE);
  let mut login = pc.login().await;

  login.ready().await;

  let (number, _) = login.heard().await;

  login.answer(number, "done").await;
  assert_eq!(answered(second).await, Ok("done".to_owned()));
}

#[tokio::test]
async fn a_caller_that_stops_waiting_has_its_number_alone_sent() {
  let dir = tempfile::tempdir().unwrap();
  let (mut pc, machine) = KeptPc::new(dir.path());
  let held = Arc::new(Held::default());
  let left = asking(&held, &machine, "left", PATIENCE);
  let mut login = pc.login().await;

  login.ready().await;

  let (number, _) = login.heard().await;

  left.abort();
  assert_eq!(login.heard().await, (number, None));

  // The wait running out stops the request the same way.
  let late = asking(&held, &machine, "late", Duration::from_millis(50));
  let (number, _) = login.heard().await;

  assert!(matches!(answered(late).await, Err(Unanswered::Ended(_))));
  assert_eq!(login.heard().await, (number, None));
  assert_eq!(pc.started(), 1);
}

#[tokio::test]
async fn a_relay_that_ends_without_saying_it_serves_is_an_older_engine() {
  let dir = tempfile::tempdir().unwrap();
  let (mut pc, machine) = KeptPc::new(dir.path());
  let held = Arc::new(Held::default());
  let call = asking(&held, &machine, "{}", PATIENCE);

  drop(pc.login().await);

  let answered: Value = serde_json::from_str(&answered(call).await.unwrap()).unwrap();

  assert_eq!((&answered["code"], &answered["did"]), (&json!("engine-outdated"), &json!(0)));
}

#[tokio::test]
async fn a_pc_without_the_relay_answers_engine_absent() {
  let dir = tempfile::tempdir().unwrap();
  let machine = ssh_doing(
    dir.path(),
    &format!(
      "for last; do :; done\nexport XDG_DATA_HOME='{}'\neval \"exec pwsh ${{last#powershell }}\"",
      dir.path().display()
    ),
  );
  let answered = answered(asking(&Arc::default(), &machine, "{}", PATIENCE)).await.unwrap();
  let answered: Value = serde_json::from_str(&answered).unwrap();

  assert_eq!((&answered["ok"], &answered["code"]), (&json!(false), &json!("engine-absent")));
}

#[tokio::test]
async fn a_login_that_fails_sends_nothing_and_says_ssh_s_reason() {
  let dir = tempfile::tempdir().unwrap();
  let machine = ssh_doing(dir.path(), "echo 'u@h: Permission denied (publickey).' >&2\nexit 255");

  assert_eq!(
    answered(asking(&Arc::default(), &machine, "{}", PATIENCE)).await,
    Err(Unanswered::Unreached("u@h: Permission denied (publickey).".into()))
  );
}
