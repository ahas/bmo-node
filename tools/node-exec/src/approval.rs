//! A person's approval of a command that may change a machine (docs/tools.md, 「A command that changes a
//! machine」): every command but a plainly read-only one runs only on a person's approval, asked as a question of
//! the job service. The tool asks, refuses the call naming the question, and runs the same command once the call
//! names that question answered by a person's choice to run it. A command that is a step of a job's own item is a
//! step of work the owner let run, so its question recommends running it and settles that way when nobody answers;
//! every other caller's command is recommended away from the machine, and only a person's own choice runs it.

use std::path::Path;
use std::time::Duration;

use serde_json::{Value, json};

/// The choice that runs the command, and the one that does not.
pub const RUN: &str = "Run it";
pub const SKIP: &str = "Do not run it";

// Why the tool would take `SKIP` by itself: the answer that changes nothing is the one it can stand on while
// nobody has said a machine may be changed, and it is what settles the question once its wait runs out.
const SKIP_WHY: &str = "Nothing on a machine is changed until the person asked says it may be.";

// Why the tool would take `RUN` by itself for a command that is a step of a job's item: the owner let that item
// run, so the work behind the command stands approved, and a question nobody answers must not drop it.
const RUN_WHY: &str = "This command is a step of the item the owner let run, so the approved work runs unless they \
                      say otherwise.";

// The tool runs PowerShell, cmd, WSL's bash and a Linux host's shell alike, and no library reads one command line
// the same way in all of them, so the reading here is a cautious one of its own: it finds what is plainly read-only
// in every one of them and holds everything else. A line holding a character that in one of those shells opens a
// redirect, a substitution, a script block, a call or a background run is held whole, whatever its quoting; what
// is left is split into commands at every separator, and each must be one of the read-only forms below.
const HELD_CHARACTERS: [char; 7] = ['>', '<', '`', '(', ')', '{', '}'];

// The commands that only read, each with what its arguments must not ask of it. A program is named in lower case
// and without `.exe`; PowerShell's reading verbs stand as the prefixes after the list.
enum Reads {
  /// Reads whatever its arguments are.
  Always,
  /// Reads where no argument is one of these, or opens with one followed by `=`.
  Unless(&'static [&'static str]),
  /// Reads where its first argument past the leading options below is one of these, and none after asks it to
  /// write a file or run another program.
  Verbs(&'static [&'static str]),
  /// Reads only where every argument is one of these, or opens with one followed by `=`.
  Only(&'static [&'static str]),
  /// Reads only where every argument is one of these, or a format opening with `+`.
  Formats(&'static [&'static str]),
}

const READ_ONLY: &[(&str, Reads)] = &[
  ("ls", Reads::Always),
  ("dir", Reads::Always),
  ("cat", Reads::Always),
  ("head", Reads::Always),
  ("tail", Reads::Always),
  ("wc", Reads::Always),
  ("grep", Reads::Always),
  ("egrep", Reads::Always),
  ("fgrep", Reads::Always),
  ("rg", Reads::Unless(&["--pre"])),
  ("findstr", Reads::Always),
  ("echo", Reads::Always),
  ("pwd", Reads::Always),
  ("cd", Reads::Always),
  ("whoami", Reads::Always),
  ("id", Reads::Always),
  ("groups", Reads::Always),
  ("uname", Reads::Always),
  ("uptime", Reads::Always),
  ("df", Reads::Always),
  ("du", Reads::Always),
  ("free", Reads::Always),
  ("ps", Reads::Always),
  ("printenv", Reads::Always),
  ("which", Reads::Always),
  ("whereis", Reads::Always),
  ("where", Reads::Always),
  ("stat", Reads::Always),
  ("file", Reads::Always),
  ("lscpu", Reads::Always),
  ("lsblk", Reads::Always),
  ("lsusb", Reads::Always),
  ("lspci", Reads::Always),
  ("nproc", Reads::Always),
  ("ss", Reads::Always),
  ("netstat", Reads::Always),
  ("tasklist", Reads::Always),
  ("systeminfo", Reads::Always),
  ("ver", Reads::Always),
  ("true", Reads::Always),
  ("hostname", Reads::Only(&[])),
  ("date", Reads::Formats(&["-u", "--utc", "-R", "--rfc-email", "-I", "--iso-8601"])),
  ("env", Reads::Only(&[])),
  ("ipconfig", Reads::Only(&["/all"])),
  ("sort", Reads::Unless(&["-o", "--output"])),
  (
    "find",
    Reads::Unless(&[
      "-delete", "-exec", "-execdir", "-ok", "-okdir", "-fprint", "-fprint0", "-fprintf", "-fls",
    ]),
  ),
  (
    "journalctl",
    Reads::Unless(&[
      "--vacuum-size",
      "--vacuum-time",
      "--vacuum-files",
      "--rotate",
      "--flush",
      "--sync",
      "--relinquish-var",
      "--setup-keys",
      "--update-catalog",
    ]),
  ),
  (
    "ip",
    Reads::Unless(&[
      "add", "del", "delete", "set", "flush", "change", "replace", "append", "save", "restore",
    ]),
  ),
  (
    "systemctl",
    Reads::Verbs(&[
      "status",
      "show",
      "cat",
      "is-active",
      "is-enabled",
      "is-failed",
      "list-units",
      "list-unit-files",
      "list-timers",
      "list-sockets",
    ]),
  ),
  (
    "git",
    Reads::Verbs(&["status", "log", "diff", "show", "rev-parse", "ls-files", "describe", "blame"]),
  ),
  ("docker", Reads::Verbs(&["ps", "images", "logs", "inspect", "version", "info"])),
  ("podman", Reads::Verbs(&["ps", "images", "logs", "inspect", "version", "info"])),
  (
    "wsl",
    Reads::Only(&["-l", "--list", "-v", "--verbose", "-q", "--quiet", "--status", "--running"]),
  ),
  (
    "nvidia-smi",
    Reads::Only(&[
      "-q",
      "--query",
      "-L",
      "--list-gpus",
      "-i",
      "--id",
      "-d",
      "--display",
      "-x",
      "--xml-format",
      "--format",
      "--query-gpu",
      "--query-compute-apps",
      "-l",
      "--loop",
      "-lms",
      "--loop-ms",
      "-u",
      "--unit",
    ]),
  ),
  ("set-location", Reads::Always),
  ("where-object", Reads::Always),
  ("sort-object", Reads::Always),
  ("measure-object", Reads::Always),
  ("out-string", Reads::Always),
  ("out-host", Reads::Always),
  ("write-output", Reads::Always),
  ("write-host", Reads::Always),
  ("resolve-path", Reads::Always),
  ("split-path", Reads::Always),
  ("join-path", Reads::Always),
  ("gci", Reads::Always),
  ("gc", Reads::Always),
  ("gps", Reads::Always),
  ("gsv", Reads::Always),
  ("sl", Reads::Always),
  ("select", Reads::Always),
  ("measure", Reads::Always),
  ("ft", Reads::Always),
  ("fl", Reads::Always),
];

// The options that may stand before a reading verb: whom it asks (`--user`), how it prints, and the folder git reads
// (`-C`, followed by the folder).
const LEADING: [&str; 4] = ["--user", "--system", "--no-pager", "-C"];

// The options that make a reading verb write a file or run a program of its own choosing.
const WRITING: [&str; 4] = ["--output", "--ext-diff", "-o", "--pre"];

// PowerShell's verbs that only read or shape what was read: `Get-Date`, `Test-Path`, `Select-String`,
// `Format-Table`, `ConvertTo-Json` and their kin.
const READING_VERBS: [&str; 5] = ["get-", "test-", "select-", "format-", "convertto-"];

// What a word of the command is once its quotes are taken off.
fn unquoted(word: &str) -> String {
  word.chars().filter(|ch| !matches!(ch, '"' | '\'')).collect()
}

// Whether `arg` is `flag` or opens with it followed by `=`.
fn names(arg: &str, flag: &str) -> bool {
  arg == flag || arg.strip_prefix(flag).is_some_and(|rest| rest.starts_with('='))
}

// Whether one command, split into its words, plainly only reads.
fn reads(words: &[String]) -> bool {
  let Some((first, args)) = words.split_first() else {
    return true;
  };
  let lowered = first.to_ascii_lowercase();
  let name = lowered.rsplit(['/', '\\']).next().unwrap_or(&lowered);
  let program = name.strip_suffix(".exe").unwrap_or(name);

  if READING_VERBS.iter().any(|verb| program.starts_with(verb)) {
    return true;
  }

  let Some((_, rule)) = READ_ONLY.iter().find(|(known, _)| *known == program) else {
    return false;
  };

  let flagged = |flags: &[&str], arg: &String| flags.iter().any(|flag| names(arg, flag));

  match rule {
    Reads::Always => true,
    Reads::Unless(flags) => !args.iter().any(|arg| flagged(flags, arg)),
    Reads::Only(flags) => args.iter().all(|arg| flagged(flags, arg)),
    Reads::Formats(flags) => args.iter().all(|arg| flagged(flags, arg) || arg.starts_with('+')),
    Reads::Verbs(verbs) => {
      let mut rest = args.iter();
      let verb = loop {
        match rest.next() {
          Some(arg) if arg == "-C" => {
            rest.next();
          }
          Some(arg) if LEADING.contains(&arg.as_str()) => {}
          other => break other,
        }
      };

      verb.is_some_and(|verb| verbs.contains(&verb.as_str())) && !rest.any(|arg| flagged(&WRITING, arg))
    }
  }
}

/// The part of a command that makes it more than plainly read-only, none where all of it only reads: such a command
/// runs only on a person's approval.
pub fn changes_machine(command: &str) -> Option<String> {
  if let Some(held) = command.chars().find(|ch| HELD_CHARACTERS.contains(ch)) {
    return Some(format!("the character {held}"));
  }

  let lines = command.replace("&&", "\n").replace("||", "\n");

  if lines.contains('&') {
    return Some("the character &".to_owned());
  }

  lines
    .split(['\n', ';', '|'])
    .map(|part| part.split_whitespace().map(unquoted).collect::<Vec<_>>())
    .find(|words| !reads(words))
    .map(|words| words.join(" "))
}

/// The question's words for a command on a node, which an approval must still read as it did.
pub fn asked_text(node: &str, command: &str) -> String {
  format!("Run this command on the node {node}?\n\n{command}")
}

/// A question as the tool puts it: in the asker's name, to the person of the account named, where one is, and in
/// these words.
#[derive(Clone, Copy, Debug)]
pub struct Asked<'a> {
  pub asker: &'a str,
  /// The account whose person answers; none where agency names no account the machine belongs to.
  pub answerer: Option<&'a str>,
  pub text: &'a str,
}

/// The job service as the tool asks it: its address and token as the data root's `env/agency.env` names them.
pub struct Questions {
  base: String,
  token: String,
  http: reqwest::Client,
}

impl Questions {
  /// The job service at `base`, asked with `token`, on the road the base transport gives it
  /// (bmo-app-sdk's `docs/transport.md`): its socket where one answers beside its port on this
  /// machine, the address itself for a job service elsewhere.
  pub fn new(base: &str, token: &str) -> Self {
    Self {
      base: base.trim_end_matches('/').to_owned(),
      token: token.to_owned(),
      http: bmo_app_transport::apply(reqwest::Client::builder().timeout(Duration::from_secs(20)), base)
        .build()
        .unwrap_or_default(),
    }
  }

  /// The job service agency's configuration names, a variable of this process's own environment standing first.
  pub fn read(data_root: &Path) -> Result<Self, String> {
    let file = data_root.join("env/agency.env");
    let mut pairs: Vec<(String, String)> = match dotenvy::from_path_iter(&file) {
      Ok(pairs) => pairs.filter_map(Result::ok).collect(),
      Err(_) => Vec::new(),
    };

    pairs.extend(std::env::vars());

    let named =
      |key: &str| pairs.iter().rev().find(|(name, _)| name == key).map(|(_, value)| value.clone());
    let base = named("BMO_JOB_URL").ok_or_else(|| format!("{} names no job service", file.display()))?;
    let token =
      named("BMO_JOB_TOKEN").ok_or_else(|| format!("{} names no job service token", file.display()))?;

    let http =
      bmo_app_transport::apply(reqwest::Client::builder().timeout(Duration::from_secs(20)), base.as_str())
        .build()
        .unwrap_or_default();

    Ok(Self {
      base: base.trim_end_matches('/').to_owned(),
      token,
      http,
    })
  }

  /// The person asked whether to run the command, the question's number answered: the person of `machine_owner`,
  /// the account the node belongs to, where agency names one. Where the command is a step of a job's own item, the
  /// question recommends running it, since the owner's word stands behind that work; otherwise it recommends
  /// changing nothing.
  pub async fn ask(
    &self,
    asker: &str,
    machine_owner: Option<&str>,
    node: &str,
    command: &str,
    item_step: bool,
  ) -> Result<i64, String> {
    let (choice, why) = if item_step { (RUN, RUN_WHY) } else { (SKIP, SKIP_WHY) };
    let asked = Asked {
      asker,
      answerer: machine_owner,
      text: &asked_text(node, command),
    };

    self.ask_choosing(asked, [RUN, SKIP], choice, why).await
  }

  /// Whether question `id` approves the command on the node: it asks of that very command, and a person settled it
  /// by choosing to run it. Where the command is a step of a job's own item, the question settling on its
  /// recommendation to run it as the asked person's time ran out approves it the same, that recommendation standing on
  /// the owner's word that let the item run. A question still open, answered otherwise, settled by its
  /// recommendation to change nothing, or settled by a supervisor approves nothing.
  pub async fn approves(
    &self,
    id: i64,
    node: &str,
    command: &str,
    item_step: bool,
  ) -> Result<bool, String> {
    let text = asked_text(node, command);
    let question = self.get(&format!("/questions/{id}")).await?;

    if question["text"].as_str() != Some(text.as_str()) || question["state"] != "answered" {
      return Ok(false);
    }

    let replies = self.get(&format!("/questions/{id}/replies")).await?;

    Ok(replies["items"].as_array().into_iter().flatten().any(|reply| {
      let chose_run = reply["settles"] == true && reply["choice"].as_str() == Some(RUN);

      match reply["source"].as_str() {
        Some("person") => chose_run,
        Some("recommendation") => item_step && chose_run,
        _ => false,
      }
    }))
  }

  /// The person asked the question, with the two choices given; `recommended`, one of them word for word, is the
  /// answer the asker would take by itself, beside `recommended_why`, the one line saying why it would, which is
  /// what settles the question once the asked person's wait runs out. The question's number answered.
  pub async fn ask_choosing(
    &self,
    asked: Asked<'_>,
    choices: [&str; 2],
    recommended: &str,
    recommended_why: &str,
  ) -> Result<i64, String> {
    let mut body = json!({
      "askerName": asked.asker,
      "text": asked.text,
      "choices": choices,
      "addressee": "person",
      "recommendation": { "answer": recommended, "why": recommended_why },
    });

    // The job service names the account whose person answers, so the question reaches the machine's owner and not
    // whoever the asker's own work leads to (bmo-job's `docs/api.md`, 「The addressee」).
    if let Some(account) = asked.answerer {
      body["addresseeAccount"] = json!(account);
    }

    let answer = self
      .http
      .post(format!("{}/questions", self.base))
      .bearer_auth(&self.token)
      .json(&body)
      .send()
      .await
      .map_err(|why| format!("the job service did not answer: {why}"))?;
    let status = answer.status().as_u16();
    let read: Value = answer.json().await.unwrap_or(Value::Null);

    read["id"]
      .as_i64()
      .filter(|_| status == 201)
      .ok_or_else(|| format!("the job service answered {status}: {read}"))
  }

  /// Whether question `id` asks `text` and a person settled it choosing `choice`. A question still open, answered
  /// otherwise, settled by its recommendation or by a supervisor is no such choice.
  pub async fn chosen(&self, id: i64, text: &str, choice: &str) -> Result<bool, String> {
    let question = self.get(&format!("/questions/{id}")).await?;

    if question["text"].as_str() != Some(text) || question["state"] != "answered" {
      return Ok(false);
    }

    let replies = self.get(&format!("/questions/{id}/replies")).await?;

    Ok(replies["items"].as_array().into_iter().flatten().any(|reply| {
      reply["settles"] == true && reply["source"] == "person" && reply["choice"].as_str() == Some(choice)
    }))
  }

  async fn get(&self, path: &str) -> Result<Value, String> {
    let answer = self
      .http
      .get(format!("{}{path}", self.base))
      .bearer_auth(&self.token)
      .send()
      .await
      .map_err(|why| format!("the job service did not answer: {why}"))?;
    let status = answer.status().as_u16();

    if status != 200 {
      return Err(format!("the job service answered {status} to {path}"));
    }

    answer
      .json()
      .await
      .map_err(|why| format!("the job service's answer does not read: {why}"))
  }
}
