//! `bmo-node hardware-setup` (docs/hardware.md, 「The Windows side」): the Windows of each node made readable
//! in full, over the node's own road.

use hardware::roads::{Source, stream};
use hardware::source_of;
use node_check::powershell::encoded_command;
use policy::windows_sensors::WINDOWS_SENSORS;
use store::Store;
use store::nodes::Node;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::cli::store_refusal;

const WINDOWS_POWERSHELL: &str = "/mnt/c/Windows/System32/WindowsPowerShell/v1.0/powershell.exe";

// What the setup prints where there is no Windows under the machine to set up.
const NOT_WINDOWS: &str = "@@not-windows";

/// What makes a Windows machine readable in full: the sensor library unpacked where the sensor script looks
/// for it, and the driver it reads the CPU and the board through. Run again, it changes nothing that is
/// already in place.
pub fn windows_setup_script() -> String {
  let library = &WINDOWS_SENSORS.library_dir;
  let release = &WINDOWS_SENSORS.release;
  let driver = &WINDOWS_SENSORS.driver_package;

  format!(
    r#"
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Console]::OutputEncoding = [Text.Encoding]::UTF8
$dir = Join-Path $env:ProgramData '{library}'
$marker = Join-Path $dir 'version.txt'
if ((Test-Path $marker) -and ((Get-Content $marker) -eq '{release}')) {{ "library {release} already in place" }} else {{
  $zip = Join-Path $env:TEMP 'bmo-lhm.zip'
  Invoke-WebRequest -UseBasicParsing -Uri 'https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/releases/download/{release}/LibreHardwareMonitor.zip' -OutFile $zip
  New-Item -ItemType Directory -Force -Path $dir | Out-Null
  Expand-Archive -Path $zip -DestinationPath $dir -Force
  Remove-Item $zip
  Get-ChildItem $dir -Recurse -File | Unblock-File
  Set-Content -Path $marker -Value '{release}'
  "library {release} unpacked into $dir"
}}
if (Get-Service PawnIO -ErrorAction SilentlyContinue) {{ "driver PawnIO already installed" }} else {{
  winget install --id {driver} -e --silent --accept-package-agreements --accept-source-agreements --disable-interactivity | Out-Null
  if (Get-Service PawnIO -ErrorAction SilentlyContinue) {{ "driver PawnIO installed" }} else {{ throw 'the PawnIO driver did not install' }}
}}
"#
  )
}

/// The shell line that runs a PowerShell script on the Windows under WSL with its errors kept and its
/// carriage returns taken out, saying outright where there is no WSL or no PowerShell to hand it to.
pub fn windows_shell_line(script: &str) -> String {
  format!(
    "if grep -qi microsoft /proc/version 2>/dev/null && [ -x {WINDOWS_POWERSHELL} ]; then {WINDOWS_POWERSHELL} -NoProfile -NonInteractive -EncodedCommand {} </dev/null 2>&1 | tr -d '\\r'; else echo {NOT_WINDOWS}; fi",
    encoded_command(script)
  )
}

/// What one machine's setup came to.
#[derive(Debug, PartialEq, Eq)]
pub enum WindowsSetup {
  Done(Vec<String>),
  NotWindows,
  Failed { detail: String, lines: Vec<String> },
}

/// One setup's answer read: placed where it reported both its library and its driver and ended well.
pub fn read_setup(printed: &str, ended: Result<(), String>) -> WindowsSetup {
  let lines: Vec<String> = printed
    .replace("\r\n", "\n")
    .lines()
    .map(str::trim)
    .filter(|line| !line.is_empty())
    .map(str::to_owned)
    .collect();

  if lines.iter().any(|line| line == NOT_WINDOWS) {
    return WindowsSetup::NotWindows;
  }

  let placed = lines.iter().any(|line| line.starts_with("library "))
    && lines.iter().any(|line| line.starts_with("driver "));

  match ended {
    Ok(()) if placed => WindowsSetup::Done(lines),
    Ok(()) => WindowsSetup::Failed {
      detail: "the setup did not report both its library and its driver".to_owned(),
      lines,
    },
    Err(detail) => WindowsSetup::Failed { detail, lines },
  }
}

/// The setup run over a machine's own road, the hardware monitor's: the script as its shell takes it, its
/// whole answer, and how it ended.
pub async fn run_setup(source: &Source) -> WindowsSetup {
  let script = windows_setup_script();
  let script = if source.powershell() { script } else { windows_shell_line(&script) };
  let (lines, mut read) = mpsc::channel(64);
  let run = stream(source, &script, lines, CancellationToken::new(), None);
  let gather = async {
    let mut printed = Vec::new();

    while let Some(line) = read.recv().await {
      printed.push(line);
    }

    printed
  };
  let (end, printed) = tokio::join!(run, gather);
  let ended = if end.ok { Ok(()) } else { Err(end.failure) };

  read_setup(&printed.join("\n"), ended)
}

/// The monitored nodes named, or every monitored node, set up one after another: a line printed for each, and
/// how many failed. A node the monitor does not read named is refused, since nothing of the monitor's goes on
/// a machine whose owner its row does not name.
pub async fn hardware_setup(store: &Store, names: &[String]) -> Result<(Vec<String>, usize), String> {
  let listed = store.nodes().map_err(store_refusal)?;
  let unknown: Vec<&str> = names
    .iter()
    .filter(|name| !listed.iter().any(|node| node.name == **name))
    .map(String::as_str)
    .collect();

  if !unknown.is_empty() {
    return Err(format!("no such node: {}", unknown.join(", ")));
  }

  let unwatched: Vec<&str> = listed
    .iter()
    .filter(|node| !node.monitored() && names.contains(&node.name))
    .map(|node| node.name.as_str())
    .collect();

  if !unwatched.is_empty() {
    return Err(format!(
      "the monitor reads no machine whose owner is not known: {}; name each one's account with bmo node set \
       <name> --account <id>",
      unwatched.join(", ")
    ));
  }

  let nodes: Vec<Node> = listed.into_iter().filter(|node| node.monitored()).collect();

  let mut lines = Vec::new();
  let mut failed = 0;

  for node in nodes.iter().filter(|node| names.is_empty() || names.contains(&node.name)) {
    let Some(source) = source_of(node) else {
      lines.push(format!("{}: the row is missing a field its kind needs", node.name));
      failed += 1;
      continue;
    };

    match run_setup(&source).await {
      WindowsSetup::NotWindows => lines.push(format!("{}: no Windows, nothing to set up", node.name)),
      WindowsSetup::Done(said) => lines.push(format!("{}: {}", node.name, said.join("; "))),
      WindowsSetup::Failed {
        detail,
        lines: said,
      } => {
        let said = if said.is_empty() { String::new() } else { format!("\n  {}", said.join("\n  ")) };

        lines.push(format!("{}: failed — {detail}{said}", node.name));
        failed += 1;
      }
    }
  }

  Ok((lines, failed))
}
