//! An ssh stood in for by a shell script, a Windows node to log in to with it, and a PC whose relay a test plays.

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::time::Duration;

use node_check::Machine;
use node_check::rows::SshTarget;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};

/// How long a stand-in is waited for.
pub const PATIENCE: Duration = Duration::from_secs(30);

/// A machine whose ssh is a shell script doing `body`.
pub fn ssh_doing(dir: &Path, body: &str) -> Machine {
  let ssh = dir.join("ssh");

  std::fs::write(&ssh, format!("#!/bin/sh\n{body}\n")).unwrap();
  std::fs::set_permissions(&ssh, std::fs::Permissions::from_mode(0o755)).unwrap();

  Machine::new(ssh, dir)
}

pub fn windows_node() -> SshTarget {
  SshTarget {
    host: "h".into(),
    port: 22,
    user: "u".into(),
    key_path: None,
  }
}

/// A PC behind a login kept to it: each login says it listens once its socket stands here, and its relay is played
/// by the test.
pub struct KeptPc {
  dir: std::path::PathBuf,
  logins: usize,
}

/// One login of a `KeptPc`, past its token.
pub struct KeptLogin {
  stream: BufReader<UnixStream>,
}

impl KeptPc {
  /// Stands `dir/ssh` for the PC; the machine that starts it.
  pub fn new(dir: &Path) -> (Self, Machine) {
    let at = dir.display();
    let machine = ssh_doing(
      dir,
      &format!(
        "printf '%s\\n' \"$2\" >> '{at}/forwards'\nsocket=${{2%%:127.0.0.1:*}}\n\
         while [ -d '{at}' ] && [ ! -S \"$socket\" ]; do sleep 0.02; done\necho @@ready\n\
         while [ -d '{at}' ]; do sleep 0.1; done"
      ),
    );

    (
      Self {
        dir: dir.to_owned(),
        logins: 0,
      },
      machine,
    )
  }

  /// How many logins were started.
  pub fn started(&self) -> usize {
    std::fs::read_to_string(self.dir.join("forwards")).map_or(0, |forwards| forwards.lines().count())
  }

  /// The next login, its token read.
  pub async fn login(&mut self) -> KeptLogin {
    let next = self.logins;
    let forward = tokio::time::timeout(PATIENCE, async {
      loop {
        let forwards = std::fs::read_to_string(self.dir.join("forwards")).unwrap_or_default();

        if forwards.ends_with('\n')
          && let Some(line) = forwards.lines().nth(next)
        {
          return line.to_owned();
        }

        tokio::time::sleep(Duration::from_millis(10)).await;
      }
    })
    .await
    .expect("a login");

    self.logins += 1;

    let door = UnixListener::bind(forward.split_once(":127.0.0.1:").unwrap().0).unwrap();
    let (stream, _) = tokio::time::timeout(PATIENCE, door.accept()).await.expect("connected").unwrap();
    let mut login = KeptLogin {
      stream: BufReader::new(stream),
    };

    assert_eq!(login.line().await.trim_end().len(), 32);
    login
  }
}

impl KeptLogin {
  async fn line(&mut self) -> String {
    let mut line = String::new();

    tokio::time::timeout(PATIENCE, self.stream.read_line(&mut line))
      .await
      .expect("a line or the end")
      .unwrap();

    line
  }

  /// The relay saying it serves.
  pub async fn ready(&mut self) {
    self.stream.write_all(b"@@ready\n").await.unwrap();
  }

  /// The next line the relay is sent: a number, and its request where it is one.
  pub async fn heard(&mut self) -> (u64, Option<String>) {
    let line = self.line().await;
    let line = line.trim_end();

    match line.split_once(' ') {
      Some((number, request)) => (number.parse().unwrap(), Some(request.to_owned())),
      None => (line.parse().unwrap(), None),
    }
  }

  pub async fn answer(&mut self, number: u64, answer: &str) {
    self.stream.write_all(format!("{number} {answer}\n").as_bytes()).await.unwrap();
  }
}
