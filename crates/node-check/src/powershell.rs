//! A script as a Windows machine is handed it to run, and what Windows PowerShell says back.

use std::io::Write;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;

/// A script as Windows PowerShell takes one encoded command: its text in UTF-16, as base64.
pub fn encoded_command(script: &str) -> String {
  let units: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();

  STANDARD.encode(units)
}

/// The command a Windows login is handed to run a script, `port` handed to it where it takes
/// its beats on one. The script travels lean and compressed, and the command holds nothing a PowerShell or a cmd
/// login shell would expand, so it stays inside the 8,191 characters cmd takes; the script is not written to
/// the machine.
pub fn powershell_command(script: &str, port: Option<u16>) -> String {
  let port = port.map(|port| format!(" {port}")).unwrap_or_default();
  let unpacked = unpacked(&packed(&lean_script(script), flate2::Compression::best()));

  format!("powershell -NoProfile -NonInteractive -Command \"& ([ScriptBlock]::Create({unpacked})){port}\"")
}

/// A script without its comment lines, blank lines and indentation.
pub fn lean_script(script: &str) -> String {
  script
    .lines()
    .map(str::trim)
    .filter(|line| !line.is_empty() && !line.starts_with('#'))
    .flat_map(|line| [line, "\n"])
    .collect()
}

/// A script compressed, as base64.
fn packed(script: &str, level: flate2::Compression) -> String {
  let mut packer = flate2::write::GzEncoder::new(Vec::new(), level);

  packer
    .write_all(script.as_bytes())
    .and_then(|()| packer.finish())
    .map(|bytes| STANDARD.encode(bytes))
    .unwrap_or_default()
}

/// The PowerShell expression that gives a packed script's text back.
fn unpacked(packed: &str) -> String {
  format!(
    "(New-Object IO.StreamReader((New-Object IO.Compression.GZipStream((New-Object IO.MemoryStream(,[Convert]::FromBase64String('{packed}'))), [IO.Compression.CompressionMode]::Decompress)), [Text.Encoding]::UTF8)).ReadToEnd()"
  )
}

/// A script as a short PowerShell command that carries it compressed and runs it unpacked: what a road that
/// starts Windows PowerShell on a command of its own hands it, so the command line stays well inside what Windows
/// takes whatever the script's length.
pub fn packed_script(script: &str) -> String {
  let packed = packed(script, flate2::Compression::default());

  format!(
    "$z = New-Object IO.Compression.GZipStream((New-Object IO.MemoryStream(,[Convert]::FromBase64String('{packed}'))), [IO.Compression.CompressionMode]::Decompress)\n& ([ScriptBlock]::Create((New-Object IO.StreamReader($z, [Text.Encoding]::UTF8)).ReadToEnd()))"
  )
}

/// The lines of a standard error a person can read: without the XML Windows PowerShell writes its records as,
/// and without lines in another character set than UTF-8.
pub fn readable(said: &str) -> String {
  said
    .lines()
    .filter(|line| {
      let line = line.trim_start();

      !line.starts_with("#< CLIXML") && !line.starts_with("<Objs") && !line.contains('\u{fffd}')
    })
    .collect::<Vec<_>>()
    .join("\n")
}
