//! An ssh stood in for by a shell script, and a Windows node to log in to with it.

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::time::Duration;

use node_check::Machine;
use node_check::rows::SshTarget;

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
