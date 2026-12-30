//! The node service: its routes, its loops and the `bmo-node` command (docs/api.md).

pub mod attach;
pub mod cli;
pub mod config;
pub mod console;
pub mod events;
pub mod here;
pub mod hub_nodes;
pub mod keys;
mod loops;
pub mod machines;
pub mod node_list;
pub mod relations;
mod removal;
pub mod reply;
mod routes;
pub mod settle;
pub mod stop;
pub mod this_machine;
pub mod views;
pub mod watchings;
pub mod windows_setup;

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use axum::Router;
use bmo_node_client::events::Change;
use bmo_node_client::hardware::HardwareView;
use bmo_node_client::nodes::{Node as NodeView, NodeKey};
use hardware::live::{Hands, Road};
use node_check::held::Held;
use node_check::talk::Voice;
use store::Store;
use tokio::sync::OnceCell;
use tokio_util::sync::CancellationToken;
use watching::watcher::{ADDRESS, Watcher};

pub use loops::{machine_look, node_pass, start};

use crate::config::Caller;
use crate::events::Events;
use crate::keys::Keys;
use crate::relations::Relations;
use crate::this_machine::ThisMachine;
use crate::watchings::Watchings;

/// A reading taken once, with when it was taken in milliseconds, kept for one period and joined while it
/// is under way.
type Once = Arc<OnceCell<(i64, Result<HardwareView, String>)>>;

/// Everything a route and a loop stand on.
pub struct Service {
  pub store: Arc<Store>,
  pub token: String,
  /// The shared data root, whose disk the machine look reads.
  pub data_root: PathBuf,
  /// The live record's file.
  pub record: PathBuf,
  /// The proc root this machine is read from.
  pub proc_root: PathBuf,
  /// How this machine is shown.
  pub label: String,
  /// The environment variable a process's scope is read from, where one is configured.
  pub scope_variable: Option<String>,
  /// The callers with a token of their own, which make a run or move a file as themselves.
  pub callers: Vec<Caller>,
  /// The account service's relations, asked whether a run's or a file transfer's account owns its node, where
  /// the configuration names them.
  pub relations: Option<Relations>,
  /// The account service as it judges the units that call under a key and keeps each node's owner, where the
  /// configuration names it.
  pub keys: Option<Keys>,
  /// The folder of the built console bundle; none where the service serves no console face.
  pub console: Option<PathBuf>,
  /// The OpenSSH, the home and the HTTP client a check runs with.
  pub machine: node_check::Machine,
  /// The road a machine is read over.
  pub road: Road,
  /// The logins kept to the PCs, one each.
  pub held: Held,
  /// The calls kept open to PCs, each by its node and its number.
  talks: Mutex<HashMap<(String, String), Voice>>,
  /// The screens of PCs watched now.
  pub watchings: Watchings,
  /// The agent they are watched with.
  pub(crate) watcher: Watcher,
  pub here: ThisMachine,
  pub events: Events,
  /// Cancelled once the service is told to stop, which ends every event stream (docs/api.md, 「Stopping」).
  pub(crate) stopping: CancellationToken,
  ready: AtomicBool,
  once: Mutex<HashMap<String, (i64, Once)>>,
  /// Every node as its events last told it, which the next settling is told against.
  seen: Mutex<BTreeMap<String, NodeView>>,
}

impl Service {
  /// The service over its store, every other part this machine's own, shown by `label` or, where none is
  /// set, by the system's host name; or why it cannot stand: no label and no host name, or a node list that
  /// cannot be read.
  pub fn new(
    store: Arc<Store>,
    token: impl Into<String>,
    data_root: PathBuf,
    label: Option<String>,
  ) -> Result<Self, String> {
    let here = ThisMachine::read();
    let label = label.or_else(|| here.host_name.clone()).ok_or_else(|| {
      "the configuration sets no machine_label and the system names no host name to show this machine by"
        .to_owned()
    })?;
    let seen = node_views(&store, &here)
      .map_err(|why| format!("the node list the events are told against could not be read: {why}"))?;

    Ok(Self {
      record: store::live_record_path(&data_root),
      proc_root: hardware::machine::proc_root(),
      label,
      scope_variable: None,
      callers: Vec::new(),
      relations: None,
      keys: None,
      console: None,
      machine: node_check::Machine::local(),
      road: Hands::default().stream,
      held: Held::default(),
      talks: Mutex::default(),
      watchings: Watchings::default(),
      watcher: Watcher::screen(ADDRESS, &data_root),
      store,
      token: token.into(),
      data_root,
      here,
      events: Events::default(),
      stopping: CancellationToken::new(),
      ready: AtomicBool::new(false),
      once: Mutex::new(HashMap::new()),
      seen: Mutex::new(seen),
    })
  }

  /// The service asking the agent that watches screens at the model gateway at `address`.
  pub fn with_gateway(mut self, address: &str) -> Self {
    self.watcher = Watcher::screen(address, &self.data_root);
    self
  }

  /// The service serving a console the bundle built in `folder`.
  pub fn with_console(mut self, folder: Option<PathBuf>) -> Self {
    self.console = folder;
    self
  }

  /// The service reading each process's scope from the variable named.
  pub fn with_scope_variable(mut self, variable: Option<String>) -> Self {
    self.scope_variable = variable.filter(|variable| !variable.is_empty());
    self
  }

  /// The service taking a run and a file transfer from the callers given, whether an account owns a node asked of
  /// `relations`.
  pub fn with_callers(mut self, callers: Vec<Caller>, relations: Option<Relations>) -> Self {
    self.callers = callers;
    self.keys = relations.clone().map(|relations| Keys::new(relations, self.data_root.clone()));
    self.relations = relations.map(|relations| Relations {
      key: self.keys.as_ref().and_then(|keys| keys.key().ok()),
      ..relations
    });
    self
  }

  /// A node as every route answers it, at `now` in seconds.
  pub fn node_view(&self, node: &store::nodes::Node, now: i64) -> NodeView {
    views::view(node, &self.here, now)
  }

  /// The node list told against the one its events last told: each node added, moved or gone since
  /// published as its own event (docs/api.md, 「Events」).
  pub fn settle_nodes(&self) -> store::Result<()> {
    let mut seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
    let now = node_views(&self.store, &self.here)?;

    let mut moved = false;

    for (name, view) in &now {
      match seen.get(name) {
        None => {
          moved = true;
          self.events.publish(Change::NodeCreated(view.clone()));
        }
        Some(before) if views::moved(before, view) => {
          moved = true;
          self.events.publish(Change::NodeChanged(view.clone()));
        }
        Some(_) => {}
      }
    }

    for name in seen.keys().filter(|name| !now.contains_key(*name)) {
      moved = true;
      self.events.publish(Change::NodeDeleted(NodeKey { name: name.clone() }));
    }

    *seen = now;

    if moved && let Some(keys) = &self.keys {
      keys.moved();
    }

    Ok(())
  }

  /// Whether the store stands and the loops have started.
  pub fn ready(&self) -> bool {
    self.ready.load(Ordering::SeqCst)
  }

  pub fn set_ready(&self) {
    self.ready.store(true, Ordering::SeqCst);
  }

  /// The reading taken once of a machine under way or taken within the last second, or a new one.
  pub(crate) fn once_for(&self, machine: &str, now_ms: i64) -> Once {
    let mut held = self.once.lock().unwrap_or_else(PoisonError::into_inner);

    match held.get(machine) {
      Some((at, cell)) if cell.get().is_none() || now_ms - at < 1_000 => cell.clone(),
      _ => {
        let cell: Once = Arc::default();

        held.insert(machine.to_owned(), (now_ms, cell.clone()));
        cell
      }
    }
  }
}

/// Every node as the routes answer it now, by its name.
fn node_views(store: &Store, here: &ThisMachine) -> store::Result<BTreeMap<String, NodeView>> {
  let now = store::now_seconds();

  Ok(
    store
      .nodes()?
      .iter()
      .map(|node| (node.name.clone(), views::view(node, here, now)))
      .collect(),
  )
}

/// The service's routes over its parts.
pub fn app(service: Arc<Service>) -> Router {
  // The face guards itself, so it stands outside the routes' bearer.
  let face = service.console.as_deref().and_then(|folder| {
    console::face(folder, &service.token, service.keys.as_ref())
      .inspect_err(|why| eprintln!("bmo-node: the console face is not served: {why}"))
      .ok()
  });
  let routes = routes::router(service);

  match face {
    Some(face) => routes.merge(face.router()),
    None => routes,
  }
}
