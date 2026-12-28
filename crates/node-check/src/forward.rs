//! The forward an ssh login carries beside its command: a socket here, in a folder of its own, to a loopback
//! port there.

use std::path::PathBuf;

/// The ports a script may be told to listen on, drawn at random so one login seldom meets the port of another,
/// and below those Linux hands to outgoing connections.
const PORTS: std::ops::Range<u32> = 20_000..32_768;

/// One forward, its socket removed once it is dropped.
pub struct Forward {
  folder: tempfile::TempDir,
  port: u16,
}

impl Forward {
  pub fn new() -> Result<Self, String> {
    let drawn = getrandom::u32().map_err(|error| error.to_string())?;
    let port = PORTS.start + drawn % (PORTS.end - PORTS.start);

    Ok(Self {
      folder: tempfile::tempdir().map_err(|error| error.to_string())?,
      port: port as u16,
    })
  }

  /// The port there the script listens on.
  pub fn port(&self) -> u16 {
    self.port
  }

  /// The socket here.
  pub fn door(&self) -> PathBuf {
    self.folder.path().join("door")
  }

  /// The arguments that make ssh carry it, given before the login's own.
  pub fn args(&self) -> [String; 2] {
    ["-L".into(), format!("{}:127.0.0.1:{}", self.door().display(), self.port)]
  }
}
