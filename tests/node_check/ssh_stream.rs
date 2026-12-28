//! One request and one answer over an ssh login: the handed command run by `pwsh` against a relay or an engine's
//! pipe stood in for, and what a login that fails before or after the request is on its way answers.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use node_check::Machine;
use node_check::hub_stream::Unanswered;
use node_check::ssh_stream::ask;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpStream, UnixListener, UnixStream};
use tokio::task::JoinHandle;

use crate::support::ssh::{PATIENCE, ssh_doing, windows_node};

/// An ssh that runs the command handed to it with `pwsh`, `dir` standing for the PC's local application data,
/// and notes the arguments it was given.
fn pc(dir: &Path) -> Machine {
  ssh_doing(
    dir,
    &format!(
      "printf '%s\\n' \"$@\" > '{dir}/args'\nfor last; do :; done\nexport XDG_DATA_HOME='{dir}'\n\
       eval \"exec pwsh ${{last#powershell }}\"",
      dir = dir.display()
    ),
  )
}

/// The socket ssh was told to forward, and the port there.
fn forwarded(dir: &Path) -> (PathBuf, String) {
  let args = std::fs::read_to_string(dir.join("args")).unwrap();
  let (socket, port) = args.lines().nth(1).unwrap().split_once(":127.0.0.1:").unwrap();

  (PathBuf::from(socket), port.to_owned())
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

/// Asks a PC whose build holds `relays`, and holds that `started` is the one run.
async fn asked_of_a_build_holding(relays: &[&str], started: &str) {
  let dir = tempfile::tempdir().unwrap();
  let control = dir.path().join("bmo/control");
  let build = control.join("abc");
  let [args, go] = ["relay-args", "go"].map(|file| dir.path().join(file));

  std::fs::create_dir_all(&build).unwrap();
  std::fs::write(control.join("current.txt"), "abc\r\n").unwrap();
  // Says it listens once the test does, and ends once the test's folder is gone.
  let script = format!(
    "#!/bin/sh\nprintf '%s\\n' \"${{0##*/}}\" \"$@\" > '{args}.new' && mv '{args}.new' '{args}'\n\
     while [ -d '{dir}' ] && [ ! -e '{go}' ]; do sleep 0.05; done\necho @@ready\n\
     while [ -d '{dir}' ]; do sleep 0.1; done\n",
    args = args.display(),
    go = go.display(),
    dir = dir.path().display()
  );

  for relay in relays.iter().map(|name| build.join(name)) {
    std::fs::write(&relay, &script).unwrap();
    std::fs::set_permissions(&relay, std::fs::Permissions::from_mode(0o755)).unwrap();
  }

  let machine = pc(dir.path());
  let call =
    tokio::spawn(async move { ask(&machine, &windows_node(), r#"{"version":1}"#, PATIENCE).await });
  let handed = appeared(&args).await;
  let (socket, port) = forwarded(dir.path());
  let door = UnixListener::bind(socket).unwrap();

  std::fs::write(&go, "").unwrap();

  let (stream, _) = tokio::time::timeout(PATIENCE, door.accept()).await.expect("connected").unwrap();
  let mut stream = BufReader::new(stream);
  let [mut token, mut request] = [String::new(), String::new()];

  for line in [&mut token, &mut request] {
    tokio::time::timeout(PATIENCE, stream.read_line(line)).await.expect("a line").unwrap();
  }

  assert_eq!(handed.lines().collect::<Vec<_>>(), [started, "--listen", &port, token.trim_end()]);
  assert_eq!(token.trim_end().len(), 32);
  assert_eq!(request, "{\"version\":1}\n");

  stream.write_all(b"{\"ok\":true}\n").await.unwrap();

  let answered = tokio::time::timeout(PATIENCE, call).await.expect("answered").unwrap();

  assert_eq!(answered, Ok(r#"{"ok":true}"#.to_owned()));
}

/// A PC whose engine holds its pipe: the call under way, the engine's end of the pipe and the port the script
/// listens on, reached over `caller` as the login's forwarding would. Windows' own opening of the pipe stands
/// aside for one that opens the engine stood in for, since `pwsh` asks no Windows user and no pipe's owner here.
struct Piped {
  call: JoinHandle<Result<String, Unanswered>>,
  pipe: UnixListener,
  door: UnixStream,
  caller: TcpStream,
  _dir: tempfile::TempDir,
}

async fn piped() -> Piped {
  let dir = tempfile::tempdir().unwrap();
  let [args, go, prelude] = ["args", "go", "prelude.ps1"].map(|file| dir.path().join(file));

  // An alias is found before the script's function of the same name.
  std::fs::write(
    &prelude,
    "function Open-StandIn {\n  $pipe = New-Object IO.Pipes.NamedPipeClientStream('.', 'bmo-control-test', \
     'InOut', 'Asynchronous')\n  $pipe.Connect(5000)\n  $pipe\n}\nSet-Alias Open-Engine Open-StandIn\n",
  )
  .unwrap();

  let machine = ssh_doing(
    dir.path(),
    &format!(
      "printf '%s\\n' \"$@\" > '{args}.new' && mv '{args}.new' '{args}'\nfor last; do :; done\n\
       while [ -d '{dir}' ] && [ ! -e '{go}' ]; do sleep 0.05; done\n\
       export TMPDIR='{dir}' XDG_DATA_HOME='{dir}'\n\
       command=$(printf '%s' \"${{last#powershell }}\" | sed \"s|-Command \\\"|&. '{prelude}'; |\")\n\
       eval \"exec pwsh $command\"",
      args = args.display(),
      go = go.display(),
      prelude = prelude.display(),
      dir = dir.path().display()
    ),
  );
  // Where .NET looks for a named pipe on this system.
  let pipe = UnixListener::bind(dir.path().join("CoreFxPipe_bmo-control-test")).unwrap();
  let call =
    tokio::spawn(async move { ask(&machine, &windows_node(), r#"{"version":1}"#, PATIENCE).await });

  appeared(&args).await;

  let (socket, port) = forwarded(dir.path());
  let door = UnixListener::bind(socket).unwrap();

  std::fs::write(&go, "").unwrap();

  let (door, _) = tokio::time::timeout(PATIENCE, door.accept()).await.expect("connected").unwrap();
  let caller = TcpStream::connect(("127.0.0.1", port.parse().unwrap())).await.unwrap();

  Piped {
    call,
    pipe,
    door,
    caller,
    _dir: dir,
  }
}

async fn line(from: &mut (impl AsyncBufReadExt + Unpin)) -> String {
  let mut line = String::new();

  tokio::time::timeout(PATIENCE, from.read_line(&mut line))
    .await
    .expect("a line or the end")
    .unwrap();

  line
}

#[tokio::test]
async fn an_engine_that_is_up_answers_through_its_pipe_with_no_relay_and_is_let_go_with_its_caller() {
  let Piped {
    call,
    pipe,
    mut door,
    mut caller,
    _dir,
  } = piped().await;
  let carried =
    tokio::spawn(async move { tokio::io::copy_bidirectional(&mut door, &mut caller).await.map(drop) });
  let (engine, _) = tokio::time::timeout(PATIENCE, pipe.accept()).await.expect("opened").unwrap();
  let mut engine = BufReader::new(engine);

  assert_eq!(line(&mut engine).await, "{\"version\":1}\n");

  engine.write_all(b"{\"ok\":true}\n").await.unwrap();

  let answered = tokio::time::timeout(PATIENCE, call).await.expect("answered").unwrap();

  assert_eq!(answered, Ok(r#"{"ok":true}"#.to_owned()));
  // The caller has left, so the pipe closes and the engine hears it.
  assert_eq!(line(&mut engine).await, "");
  carried.await.unwrap().unwrap();
}

#[tokio::test]
async fn a_token_that_is_not_the_call_s_sends_the_engine_nothing() {
  let Piped {
    call,
    pipe,
    door,
    mut caller,
    _dir,
  } = piped().await;
  let mut door = BufReader::new(door);
  let token = line(&mut door).await;
  let request = line(&mut door).await;
  let wrong = format!("{}\n{request}", "0".repeat(token.trim_end().len()));

  caller.write_all(wrong.as_bytes()).await.unwrap();

  let (engine, _) = tokio::time::timeout(PATIENCE, pipe.accept()).await.expect("opened").unwrap();

  assert_eq!(line(&mut BufReader::new(engine)).await, "");

  drop((door, caller));

  let answered = tokio::time::timeout(PATIENCE, call).await.expect("answered").unwrap();

  assert!(matches!(answered, Err(Unanswered::Ended(_))), "{answered:?}");
}

#[tokio::test]
async fn the_relay_current_txt_names_is_started_and_the_request_follows_its_token() {
  asked_of_a_build_holding(
    &["BMO-PC-Control-Link.exe", "BMO-Specter-Link.exe"],
    "BMO-Specter-Link.exe",
  )
  .await;
}

#[tokio::test]
async fn a_build_with_the_relay_under_its_old_name_alone_has_that_one_started() {
  asked_of_a_build_holding(&["BMO-PC-Control-Link.exe"], "BMO-PC-Control-Link.exe").await;
}

#[tokio::test]
async fn a_pc_without_the_relay_answers_engine_absent() {
  let dir = tempfile::tempdir().unwrap();
  let answered = ask(&pc(dir.path()), &windows_node(), "{}", PATIENCE).await.unwrap();
  let answered: Value = serde_json::from_str(&answered).unwrap();

  assert_eq!((&answered["ok"], &answered["code"]), (&json!(false), &json!("engine-absent")));
}

#[tokio::test]
async fn a_login_that_fails_sends_nothing_and_says_ssh_s_reason() {
  let dir = tempfile::tempdir().unwrap();
  let machine = ssh_doing(dir.path(), "echo 'u@h: Permission denied (publickey).' >&2\nexit 255");

  assert_eq!(
    ask(&machine, &windows_node(), "{}", PATIENCE).await,
    Err(Unanswered::Unreached("u@h: Permission denied (publickey).".into()))
  );
}

#[tokio::test]
async fn a_channel_that_closes_once_the_request_is_on_its_way_has_ended() {
  let dir = tempfile::tempdir().unwrap();
  let go = dir.path().join("go");
  let args = dir.path().join("args");
  let machine = ssh_doing(
    dir.path(),
    &format!(
      "printf '%s\\n' \"$@\" > '{args}.new' && mv '{args}.new' '{args}'\n\
       while [ -d '{dir}' ] && [ ! -e '{go}' ]; do sleep 0.05; done\necho @@ready\n\
       while [ -d '{dir}' ]; do sleep 0.1; done",
      args = args.display(),
      go = go.display(),
      dir = dir.path().display()
    ),
  );
  let call = tokio::spawn(async move { ask(&machine, &windows_node(), "{}", PATIENCE).await });

  appeared(&args).await;

  let door = UnixListener::bind(forwarded(dir.path()).0).unwrap();

  std::fs::write(&go, "").unwrap();

  let (stream, _) = tokio::time::timeout(PATIENCE, door.accept()).await.expect("connected").unwrap();
  let mut stream = BufReader::new(stream);
  let mut line = String::new();

  for _ in 0..2 {
    tokio::time::timeout(PATIENCE, stream.read_line(&mut line))
      .await
      .expect("a line")
      .unwrap();
  }

  drop(stream);

  let answered = tokio::time::timeout(PATIENCE, call).await.expect("answered").unwrap();

  assert!(matches!(answered, Err(Unanswered::Ended(_))), "{answered:?}");
}
