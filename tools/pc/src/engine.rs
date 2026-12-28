//! The control engine a PC without the desktop app answers with (docs/tools.md, 「The PC tool」): the version a
//! Jake hub holds, and its files laid on the PC over the PC's own road.

use std::time::Duration;

use bmo_node_client::NodeClient;
use bmo_node_client::nodes::LoginShell;
use node_check::hub::hub_token;
use node_check::hub_exec::{self, ExecBody};
use node_check::hub_files::{self, Failed};
use node_check::hub_stream::Unanswered;
use node_check::powershell::{packed_script, readable};
use node_check::rows::{Hub, SshTarget};
use node_check::ssh_stream::{self, Opened};
use node_check::{Machine, last_line};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;

use crate::road::Road;

const LAY: &str = include_str!("lay.ps1");

/// How long a hub is waited on to say which version it holds.
const VERSION_WAIT: Duration = Duration::from_secs(10);

#[derive(Clone, Debug, Deserialize)]
struct File {
  name: String,
  size: u64,
  sha256: String,
}

#[derive(Debug, Deserialize)]
struct Manifest {
  version: String,
  files: Vec<File>,
}

/// One version of the engine and the hub that holds it.
pub struct Engine {
  hub: Hub,
  manifest: Manifest,
}

/// What `lay.ps1` is run for.
pub enum Mode<'a> {
  /// Takes the files over a socket on `port`.
  Listen { port: u16, token: &'a str },
  /// Makes the folder the files are uploaded into.
  Prepare,
  /// Checks what was uploaded and points the PC at it.
  Commit,
  /// Copies the relay of the laid version under its former names.
  Former,
}

/// A name a hub gives that stands as one folder or file and inside a quoted string.
fn plain_name(name: &str) -> bool {
  !name.is_empty()
    && !name.starts_with('.')
    && !name.ends_with(".laying")
    && name.chars().all(|one| one.is_ascii_alphanumeric() || "._-".contains(one))
}

async fn held(machine: &Machine, hub: &Hub, path: &str) -> Result<reqwest::Response, String> {
  let token = hub_token(machine, &hub.token_file)?;
  let answer = machine
    .http_to(&hub.url)
    .get(format!("{}{path}", hub.url))
    .bearer_auth(token)
    .send()
    .await
    .map_err(|why| {
      format!(
        "the hub at {} did not answer: {}",
        hub.url,
        last_line(&why.to_string()).unwrap_or_default()
      )
    })?;

  match answer.status().as_u16() {
    200 => Ok(answer),
    404 => Err(format!("the hub at {} holds no build of the engine", hub.url)),
    status => Err(format!("the hub at {} answered {status} for the engine", hub.url)),
  }
}

async fn manifest_of(machine: &Machine, hub: &Hub) -> Result<Manifest, String> {
  let reading = async {
    let manifest: Manifest = held(machine, hub, "/control-engine")
      .await?
      .json()
      .await
      .map_err(|_| format!("the engine list of the hub at {} does not read", hub.url))?;
    let sound = |file: &File| {
      plain_name(&file.name)
        && file.sha256.len() == 64
        && file.sha256.bytes().all(|one| one.is_ascii_hexdigit())
    };

    if !plain_name(&manifest.version) || manifest.files.is_empty() || !manifest.files.iter().all(sound) {
      return Err(format!("the engine list of the hub at {} does not read", hub.url));
    }

    Ok(manifest)
  };

  tokio::time::timeout(VERSION_WAIT, reading)
    .await
    .unwrap_or_else(|_| Err(format!("the hub at {} did not answer in time", hub.url)))
}

/// The engine the PC at the end of `road` should run: its own hub's for a Jake node, else that of the first listed
/// hub that holds one.
pub async fn wanted(machine: &Machine, road: &Road, nodes: &NodeClient) -> Result<Engine, String> {
  let hubs = match road {
    Road::Jake { hub, .. } => vec![hub.clone()],
    Road::Ssh(_) => nodes
      .hubs()
      .await
      .map_err(|why| format!("the Jake hubs could not be listed: {why}"))?
      .items
      .into_iter()
      .map(|hub| Hub {
        url: hub.address,
        token_file: hub.token_file,
      })
      .collect(),
  };
  let mut why = "no Jake hub is listed to hand the engine out".to_owned();

  for hub in hubs {
    match manifest_of(machine, &hub).await {
      Ok(manifest) => return Ok(Engine { hub, manifest }),
      Err(said) => why = said,
    }
  }

  Err(why)
}

impl Engine {
  pub fn version(&self) -> &str {
    &self.manifest.version
  }

  /// `lay.ps1` for this version, `stage` naming the folder the files arrive in.
  pub fn script(&self, stage: &str, mode: Mode<'_>) -> String {
    let files = self
      .manifest
      .files
      .iter()
      .map(|file| format!("@{{name='{}';size={};sha256='{}'}}", file.name, file.size, file.sha256))
      .collect::<Vec<_>>()
      .join(",");
    let mode = match mode {
      Mode::Listen { port, token } => format!("$mode = 'listen'\n$port = {port}\n$token = '{token}'"),
      Mode::Prepare => "$mode = 'prepare'".to_owned(),
      Mode::Commit => "$mode = 'commit'".to_owned(),
      Mode::Former => "$mode = 'former'".to_owned(),
    };

    format!(
      "$version = '{}'\n$stage = '{stage}'\n$files = @({files})\n{mode}\n{LAY}",
      self.manifest.version
    )
  }

  /// Every file's bytes, read from the hub once and held to the list.
  async fn bytes(&self, machine: &Machine) -> Result<Vec<(File, Vec<u8>)>, String> {
    let mut read = Vec::new();

    for file in &self.manifest.files {
      let bytes = held(machine, &self.hub, &format!("/control-engine/{}", file.name))
        .await?
        .bytes()
        .await
        .map_err(|_| format!("{} did not come whole from the hub", file.name))?
        .to_vec();
      let sha256: String = Sha256::digest(&bytes).iter().map(|byte| format!("{byte:02x}")).collect();

      if bytes.len() as u64 != file.size || !sha256.eq_ignore_ascii_case(&file.sha256) {
        return Err(format!("{} from the hub is not the file its list names", file.name));
      }

      read.push((file.clone(), bytes));
    }

    Ok(read)
  }

  /// Lays this version on the PC of `node` and points it there.
  pub async fn lay(&self, machine: &Machine, road: &Road, node: &str) -> Result<(), String> {
    let stage = self.drawn_stage()?;

    match road {
      Road::Ssh(target) => self.lay_over_ssh(machine, target, &stage).await,
      Road::Jake { hub, agent, shell } => {
        let pc = Jake::new(machine, hub, agent, node, *shell);

        self.lay_through(&pc, &stage).await
      }
    }
  }

  /// A folder name of this call's own for files to arrive in; `lay.ps1` removes that folder, so it is never empty.
  fn drawn_stage(&self) -> Result<String, String> {
    let mut drawn = [0; 8];
    getrandom::fill(&mut drawn).map_err(|why| why.to_string())?;

    Ok(format!("{}.{:016x}.laying", self.manifest.version, u64::from_ne_bytes(drawn)))
  }

  /// Gives the agent of a Jake node the laid relay under the former names it may still look for. An ssh node has no
  /// agent, so nothing is run there and the answer is false.
  pub async fn copy_former(&self, machine: &Machine, road: &Road, node: &str) -> Result<bool, String> {
    let Road::Jake { hub, agent, shell } = road else {
      return Ok(false);
    };
    let pc = Jake::new(machine, hub, agent, node, *shell);
    let said = pc.powershell(&self.script(&self.drawn_stage()?, Mode::Former)).await?;

    match said.lines().any(|line| line.trim() == "@@laid") {
      true => Ok(true),
      false => Err("the PC did not say the relay was copied".to_owned()),
    }
  }

  async fn lay_over_ssh(&self, machine: &Machine, target: &SshTarget, stage: &str) -> Result<(), String> {
    let files = self.bytes(machine).await?;
    let script = |port: u16, token: &str| self.script(stage, Mode::Listen { port, token });
    let why = |why: Unanswered| match why {
      Unanswered::Unreached(why) | Unanswered::Ended(why) => why,
      // Said of a hub's stream alone.
      Unanswered::NotOffered | Unanswered::Absent => "the PC could not be reached".to_owned(),
    };
    let mut door = match ssh_stream::open(machine, target, script).await.map_err(why)? {
      Opened::Ready(door) => door,
      Opened::Said(word) if word == "whole" => return Ok(()),
      Opened::Said(word) => return Err(format!("the PC answered the login with @@{word}")),
    };
    // A script that gave up says why on the socket, so its line is read though the sending failed.
    let sent = async {
      door.stream.write_all(format!("{}\n", door.token).as_bytes()).await?;

      for (_, bytes) in &files {
        door.stream.write_all(bytes).await?;
      }

      Ok::<(), std::io::Error>(())
    }
    .await;

    match ssh_stream::answer_line(&mut door.stream).await {
      Ok(said) if said == "laid" => Ok(()),
      Ok(said) => Err(said),
      Err(unread) => Err(match sent {
        Err(unsent) => format!("the files could not be sent: {unsent}"),
        Ok(()) => why(unread),
      }),
    }
  }

  async fn lay_through(&self, pc: &Jake<'_>, stage: &str) -> Result<(), String> {
    let said = pc.powershell(&self.script(stage, Mode::Prepare)).await?;

    if said.lines().any(|line| line.trim() == "@@whole") {
      return Ok(());
    }

    let folder = said
      .lines()
      .find_map(|line| line.trim().strip_prefix("@@stage\t"))
      .ok_or("the PC named no folder to upload into")?;
    let (folder, separator) = match pc.wsl {
      true => (pc.linux_path(folder).await?, '/'),
      false => (folder.to_owned(), '\\'),
    };

    for (file, bytes) in self.bytes(pc.machine).await? {
      let path = format!("{folder}{separator}{}", file.name);

      hub_files::upload(
        pc.machine,
        pc.hub,
        pc.agent,
        &path,
        file.size,
        &file.sha256.to_lowercase(),
        bytes.into(),
      )
      .await
      .map_err(|why| match why {
        Failed::BadPath(why) | Failed::NoFile(why) | Failed::Hub(why) => {
          format!("{} could not be uploaded: {why}", file.name)
        }
      })?;
    }

    let said = pc.powershell(&self.script(stage, Mode::Commit)).await?;

    match said.lines().any(|line| line.trim() == "@@laid") {
      true => Ok(()),
      false => Err("the PC did not say the engine was laid".to_owned()),
    }
  }
}

/// A PC as its Jake runs commands on it.
struct Jake<'a> {
  machine: &'a Machine,
  hub: &'a Hub,
  agent: &'a str,
  node: &'a str,
  wsl: bool,
}

impl<'a> Jake<'a> {
  fn new(
    machine: &'a Machine,
    hub: &'a Hub,
    agent: &'a str,
    node: &'a str,
    shell: Option<LoginShell>,
  ) -> Self {
    Self {
      machine,
      hub,
      agent,
      node,
      wsl: shell != Some(LoginShell::Powershell),
    }
  }

  /// What a command printed, or why it did not end well.
  async fn run(&self, body: ExecBody) -> Result<String, String> {
    let run = hub_exec::run(self.machine, self.hub, self.agent, self.node, &body)
      .await
      .map_err(|broke| broke.why)?;

    match run.exit_code {
      Some(0) => Ok(run.stdout),
      code => Err(
        last_line(&readable(&run.stderr))
          .unwrap_or_else(|| format!("a command on the PC ended with {code:?}")),
      ),
    }
  }

  async fn powershell(&self, script: &str) -> Result<String, String> {
    self.run(ExecBody::plain("powershell", packed_script(script))).await
  }

  /// A Windows path as the WSL the agent runs in names it.
  async fn linux_path(&self, path: &str) -> Result<String, String> {
    let quoted = shlex::try_quote(path).map_err(|why| why.to_string())?;
    let said = self.run(ExecBody::plain("linux", format!("wslpath -u {quoted}"))).await?;

    said
      .lines()
      .map(str::trim)
      .rfind(|line| !line.is_empty())
      .map(str::to_owned)
      .ok_or_else(|| "wslpath named no path".to_owned())
  }
}
