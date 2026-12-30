//! The `bmo-node node` command (docs/nodes.md, 「Registering and changing a node」): the node list read and changed against the store in the verbs
//! every noun takes, `list`, `show`, `add`, `set` and `remove`, a node checked now, a node's target printed for a
//! tool, the platform's own owner written on a node and taken back, each node's service users listed, assigned
//! and taken off against the account service's relations. No line holds a credential, only where one is kept.

use std::path::Path;

use clap::{Args, Parser, Subcommand};
use node_check::Machine;
use node_check::pass::check_nodes;
use policy::nodes::{NodeKind, Ownership};
use store::Store;
use store::nodes::{DEFAULT_LOGIN_SHELL, LOGIN_SHELLS, Node, NodeChanges, SshLogin};
use watching::ready::{measure, verdict};
use watching::screen::{Figures, Timing};
use watching::watcher::Watcher;

use crate::hub_nodes::{self, HubNode};
use crate::node_list::{format_hub_list, format_node_list};
use crate::relations::{self, Relations, SYSTEM_ROOT, is_service_subject, node_object};
use crate::removal::{self, RemovalError};
use crate::views;

/// The nouns `bmo` dispatches to this command, each marked `home`: both act on the node list the service
/// keeps, so the command runs where the service stands.
pub const NOUNS: [&str; 2] = ["node\thome", "hardware-setup\thome"];

/// How the command is run, said under each refusal of its arguments.
pub const NODES_USAGE: &str = "usage: bmo-node --config <file> node [list]
       bmo-node --config <file> node show <name>
       bmo-node --config <file> node add <name> --ssh <user@host> [--port <n>] [--key <path>] [--shell posix|powershell] [--label <label>] [--role <service>]
       bmo-node --config <file> node add <name> --hub <control url> --agent <agent> [--label <label>] [--role <service>]
       bmo-node --config <file> node set <name> [--label <label>] [--role <service>|none] [--callers <caller>[+<caller>]|none] [--ownership shared|personal] [--account <id>|none] [--ssh <user@host>] [--port <n>] [--key <path>|none] [--shell posix|powershell]
       bmo-node --config <file> node remove <name> --confirm <name> [--leave]
       bmo-node --config <file> node system add <name>
       bmo-node --config <file> node system remove <name>
       bmo-node --config <file> node users list <name>
       bmo-node --config <file> node users add <name> <user:<id>|unit:<id>>
       bmo-node --config <file> node users remove <name> <user:<id>|unit:<id>>
       bmo-node --config <file> node hub list
       bmo-node --config <file> node hub add <control url> --token-file <path> [--label <label>]
       bmo-node --config <file> node hub remove <control url> --confirm <control url>
       bmo-node --config <file> node check [<name>]
       bmo-node --config <file> node target <name>";

/// The command's arguments: one verb, and none to list.
#[derive(Parser, Debug, Default)]
pub struct NodesArgs {
  #[command(subcommand)]
  pub verb: Option<NodeVerb>,
}

/// The verbs of `node`.
#[derive(Subcommand, Debug, Clone)]
pub enum NodeVerb {
  /// Lists the nodes with their state, and the hubs after them.
  List,
  /// Prints one node as the list prints it.
  Show { name: String },
  /// Registers an ssh node, or an agent attached to a listed hub as a hub node.
  Add(AddArgs),
  /// Changes the fields named; renaming a node is changing its label.
  Set(SetArgs),
  /// Removes a node, once `--confirm` repeats its name.
  Remove {
    name: String,
    /// The node's name again, which confirms the removal.
    #[arg(long)]
    confirm: Option<String>,
    /// Sends a hub node's agent a leave through its hub first, which has the agent uninstall itself from
    /// its machine and depart; the removal holds without it, with the agent left running and unlisted.
    #[arg(long)]
    leave: bool,
  },
  /// Lists, adds and removes the hubs hub nodes are reached through.
  Hub {
    #[command(subcommand)]
    verb: HubVerb,
  },
  /// Makes a node the platform's own, or takes that back (docs/nodes.md, 「Who reaches a node」).
  System {
    #[command(subcommand)]
    verb: SystemVerb,
  },
  /// Lists, assigns and takes off the people and units that use the services on a node.
  Users {
    #[command(subcommand)]
    verb: UsersVerb,
  },
  /// Checks every node, or the one named, now.
  Check { name: Option<String> },
  /// Prints a node's target as JSON.
  Target { name: String },
}

/// The verbs of `node system`.
#[derive(Subcommand, Debug, Clone)]
pub enum SystemVerb {
  /// Writes the platform's own owner on a node no person or unit owns yet.
  Add { name: String },
  /// Takes the platform's owner off again, and the node's service users with it.
  Remove { name: String },
}

/// The verbs of `node users`.
#[derive(Subcommand, Debug, Clone)]
pub enum UsersVerb {
  List {
    name: String,
  },
  Add {
    name: String,
    /// The account or unit to assign, `user:<id>` or `unit:<id>`.
    subject: String,
  },
  Remove {
    name: String,
    /// The account or unit to take off, `user:<id>` or `unit:<id>`.
    subject: String,
  },
}

/// The verbs of `node hub`.
#[derive(Subcommand, Debug, Clone)]
pub enum HubVerb {
  List,
  Add {
    url: String,
    #[arg(long = "token-file")]
    token_file: String,
    #[arg(long)]
    label: Option<String>,
  },
  Remove {
    url: String,
    /// The hub's control address again, which confirms the removal of the hub and every node reached through it.
    #[arg(long)]
    confirm: Option<String>,
  },
}

/// `node add`'s arguments.
#[derive(Args, Debug, Clone, Default)]
pub struct AddArgs {
  pub name: String,
  #[arg(long)]
  pub ssh: Option<String>,
  #[arg(long)]
  pub port: Option<String>,
  #[arg(long)]
  pub key: Option<String>,
  #[arg(long)]
  pub shell: Option<String>,
  /// A listed hub's control address, for a hub node.
  #[arg(long)]
  pub hub: Option<String>,
  /// The agent's name as the hub knows it, for a hub node.
  #[arg(long)]
  pub agent: Option<String>,
  #[arg(long)]
  pub label: Option<String>,
  #[arg(long)]
  pub role: Option<String>,
}

/// `node set`'s arguments.
#[derive(Args, Debug, Clone, Default)]
pub struct SetArgs {
  pub name: String,
  #[arg(long)]
  pub label: Option<String>,
  #[arg(long)]
  pub role: Option<String>,
  /// The callers the node lets make a run or a file transfer on it, joined by `+`, or `none`.
  #[arg(long)]
  pub callers: Option<String>,
  /// Whose the node is: `shared` or `personal`.
  #[arg(long)]
  pub ownership: Option<String>,
  /// The account a personal node belongs to, its id, or `none`.
  #[arg(long)]
  pub account: Option<String>,
  #[arg(long)]
  pub ssh: Option<String>,
  #[arg(long)]
  pub port: Option<String>,
  #[arg(long)]
  pub key: Option<String>,
  #[arg(long)]
  pub shell: Option<String>,
}

/// What the command is asked to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NodeCommand {
  List,
  Show(String),
  Add {
    name: String,
    label: Option<String>,
    role: Option<String>,
    login: SshLogin,
  },
  AddAgent(HubNode),
  Set {
    name: String,
    changes: NodeChanges,
    /// The callers set whole, or cleared by none; left as they are where not given.
    callers: Option<Option<String>>,
  },
  Remove {
    name: String,
    leave: bool,
  },
  ListHubs,
  AddHub {
    url: String,
    token_file: String,
    label: Option<String>,
  },
  RemoveHub(String),
  /// Writes the platform's own owner on a node no person or unit owns yet.
  SystemOwn(String),
  /// Takes the platform's owner off a node again, and its service users with it.
  SystemRelease(String),
  UsersList(String),
  UsersAdd {
    name: String,
    subject: String,
  },
  UsersRemove {
    name: String,
    subject: String,
  },
  Check(Option<String>),
  Target(String),
}

fn port(text: &str) -> Result<i64, String> {
  match text.parse::<i64>() {
    Ok(port) if text.chars().all(|one| one.is_ascii_digit()) => Ok(port),
    _ => Err(format!("a port is a whole number, not {text}")),
  }
}

fn shell(text: &str) -> Result<String, String> {
  if LOGIN_SHELLS.contains(&text) {
    Ok(text.to_owned())
  } else {
    Err(format!("--shell is one of {}, not {text}", LOGIN_SHELLS.join(", ")))
  }
}

fn ownership(text: &str) -> Result<Ownership, String> {
  Ownership::of_code(text).ok_or_else(|| {
    let codes: Vec<&str> = Ownership::ALL.into_iter().map(Ownership::name).collect();

    format!("--ownership is one of {}, not {text}", codes.join(", "))
  })
}

fn none_or(text: &str) -> Option<String> {
  (text != "none").then(|| text.to_owned())
}

/// `user@host` as a person writes it, split into its two halves.
pub fn ssh_login(text: &str) -> Result<(String, String), String> {
  match text.rfind('@') {
    Some(at) if at > 0 && at < text.len() - 1 => Ok((text[..at].to_owned(), text[at + 1..].to_owned())),
    _ => Err(format!("an ssh target is written user@host, not \"{text}\"")),
  }
}

/// A removal refused until it is confirmed by its key written again, saying what it takes away and how to confirm.
fn confirmed(what: &str, key: &str, confirm: Option<&str>, takes: &str) -> Result<(), String> {
  match confirm {
    Some(given) if given == key => Ok(()),
    Some(given) => Err(format!(
      "--confirm {given} does not name {what} {key}, so nothing was removed: repeat its name exactly, --confirm {key}"
    )),
    None => Err(format!(
      "removing {what} {key} cannot be undone: it {takes}. Confirm it by naming it again, --confirm {key}"
    )),
  }
}

impl AddArgs {
  fn command(self) -> Result<NodeCommand, String> {
    let ssh_fields: Vec<&str> = [
      ("--ssh", self.ssh.is_some()),
      ("--port", self.port.is_some()),
      ("--key", self.key.is_some()),
      ("--shell", self.shell.is_some()),
    ]
    .into_iter()
    .filter_map(|(flag, given)| given.then_some(flag))
    .collect();

    match (self.hub, self.agent) {
      (Some(hub), Some(agent)) => {
        if !ssh_fields.is_empty() {
          return Err(format!(
            "{} belongs to an ssh node; a hub node is reached through its hub, named by --hub and --agent alone",
            ssh_fields.join(", ")
          ));
        }

        Ok(NodeCommand::AddAgent(HubNode {
          name: self.name,
          label: self.label,
          role: self.role.as_deref().and_then(none_or),
          hub,
          agent,
        }))
      }
      (None, None) => {
        let Some(ssh) = self.ssh else {
          return Err(
            "add takes --ssh <user@host> for an ssh node, or --hub <control url> --agent <agent> for an agent \
             attached to a listed hub; node hub list shows the hubs"
              .to_owned(),
          );
        };
        let (user, host) = ssh_login(&ssh)?;

        Ok(NodeCommand::Add {
          name: self.name,
          label: self.label,
          role: self.role.as_deref().and_then(none_or),
          login: SshLogin {
            host,
            port: port(self.port.as_deref().unwrap_or("22"))?,
            user,
            key_path: self.key.as_deref().and_then(none_or),
            shell: shell(self.shell.as_deref().unwrap_or(DEFAULT_LOGIN_SHELL))?,
          },
        })
      }
      _ => Err(
        "a hub node takes --hub and --agent together: the hub's control address as node hub list shows it, and \
         the agent's name as the hub knows it"
          .to_owned(),
      ),
    }
  }
}

impl SetArgs {
  fn command(self) -> Result<NodeCommand, String> {
    let mut changes = NodeChanges {
      label: self.label,
      role: self.role.as_deref().map(none_or),
      ..NodeChanges::default()
    };

    if let Some(ssh) = &self.ssh {
      let (user, host) = ssh_login(ssh)?;

      changes.user = Some(user);
      changes.host = Some(host);
    }

    changes.port = self.port.as_deref().map(port).transpose()?;
    changes.key_path = self.key.as_deref().map(none_or);
    changes.shell = self.shell.as_deref().map(shell).transpose()?;
    changes.ownership = self.ownership.as_deref().map(ownership).transpose()?;
    changes.account = self.account.as_deref().map(none_or);

    let callers = self.callers.as_deref().map(none_or);

    if changes == NodeChanges::default() && callers.is_none() {
      return Err(
        "set changes nothing without a field to change: name one, such as --label <label> to rename the node"
          .to_owned(),
      );
    }

    Ok(NodeCommand::Set {
      name: self.name,
      changes,
      callers,
    })
  }
}

impl NodesArgs {
  /// What the arguments ask, or why they make no sense, refused before anything is written.
  pub fn command(self) -> Result<NodeCommand, String> {
    match self.verb.unwrap_or(NodeVerb::List) {
      NodeVerb::List => Ok(NodeCommand::List),
      NodeVerb::Show { name } => Ok(NodeCommand::Show(name)),
      NodeVerb::Add(add) => add.command(),
      NodeVerb::Set(set) => set.command(),
      NodeVerb::Remove {
        name,
        confirm,
        leave,
      } => {
        confirmed(
          "the node",
          &name,
          confirm.as_deref(),
          "takes the node off the list, and every reference to it, an agent's home and an account's record among \
           them, then names nothing",
        )?;

        Ok(NodeCommand::Remove { name, leave })
      }
      NodeVerb::Hub { verb } => match verb {
        HubVerb::List => Ok(NodeCommand::ListHubs),
        HubVerb::Add {
          url,
          token_file,
          label,
        } => Ok(NodeCommand::AddHub {
          url,
          token_file,
          label,
        }),
        HubVerb::Remove { url, confirm } => {
          confirmed("the hub", &url, confirm.as_deref(), "removes every hub node reached through it")?;

          Ok(NodeCommand::RemoveHub(url))
        }
      },
      NodeVerb::System { verb } => match verb {
        SystemVerb::Add { name } => Ok(NodeCommand::SystemOwn(name)),
        SystemVerb::Remove { name } => Ok(NodeCommand::SystemRelease(name)),
      },
      NodeVerb::Users { verb } => match verb {
        UsersVerb::List { name } => Ok(NodeCommand::UsersList(name)),
        UsersVerb::Add { name, subject } => Ok(NodeCommand::UsersAdd { name, subject }),
        UsersVerb::Remove { name, subject } => Ok(NodeCommand::UsersRemove { name, subject }),
      },
      NodeVerb::Check { name } => Ok(NodeCommand::Check(name)),
      NodeVerb::Target { name } => Ok(NodeCommand::Target(name)),
    }
  }
}

pub(crate) fn store_refusal(error: store::StoreError) -> String {
  match error {
    store::StoreError::Refused(refusal) => refusal.message,
    other => other.to_string(),
  }
}

/// The refusal of a step the account service's relations carry and the configuration names no account
/// service for.
fn no_account_service() -> String {
  "the configuration names no account service: its [relations] table holds the url and token_file the node's \
   owners and service users are written at"
    .to_owned()
}

/// The reason an account service call failed, for a refusal.
fn unreadable(why: String) -> String {
  format!("the account service could not be asked: {why}")
}

/// Whether `subject` names someone a node may take as a service user, or the refusal saying the shape.
fn service_subject(subject: &str) -> Result<(), String> {
  if is_service_subject(subject) {
    return Ok(());
  }

  Err(format!(
    "\"{subject}\" is no service subject; one is user:<id>, an account's id as a decimal number, or unit:<id>, \
     an organisation unit's"
  ))
}

/// One run of `bmo-node node`: the lines it prints, or the refusal it ends with. The system owner and the
/// service users are the account service's relations, written through `relations` where the configuration
/// names it; the node's own fields are the store's (docs/nodes.md, 「Who reaches a node」).
pub async fn nodes(
  store: &Store,
  machine: &Machine,
  relations: Option<&Relations>,
  args: NodesArgs,
) -> Result<Vec<String>, String> {
  let command = args.command().map_err(|why| format!("{why}\n{NODES_USAGE}"))?;

  Ok(match command {
    NodeCommand::List => vec![format!(
      "{}\n\n{}",
      format_node_list(&store.nodes().map_err(store_refusal)?),
      format_hub_list(&store.hubs().map_err(store_refusal)?)
    )],
    NodeCommand::Show(name) => vec![format_node_list(&[known(store, &name)?])],
    NodeCommand::ListHubs => vec![format_hub_list(&store.hubs().map_err(store_refusal)?)],
    NodeCommand::AddHub {
      url,
      token_file,
      label,
    } => {
      vec![format_hub_list(&[store
        .add_hub(&url, &token_file, label.as_deref())
        .map_err(store_refusal)?])]
    }
    NodeCommand::RemoveHub(url) => {
      let no_hub = || format!("no hub at {url}: node hub list shows the hubs there are");
      let hub = store.hub_at(&url).map_err(store_refusal)?.ok_or_else(no_hub)?;

      if store.remove_hub(hub.id).map_err(store_refusal)?.is_none() {
        return Err(no_hub());
      }

      vec![format!("removed the hub {} and every node reached through it", hub.url)]
    }
    NodeCommand::Add {
      name,
      label,
      role,
      login,
    } => {
      vec![format_node_list(&[store
        .add_node(&name, label.as_deref(), role, login)
        .map_err(store_refusal)?])]
    }
    NodeCommand::AddAgent(asked) => {
      vec![format_node_list(&[hub_nodes::register(store, machine, asked)
        .await
        .map_err(store_refusal)?])]
    }
    NodeCommand::Set {
      name,
      changes,
      callers,
    } => {
      let mut node = if changes == NodeChanges::default() {
        known(store, &name)?
      } else {
        store.update_node(&name, changes).map_err(store_refusal)?
      };

      if let Some(callers) = callers {
        node = store.set_callers(&name, callers).map_err(store_refusal)?;
      }

      vec![format_node_list(&[node])]
    }
    NodeCommand::Remove { name, leave } => {
      let node = known(store, &name)?;

      if leave && node.kind == NodeKind::Ssh {
        return Err(format!("{name} is an ssh node, which takes no leave: remove it without --leave"));
      }

      removal::remove(store, machine, relations, &node, leave)
        .await
        .map_err(|why| match why {
          RemovalError::NoHub { agent, url } => format!(
            "no hub is listed at {url}, so {agent} cannot be sent a leave: remove {name} without --leave"
          ),
          RemovalError::Leave(why) => {
            format!("{why}; {name} stays listed: remove it without --leave once its agent is gone")
          }
          RemovalError::Relations(why) => {
            format!(
              "the relations written for the node {name} could not be cleared, so it stays listed: {why}"
            )
          }
          RemovalError::Gone => format!("no node named {name}: node list shows the nodes there are"),
          RemovalError::Store(why) => store_refusal(why),
        })?;

      let mut said = vec![format!("removed {name}")];

      match (node.kind, leave, node.agent.as_deref(), node.hub_url.as_deref()) {
        (NodeKind::Hub, true, Some(agent), Some(url)) => {
          said.push(format!("sent {agent} a leave through {url}"));
        }
        (NodeKind::Hub, false, Some(agent), _) => said.push(format!(
          "{agent} was sent no leave, so it stays attached to its hub though {name} is off the list: register \
           it again with node add to bring its node back"
        )),
        _ => {}
      }

      said
    }
    NodeCommand::SystemOwn(name) => {
      known(store, &name)?;
      let relations = relations.ok_or(no_account_service())?;
      let http = machine.http_to(&relations.check_address());
      let holders = relations.owners_of(&http, &name).await.map_err(unreadable)?;
      let others: Vec<&String> = holders.iter().filter(|one| one.as_str() != SYSTEM_ROOT).collect();

      if !others.is_empty() {
        return Err(format!(
          "the node {name} is owned by {}; only a node no person or unit owns can be made the platform's own: \
           its owner gives it up first, and node users list {name} shows who may use its services meanwhile",
          others.iter().map(|one| one.as_str()).collect::<Vec<_>>().join(", ")
        ));
      }

      if holders.iter().any(|one| one == SYSTEM_ROOT) {
        return Ok(vec![format!(
          "{name} is the platform's own already: {SYSTEM_ROOT} holds {} on {}",
          relations::OWNER,
          node_object(&name)
        )]);
      }

      relations.grant_system_owner(&http, &name).await.map_err(unreadable)?;

      vec![format!(
        "{name} is the platform's own now: {SYSTEM_ROOT} holds {} on {}; its administrators reach it, and its \
         service users are assigned with node users add {name} <user:<id>|unit:<id>>",
        relations::OWNER,
        node_object(&name)
      )]
    }
    NodeCommand::SystemRelease(name) => {
      known(store, &name)?;
      let relations = relations.ok_or(no_account_service())?;
      let http = machine.http_to(&relations.check_address());
      let holders = relations.owners_of(&http, &name).await.map_err(unreadable)?;

      if !holders.iter().any(|one| one == SYSTEM_ROOT) {
        return Err(match holders.is_empty() {
          true => format!(
            "no one owns {name}: there is no platform owner to take back; node users list {name} shows its \
             service users",
          ),
          false => format!(
            "the node {name} is owned by {}, not by the platform: only they govern its service users",
            holders.join(", ")
          ),
        });
      }

      // The service users were assigned while the platform owned the node; a node the platform no longer owns
      // keeps none of them, and whoever its owner turns out to be assigns their own.
      let users = relations.members_of(&http, &name).await.map_err(unreadable)?;

      for subject in &users {
        relations.revoke_member(&http, &name, subject).await.map_err(unreadable)?;
      }

      relations.revoke_system_owner(&http, &name).await.map_err(unreadable)?;

      let mut said = vec![format!(
        "{name} is the platform's own no more: no {SYSTEM_ROOT} owner stands on {}",
        node_object(&name)
      )];

      if !users.is_empty() {
        said.push(format!(
          "its {} service users were taken off with it: {}",
          users.len(),
          users.join(", ")
        ));
      }

      said
    }
    NodeCommand::UsersList(name) => {
      known(store, &name)?;
      let relations = relations.ok_or(no_account_service())?;
      let http = machine.http_to(&relations.check_address());
      let users = relations.members_of(&http, &name).await.map_err(unreadable)?;

      match users.is_empty() {
        true => vec![format!("(no service users on {name})")],
        false => users,
      }
    }
    NodeCommand::UsersAdd { name, subject } => {
      known(store, &name)?;
      let relations = relations.ok_or(no_account_service())?;
      service_subject(&subject)?;
      let http = machine.http_to(&relations.check_address());

      // A node nobody owns is reached by nobody and serves nobody, so it takes no service user either.
      if relations.owners_of(&http, &name).await.map_err(unreadable)?.is_empty() {
        return Err(format!(
          "{name} has no owner: a node nobody owns takes no service user. Record its owner first — agency's \
           person-node records for a person's node, or node system add {name} for the platform's own."
        ));
      }

      relations.grant_member(&http, &name, &subject).await.map_err(unreadable)?;

      vec![format!(
        "{subject} may use the services on {name} now: {} on {}",
        relations::MEMBER,
        node_object(&name)
      )]
    }
    NodeCommand::UsersRemove { name, subject } => {
      known(store, &name)?;
      let relations = relations.ok_or(no_account_service())?;
      service_subject(&subject)?;
      let http = machine.http_to(&relations.check_address());

      // Taking one off asks nothing of the node's owners: what a governor could not assign — a node nobody
      // owns takes no service user — an operator may still clear here.
      relations.revoke_member(&http, &name, &subject).await.map_err(unreadable)?;

      vec![format!(
        "{subject} is no longer a service user of {name}: no {} relation of it stands on {}",
        relations::MEMBER,
        node_object(&name)
      )]
    }
    NodeCommand::Target(name) => {
      let node = known(store, &name)?;

      vec![
        serde_json::to_string(&views::target(&node, machine).map_err(|_| {
          format!("{name} lacks a field its connection type needs: node show {name} shows what it holds")
        })?)
        .map_err(|why| why.to_string())?,
      ]
    }
    NodeCommand::Check(name) => {
      if let Some(name) = &name {
        known(store, name)?;
      }

      let pass = check_nodes(store, machine, name.as_deref()).await.map_err(store_refusal)?;

      let checked: Vec<Node> = store
        .nodes()
        .map_err(store_refusal)?
        .into_iter()
        .filter(|node| name.as_ref().is_none_or(|name| node.name == *name))
        .collect();

      let mut said = vec![format_node_list(&checked)];

      said.extend(pass.notices);
      said
    }
  })
}

/// The node of that name, or a refusal saying how to find the names there are.
fn known(store: &Store, name: &str) -> Result<Node, String> {
  store
    .node(name)
    .map_err(store_refusal)?
    .ok_or_else(|| format!("no node named {name}: node list shows the nodes there are"))
}

/// `bmo-node watch-ready`: the figures of the model `settings` names on drawn screens, asked under the key of
/// `account`, and why watching is not switched on with them, where it is not. A `key_file` of the settings stands
/// beside the file, as the data root's own does under `env/`.
pub async fn watch_ready(
  settings: &Path,
  account: &str,
) -> Result<(Vec<String>, Result<(), String>), String> {
  if relations::user(account).is_none() {
    return Err("--account is an account's id, a decimal number".to_owned());
  }

  let secrets = settings.parent().unwrap_or(Path::new("."));
  let watcher = Watcher::read_file(settings, secrets.to_path_buf())?
    .ok_or_else(|| format!("{} names no model", settings.display()))?;
  let key = watcher.key(account)?;
  let measured = measure(watcher, key, Timing::default()).await?;
  let lines = measured.iter().flat_map(|(scene, figures)| said(scene, figures)).collect();

  Ok((lines, verdict(&measured)))
}

fn said(scene: &str, figures: &Figures) -> Vec<String> {
  let value = |value: Option<u64>| value.map_or_else(|| "not told".to_owned(), |value| value.to_string());

  [
    format!("looks: {}", figures.looks),
    format!("waited in the model's line, ms: {}", value(figures.waited_ms)),
    format!("requests beside it on its node: {}", value(figures.beside)),
    format!("to the first words, ms: {}", value(figures.first_ms)),
    format!("from the first words to the whole answer, ms: {}", value(figures.answer_ms)),
    format!("whole look, ms: {}", value(figures.total_ms)),
    format!("prompt tokens read already: {}", value(figures.cached_tokens)),
    format!("from a change to its news, ms: {}", value(figures.change_to_news_ms)),
  ]
  .map(|line| format!("{scene}, {line}"))
  .into()
}
