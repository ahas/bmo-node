//! The Windows live scripts run in `pwsh` as their roads run them, their queries stood in for (docs/hardware.md,
//! 「The Windows side」): the first block comes before anything slow, the first reading carries the answers that
//! came, and a system query that hangs costs only a fresh answer, never the block of every second. A run ends
//! without its reader's beats, one run at a time reads a computer, and a run stops what earlier readers left.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use hardware::live::live_script;
use hardware::roads::Source;
use node_check::powershell::{encoded_command, packed_script, powershell_command};
use regex::Regex;

use crate::hardware::over_ssh;

/// How many readings after the system query hangs the run must still print.
const AFTER_THE_HANG: usize = 6;

/// The longest a run is waited for, to print a block or to end.
const PATIENCE: Duration = Duration::from_secs(60);

/// The script with the one query of `name` swapped for `query`.
fn asking(script: &str, name: &str, query: &str) -> String {
  let found = Regex::new(&format!(r"(?s)\${name} = NewAsking @'\n.*?\n'@([^\n]*)\n")).unwrap();

  assert!(found.is_match(script), "no asking of {name}");
  found
    .replace(script, |was: &regex::Captures| {
      format!("${name} = NewAsking @'\n{query}\n'@{}\n", &was[1])
    })
    .into_owned()
}

/// The script with its queries stood in for, asked every three readings, paced at a tenth of a second: the
/// system query answers once and hangs when asked again, leaving a file behind that says it was, the CPU's
/// answers only when asked again, and the sweep of leftovers only says it ran. The drive letters are those
/// of a file, and the lock and the notes are the test's own, so runs of other tests never hold or read them.
/// The sensor library stands in too: the drives' temperatures are asked every three readings.
fn stood(script: &str, dir: &Path, lock: &Path) -> String {
  let swept = dir.join("swept").to_string_lossy().into_owned();
  let lock = format!("bmo-test-{}", lock.file_name().unwrap().to_string_lossy());
  let answered = dir.join("answered").to_string_lossy().into_owned();
  let hanging = dir.join("hanging").to_string_lossy().into_owned();
  let model = dir.join("model").to_string_lossy().into_owned();
  let letters = dir.join("letters").to_string_lossy().into_owned();
  let system = format!(
    "if (Test-Path '{answered}') {{ New-Item -ItemType File '{hanging}' | Out-Null; Start-Sleep -Seconds 600 }}\n\
     New-Item -ItemType File '{answered}' | Out-Null\n\
     [pscustomobject]@{{ lines = @(\"os$([char]9)Stood Windows$([char]9)1$([char]9)10.0.1\"); boot = (Get-Date).AddHours(-1); totalKb = 1024 }}"
  );
  let processor = format!(
    "Add-Content '{model}' 'asked'\n\
     if (@(Get-Content '{model}').Count -gt 1) {{ \"model$([char]9)Stood CPU$([char]9)1$([char]9)2\" }}"
  );
  let storage = "\"disk$([char]9)0$([char]9)Stood disk$([char]9)SSD$([char]9)NVMe$([char]9)100\"";
  let script = asking(script, "system", &system);
  let script = asking(&script, "model", &processor);
  let script = asking(&script, "storage", storage);
  let script = asking(&script, "leftovers", &format!("Add-Content '{swept}' 'swept'"));
  let script = asking(&script, "sensors", "\"temp$([char]9)disk0$([char]9)Temperature$([char]9)40\"");
  let [library, temporary] = ["\n$disks = $null\n", "[IO.Path]::GetTempPath()"];

  assert!(script.matches(library).count() == 1 && script.contains(temporary));

  let script = script
    .replace(library, "\n$disks = 'stood'\n")
    .replace(temporary, &format!("'{}'", dir.display()))
    .replace("$k % 300 -eq 1", "$k % 3 -eq 1");
  let drives = "[string][Environment]::GetLogicalDrives()";

  assert!(script.contains(drives));
  script
    .replace(drives, &format!("[string](Get-Content '{letters}')"))
    .replace("bmo-hardware-probe", &lock)
    .replace("$k % 30 -eq 0", "$k % 3 -eq 0")
    .replace("AddMilliseconds(1000)", "AddMilliseconds(100)")
}

/// The Windows side a WSL run starts, as the POSIX live script carries it.
fn wsl_side() -> String {
  let posix = live_script(&Source::Local);
  let encoded =
    Regex::new(r"-EncodedCommand ([A-Za-z0-9+/=]+)").unwrap().captures(posix).unwrap()[1].to_owned();
  let units: Vec<u16> = STANDARD
    .decode(encoded)
    .unwrap()
    .chunks(2)
    .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
    .collect();

  let unpack = String::from_utf16(&units).unwrap();
  let mut script = String::new();

  flate2::read::GzDecoder::new(STANDARD.decode(unpack.split('\'').nth(1).unwrap()).unwrap().as_slice())
    .read_to_string(&mut script)
    .unwrap();

  script
}

/// The two Windows scripts and the line each ends a block with.
fn roads() -> [(&'static str, String, &'static str); 2] {
  [
    ("native", live_script(&over_ssh(true)).to_owned(), "@@end"),
    ("wsl", wsl_side(), "@@winend"),
  ]
}

/// A port nothing listens on just now, below the range the system hands other tests theirs from, since the run
/// listens on it only once it has started.
fn free_port() -> u16 {
  static NEXT: AtomicU16 = AtomicU16::new(0);
  let first = 20_000 + (std::process::id() % 100) as u16 * 100;

  std::iter::repeat_with(|| first + NEXT.fetch_add(1, Ordering::Relaxed))
    .find(|port| TcpListener::bind((Ipv4Addr::LOCALHOST, *port)).is_ok())
    .unwrap()
}

/// How a run of `pwsh` is started and sent its beats: a Windows node's by the command its login is handed,
/// the beats over the port it names, and a WSL run's by its script as it stands, the beats on its input.
fn started(name: &str, script: &str, home: &Path) -> (Command, Option<u16>) {
  let (mut run, port) = if name == "native" {
    let port = free_port();
    // The command runs as a shell takes it, which keeps its quoting under test.
    let command = powershell_command(script, Some(port)).replacen("powershell", "exec pwsh", 1);
    let mut run = Command::new("sh");

    run.args(["-c", &command]);
    (run, Some(port))
  } else {
    let mut run = Command::new("pwsh");

    run.args([
      "-NoProfile",
      "-NonInteractive",
      "-EncodedCommand",
      &encoded_command(&packed_script(script)),
    ]);
    (run, None)
  };

  // `pwsh` keeps named locks under its home, where runs making a new one at once can break it.
  run.env("HOME", home);
  (run, port)
}

type Door = Arc<Mutex<Option<Box<dyn Write + Send>>>>;

/// A run of `pwsh` held as a reader holds one, sent a beat until told otherwise, and killed with all it
/// started once dropped.
struct Run {
  child: Child,
  lines: Receiver<String>,
  door: Door,
  beating: Arc<AtomicBool>,
  errors: Arc<Mutex<String>>,
  /// Disconnected once the run's standard error has ended.
  erred: Receiver<()>,
}

impl Run {
  /// A run whose home is `home`: the folder its script's lock was named after.
  fn start(name: &str, script: &str, home: &Path) -> Self {
    Self::held(name, script, home, true)
  }

  /// A run whose beats' channel is opened only where `connected`.
  fn held(name: &str, script: &str, home: &Path, connected: bool) -> Self {
    let (mut command, port) = started(name, script, home);
    let mut child = command
      .stdin(if port.is_some() { Stdio::null() } else { Stdio::piped() })
      .stdout(Stdio::piped())
      .stderr(Stdio::piped())
      .process_group(0)
      .spawn()
      .unwrap();
    let door: Door =
      Arc::new(Mutex::new(child.stdin.take().map(|input| Box::new(input) as Box<dyn Write + Send>)));
    let beating = Arc::new(AtomicBool::new(true));
    let out = child.stdout.take().unwrap();
    let (heard, lines) = std::sync::mpsc::channel();
    let opened = door.clone();
    let mut port = port.filter(|_| connected);

    std::thread::spawn(move || {
      for line in BufReader::new(out).lines().map_while(Result::ok) {
        // As the reader does: the channel is opened once the script runs, and only once.
        if line.starts_with("@@")
          && let Some(port) = port.take()
        {
          let beats = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).expect("the run listens");

          *opened.lock().unwrap() = Some(Box::new(beats));
        }

        if heard.send(line).is_err() {
          break;
        }
      }
    });

    let mut err = BufReader::new(child.stderr.take().unwrap());
    let errors = Arc::new(Mutex::new(String::new()));
    let (ending, erred) = std::sync::mpsc::channel::<()>();
    let kept = errors.clone();

    std::thread::spawn(move || {
      let _ending = ending;
      let mut line = Vec::new();

      while err.read_until(b'\n', &mut line).is_ok_and(|read| read > 0) {
        kept.lock().unwrap().push_str(&String::from_utf8_lossy(&line));
        line.clear();
      }
    });

    let (fed, beats) = (door.clone(), beating.clone());

    // The channel's lock is let go before each pause, so the test can close it.
    std::thread::spawn(move || {
      while beats.load(Ordering::Relaxed) {
        if let Some(door) = fed.lock().unwrap().as_mut()
          && door.write_all(b"\n").is_err()
        {
          break;
        }

        std::thread::sleep(Duration::from_millis(100));
      }
    });

    Self {
      child,
      lines,
      door,
      beating,
      errors,
      erred,
    }
  }

  /// What the run said on its standard error, once it has ended.
  fn said(&self) -> String {
    // Nothing is ever sent: this returns once the reading of the errors has ended.
    let _ = self.erred.recv();

    self.errors.lock().unwrap().clone()
  }

  /// The next line, none where the run's output ends or nothing comes in time, saying which.
  fn line(&self) -> Option<String> {
    match self.lines.recv_timeout(PATIENCE) {
      Ok(line) => return Some(line),
      Err(RecvTimeoutError::Disconnected) => eprintln!("the run ended early: {}", self.said()),
      Err(RecvTimeoutError::Timeout) => {
        eprintln!("the run said nothing for {PATIENCE:?}: {}", self.errors.lock().unwrap());
      }
    }

    None
  }

  /// The next block ending with `end`.
  fn block(&self, end: &str) -> Option<String> {
    let mut block = String::new();

    loop {
      let line = self.line()?;

      block.push_str(&line);
      block.push('\n');

      if line.trim_end() == end {
        return Some(block);
      }
    }
  }

  /// Whether the run ends by itself in time, whatever it prints until then.
  fn ends(&mut self) -> bool {
    let until = Instant::now() + PATIENCE;

    loop {
      match self.lines.recv_timeout(until.saturating_duration_since(Instant::now())) {
        Ok(_) if Instant::now() < until => {}
        Err(RecvTimeoutError::Disconnected) => return true,
        _ => return false,
      }
    }
  }
}

impl Drop for Run {
  fn drop(&mut self) {
    // SAFETY: the run was started as the leader of a process group of its own, and is not yet waited for.
    unsafe {
      libc::kill(-(self.child.id() as i32), libc::SIGKILL);
    }
    let _ = self.child.wait();
    self.beating.store(false, Ordering::Relaxed);
  }
}

#[test]
fn a_windows_run_prints_its_first_block_at_once_and_every_second_though_a_query_hangs() {
  let roads = roads();

  // Each road's run takes seconds, so both are held at once.
  std::thread::scope(|scope| {
    for (name, script, end) in &roads {
      scope.spawn(move || {
        let dir = tempfile::tempdir().unwrap();
        let run = Run::start(name, &stood(script, dir.path(), dir.path()), dir.path());
        // The first block, three readings before the system is asked again, and the readings after.
        let count = 1 + 3 + AFTER_THE_HANG;
        let found: Vec<String> = std::iter::from_fn(|| run.block(end)).take(count).collect();

        assert_eq!(found.len(), count, "{name}: {found:?}");
        assert!(!found[0].contains("@@win\n") && !found[0].contains("Stood"), "{name}: {}", found[0]);

        for reading in &found[1..] {
          assert!(
            reading.contains("os\tStood Windows") && reading.contains("disk\t0\tStood disk"),
            "{name}: {reading}"
          );
        }

        assert!(dir.path().join("hanging").exists(), "{name}: the system was not asked again");
        // The CPU's query answers nothing at first, then once, and is not asked after that.
        let model = |reading: &String| reading.contains("model\tStood CPU");
        let first = found.iter().position(model).expect("the CPU's model");

        assert!(first > 1 && found[first..].iter().all(model), "{name}: {found:?}");
        assert_eq!(std::fs::read_to_string(dir.path().join("model")).unwrap(), "asked\nasked\n", "{name}");
        assert_eq!(std::fs::read_to_string(dir.path().join("swept")).unwrap(), "swept\n", "{name}");
      });
    }
  });
}

#[test]
fn a_windows_run_ends_once_its_beats_stop_though_their_channel_stays_open() {
  let roads = roads();

  std::thread::scope(|scope| {
    for (name, script, end) in &roads {
      scope.spawn(move || {
        let dir = tempfile::tempdir().unwrap();
        // Each road's own wait for a beat, shortened.
        let wait = if *name == "native" { "ReadTimeout = 20000" } else { "Wait(20000)" };
        let script = stood(script, dir.path(), dir.path());

        assert!(script.contains(wait), "{name}");

        let mut run = Run::start(name, &script.replace(wait, &wait.replace("20000", "2000")), dir.path());

        // Thirty readings take longer than the watch waits for a beat.
        for _ in 0..30 {
          assert!(run.block(end).is_some(), "{name}: ended while beats came");
        }

        run.beating.store(false, Ordering::Relaxed);
        assert!(run.ends(), "{name}");
      });
    }
  });
}

#[test]
fn a_windows_run_ends_once_its_channel_closes_though_its_readings_are_stuck() {
  let roads = roads();

  std::thread::scope(|scope| {
    for (name, script, _) in &roads {
      scope.spawn(move || {
        let dir = tempfile::tempdir().unwrap();
        let script = stood(script, dir.path(), dir.path()).replace(
          "while ($true) {",
          "while ($true) { $out.Write(\"stuck$nl\"); $out.Flush(); Start-Sleep -Seconds 600",
        );
        let mut run = Run::start(name, &script, dir.path());

        assert!(std::iter::from_fn(|| run.line()).any(|line| line == "stuck"), "{name}");
        assert!(run.door.lock().unwrap().take().is_some(), "{name}");
        assert!(run.ends(), "{name}");
      });
    }
  });
}

#[test]
fn a_windows_node_s_run_nobody_connects_to_ends_and_says_why() {
  let [(name, script, _), _] = roads();
  let dir = tempfile::tempdir().unwrap();
  let script = stood(&script, dir.path(), dir.path());

  assert!(script.contains("$came.Wait(20000)"));

  let mut run =
    Run::held(name, &script.replace("$came.Wait(20000)", "$came.Wait(2000)"), dir.path(), false);

  assert!(run.ends());
  assert!(run.said().contains("beats did not reach"));
}

#[test]
fn a_windows_run_reads_its_volumes_free_space_without_asking_for_its_disks_again() {
  let roads = roads();

  std::thread::scope(|scope| {
    for (name, script, end) in &roads {
      scope.spawn(move || {
        let dir = tempfile::tempdir().unwrap();
        let [asked, sized] = ["asked", "sized"].map(|file| dir.path().join(file));
        let storage = format!(
          "Add-Content '{}' 'asked'\n$t = [char]9\n\"disk${{t}}0${{t}}Stood disk${{t}}SSD${{t}}NVMe${{t}}100\"\n\
           \"vol${{t}}0${{t}}C:${{t}}NTFS${{t}}1000${{t}}900\"",
          asked.display()
        );
        // Each look at the drive finds one byte more free.
        let drive = format!(
          "& {{ Add-Content '{sized}' 'x'; [pscustomobject]@{{ IsReady = $true; \
           TotalSize = $(if ($c[2] -eq 'C:') {{ 1000 }}); TotalFreeSpace = @(Get-Content '{sized}').Count }} }}",
          sized = sized.display()
        );
        let real = "[IO.DriveInfo]::new($c[2])";
        let script = asking(&stood(script, dir.path(), dir.path()), "storage", &storage);

        assert!(script.contains(real));

        let run = Run::start(name, &script.replace(real, &drive), dir.path());
        let mut readings = std::iter::from_fn(|| run.block(end)).take(100);
        let free = |bytes| format!("vol\t0\tC:\tNTFS\t1000\t{bytes}\n");

        assert!(readings.any(|reading| reading.contains(&free(900))), "{name}");
        assert!(readings.any(|reading| reading.contains(&free(2))), "{name}");
        // The drives' temperatures come in the background, and are carried once they have.
        assert!(readings.any(|reading| reading.contains("temp\tdisk0\tTemperature\t40\n")), "{name}");
        assert_eq!(std::fs::read_to_string(&asked).unwrap(), "asked\n", "{name}");

        std::fs::write(dir.path().join("letters"), "D:\n").unwrap();
        assert!(
          readings.any(|_| std::fs::read_to_string(&asked).unwrap() == "asked\nasked\n"),
          "{name}: the disks were not asked again"
        );
      });
    }
  });
}

/// The script resting what has not answered for two seconds.
fn resting_soon(script: String) -> String {
  let threshold = "TotalSeconds -gt 20)";

  assert!(script.contains(threshold));
  script.replace(threshold, "TotalSeconds -gt 2)")
}

/// A query that says it was asked, in `asked`, and never answers.
fn hanging(asked: &Path) -> String {
  format!("Add-Content '{}' 'asked'\nStart-Sleep -Seconds 600", asked.display())
}

fn times(asked: &Path) -> usize {
  std::fs::read_to_string(asked).map_or(0, |said| said.lines().count())
}

#[test]
fn a_windows_run_reads_every_time_though_the_drives_never_answer_and_ends_with_its_beats() {
  let roads = roads();

  std::thread::scope(|scope| {
    for (name, script, end) in &roads {
      scope.spawn(move || {
        let dir = tempfile::tempdir().unwrap();
        let asked = dir.path().join("sensors");
        let script = asking(&stood(script, dir.path(), dir.path()), "sensors", &hanging(&asked));
        let mut run = Run::start(name, &script, dir.path());

        for _ in 0..20 {
          let reading = run.block(end).unwrap_or_else(|| panic!("{name}: the readings stopped"));

          assert!(!reading.contains("temp\tdisk"), "{name}: {reading}");
        }

        assert_eq!(times(&asked), 1, "{name}");
        run.beating.store(false, Ordering::Relaxed);
        run.door.lock().unwrap().take();
        assert!(run.ends(), "{name}");
      });
    }
  });
}

#[test]
fn a_drive_that_does_not_answer_is_left_alone_by_later_runs_until_the_drive_letters_change() {
  let roads = roads();

  std::thread::scope(|scope| {
    for (name, script, end) in &roads {
      scope.spawn(move || {
        let dir = tempfile::tempdir().unwrap();
        let [sensors, storage, letters] =
          ["sensors", "storage", "letters"].map(|file| dir.path().join(file));
        // The note's name follows the lock's, so runs that share a lock share their notes.
        let note = dir
          .path()
          .join(format!("bmo-test-{}-sensors.txt", dir.path().file_name().unwrap().to_string_lossy()));

        std::fs::write(&letters, "C:\n").unwrap();

        let stood = resting_soon(stood(script, dir.path(), dir.path()));
        let first = Run::start(name, &asking(&stood, "sensors", &hanging(&sensors)), dir.path());

        assert!(
          std::iter::from_fn(|| first.block(end)).take(200).any(|_| note.exists()),
          "{name}: no note"
        );
        drop(first);

        // The next run's disks hang too, so the letters change while a query is out.
        let waits = "10000 - $waited";
        let next = asking(&stood, "sensors", &hanging(&sensors));

        assert!(next.contains(waits));

        let next = asking(&next, "storage", &hanging(&storage)).replace(waits, "100 - $waited");
        let next = Run::start(name, &next, dir.path());

        for _ in 0..10 {
          assert!(next.block(end).is_some(), "{name}");
        }

        assert_eq!(times(&sensors), 1, "{name}: the drives were asked again");
        std::fs::write(&letters, "C:\nD:\n").unwrap();
        assert!(
          std::iter::from_fn(|| next.block(end)).take(200).any(|_| times(&sensors) == 2),
          "{name}: the drives were not asked after the letters changed"
        );
      });
    }
  });
}

// The first run is a WSL one and those after it a Windows node's, since the two share one lock.
#[test]
fn only_one_run_reads_a_computer_and_the_next_takes_over_once_it_is_gone() {
  let [(_, native, native_end), (_, wsl, wsl_end)] = roads();
  let lock = tempfile::tempdir().unwrap();
  let dirs = [(); 3].map(|()| tempfile::tempdir().unwrap());
  let first = Run::start("wsl", &stood(&wsl, dirs[0].path(), lock.path()), lock.path());

  assert!(first.block(wsl_end).is_some() && first.block(wsl_end).is_some());

  let second = Run::start("native", &stood(&native, dirs[1].path(), lock.path()), lock.path());

  assert!(second.block(native_end).is_some());

  let hasty = stood(&native, dirs[2].path(), lock.path()).replace("-lt 30", "-lt 1");
  let mut third = Run::start("native", &hasty, lock.path());

  assert!(third.block(native_end).is_some());
  assert_eq!(third.block(native_end), None);

  let said = third.said();
  assert_eq!(third.child.wait().unwrap().code(), Some(1), "{said}");
  assert!(said.contains("has not let go of this computer"), "{said}");

  for _ in 0..20 {
    assert!(first.block(wsl_end).is_some());
  }

  assert!(second.lines.try_recv().is_err(), "the second read while the first held the computer");
  drop(first);
  assert!(second.block(native_end).is_some_and(|reading| reading.contains("Stood Windows")));
}

// The script's own sweep runs by itself, its view of the processes and its way of stopping one stood in for.
#[test]
fn a_run_stops_the_probes_earlier_readers_left_and_nothing_else() {
  let packed = powershell_command(live_script(&over_ssh(true)), Some(30_000));
  let hub = format!(
    "powershell.exe -NoProfile -NonInteractive -EncodedCommand {}",
    encoded_command(&packed_script(live_script(&over_ssh(true))))
  );
  let plain = format!(
    "powershell.exe -NoProfile -NonInteractive -EncodedCommand {}",
    encoded_command(&packed_script(&wsl_side()))
  );
  let other = |script: &str| format!("powershell.exe -EncodedCommand {}", encoded_command(script));
  // Numbers above any a real process takes, so the run's own never stands among them.
  let listed = serde_json::json!([
    { "id": 10_000_001, "parent": 0, "age": -100, "command": packed },
    { "id": 10_000_101, "parent": 0, "age": -50, "command": format!("powershell.exe -c \"{packed}\"") },
    { "id": 10_000_102, "parent": 0, "age": -50, "command": plain },
    { "id": 10_000_103, "parent": 0, "age": 10, "command": packed },
    { "id": 10_000_104, "parent": 0, "age": -50, "command": other("Test-Path LibreHardwareMonitorLib.dll") },
    { "id": 10_000_105, "parent": 0, "age": -50, "command": "powershell.exe -File setup.ps1" },
    { "id": 10_000_106, "parent": 0, "age": -50, "command": null },
    { "id": 10_000_107, "parent": 0, "age": -50, "command": packed },
    { "id": 10_000_108, "parent": 0, "age": -50, "command": hub },
    { "id": 10_000_109, "parent": 0, "age": -50, "command": "powershell.exe -c \"Select-String '@@win|LibreHardwareMonitorLib.dll' probe.ps1\"" },
  ]);

  let asked = Regex::new(r"(?s)\$leftovers = NewAsking @'\n(.*?)\n'@\n").unwrap();

  for (name, script, _) in roads() {
    let dir = tempfile::tempdir().unwrap();
    let (list, stopped, harness) =
      (dir.path().join("list.json"), dir.path().join("stopped"), dir.path().join("sweep.ps1"));
    let sweep = asked.captures(&script).unwrap();
    // The run's own row carries a probe too, as its parent's does.
    let stand = format!(
      "$now = Get-Date\n\
       $listed = Get-Content -Raw '{list}' | ConvertFrom-Json\n\
       function Get-CimInstance {{\n\
       [pscustomobject]@{{ ProcessId = $PID; ParentProcessId = $listed[0].id; CreationDate = $now; CommandLine = $listed[0].command }}\n\
       foreach ($p in $listed) {{ [pscustomobject]@{{ ProcessId = $p.id; ParentProcessId = $p.parent; CreationDate = $now.AddSeconds($p.age); CommandLine = $p.command }} }}\n\
       }}\n\
       function Stop-Process {{ param($Id, [switch]$Force) Add-Content '{stopped}' $Id }}\n",
      list = list.display(),
      stopped = stopped.display()
    );

    std::fs::write(&list, listed.to_string()).unwrap();
    std::fs::write(&harness, format!("{stand}{}\n", &sweep[1])).unwrap();

    let run = Command::new("pwsh")
      .args(["-NoProfile", "-NonInteractive", "-File"])
      .arg(&harness)
      .status();

    assert!(run.unwrap().success(), "{name}");
    assert_eq!(
      std::fs::read_to_string(&stopped).unwrap(),
      "10000101\n10000102\n10000107\n10000108\n",
      "{name}"
    );
  }
}
