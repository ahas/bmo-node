//! The command a PowerShell script travels in, read back.

use std::io::Read;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;

/// The script a command carries, unpacked.
pub fn carried(command: &str) -> String {
  let run = command.strip_prefix("powershell -NoProfile -NonInteractive -Command \"").unwrap();
  let packed = run.split('\'').nth(1).unwrap();
  let mut script = String::new();

  assert!(run.starts_with("& ([ScriptBlock]::Create("));
  flate2::read::GzDecoder::new(STANDARD.decode(packed).unwrap().as_slice())
    .read_to_string(&mut script)
    .unwrap();

  script
}
