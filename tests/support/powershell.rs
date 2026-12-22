//! The command a PowerShell script travels in, read back.

use std::io::Read;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;

/// The script a command carries, unpacked.
pub fn carried(command: &str) -> String {
  let encoded = command.strip_prefix("powershell -NoProfile -NonInteractive -EncodedCommand ").unwrap();
  let units: Vec<u16> = STANDARD
    .decode(encoded)
    .unwrap()
    .chunks(2)
    .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
    .collect();
  let unpack = String::from_utf16(&units).unwrap();
  let packed = unpack.split('\'').nth(1).unwrap();
  let mut script = String::new();

  assert!(unpack.ends_with("ReadToEnd()))"));
  flate2::read::GzDecoder::new(STANDARD.decode(packed).unwrap().as_slice())
    .read_to_string(&mut script)
    .unwrap();

  script
}
