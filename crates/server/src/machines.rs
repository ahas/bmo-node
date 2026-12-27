//! A machine as every route and event answers it (docs/api.md, 「Machines」): this machine or a monitored
//! node, with its tracking, its CPU limit, its latest reading and, for this machine, its standing.

use std::time::Duration;

use bmo_node_client::events::Change;
use bmo_node_client::hardware::HardwareView;
use bmo_node_client::machines::{Machine, MachineKind, Standing};
use hardware::once::read_once;
use hardware::record::Reader;
use hardware::roads::Source;
use hardware::series::MS_PER_SECOND;
use hardware::view::hardware_view;
use hardware::{LOCAL_MACHINE, source_of};
use policy::nodes::NodeKind;

use crate::Service;
use crate::reply::Reply;

/// How fresh the recorder's latest must be for a read to answer it rather than read the machine itself.
const FRESH_SECONDS: i64 = 10;

/// How often the recorder is looked at while a machine is read once.
const LOOK_EVERY: Duration = Duration::from_secs(1);

/// When a reading or a failure was had, in milliseconds, and which of the two it was.
type Had = (i64, Result<HardwareView, String>);

fn fresh(at_ms: i64) -> bool {
  store::now_seconds() - at_ms / MS_PER_SECOND <= FRESH_SECONDS
}

/// The recorder's latest of a machine, however old.
fn recorded(service: &Service, name: &str) -> Option<Had> {
  let latest = Reader::open(&service.record)?.latest(name).ok().flatten()?;
  let view = latest.view.as_deref().and_then(|view| serde_json::from_str(view).ok());
  let read = view.ok_or_else(|| latest.failure.unwrap_or_else(|| "the machine could not be read".into()));

  Some((latest.at * MS_PER_SECOND, read))
}

/// The next fresh reading or failure the recorder holds of a machine.
async fn next_recorded(service: &Service, name: &str) -> Had {
  loop {
    tokio::time::sleep(LOOK_EVERY).await;

    if let Some(had) = recorded(service, name).filter(|(at, _)| fresh(*at)) {
      return had;
    }
  }
}

fn answer(machine: &mut Machine, (read_at, read): Had) {
  machine.read_at = Some(read_at);
  match read {
    Ok(view) => machine.hardware = Some(view),
    Err(failure) => machine.failure = Some(failure),
  }
}

/// A machine the monitor reads: its name, how it is shown, its kind and its road, none where its row lacks
/// a field its kind needs.
pub struct Known {
  pub name: String,
  pub label: String,
  pub kind: MachineKind,
  pub source: Option<Source>,
}

fn here(service: &Service) -> Known {
  Known {
    name: LOCAL_MACHINE.into(),
    label: service.label.clone(),
    kind: MachineKind::Local,
    source: Some(Source::Local),
  }
}

fn of_node(node: store::nodes::Node) -> Known {
  Known {
    source: source_of(&node),
    kind: match node.kind {
      NodeKind::Ssh => MachineKind::Ssh,
      NodeKind::Hub => MachineKind::Hub,
    },
    label: node.label,
    name: node.name,
  }
}

/// This machine, or a listed monitored node; any other name, a personal node naming no account among them,
/// is refused rather than kept as a setting nothing reads (docs/hardware.md, 「Which machines」).
pub fn known(service: &Service, name: &str) -> Result<Known, Reply> {
  if name == LOCAL_MACHINE {
    return Ok(here(service));
  }

  let node = service
    .store
    .node(name)?
    .filter(|node| node.monitored())
    .ok_or_else(|| Reply::not_found(format!("no machine named {name}")))?;

  Ok(of_node(node))
}

/// Every machine the monitor knows: this machine, then every monitored node in the list's order.
pub fn every(service: &Service) -> Result<Vec<Known>, Reply> {
  let mut machines = vec![here(service)];

  machines.extend(service.store.nodes()?.into_iter().filter(|node| node.monitored()).map(of_node));

  Ok(machines)
}

/// How a machine's reading is had where the recorder holds nothing fresh of it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Read {
  /// The machine read itself with the probe run once.
  Now,
  /// The recorder's latest as it stands, however old.
  Recorded,
}

/// A machine as the routes answer it.
pub async fn machine(service: &Service, known: Known, read: Read) -> Result<Machine, Reply> {
  let tracking = service.store.tracking(&known.name)?;
  let standing = if known.kind == MachineKind::Local {
    Some(hardware::machine::kept(&service.store)?.unwrap_or_else(Standing::unread))
  } else {
    None
  };
  let mut machine = Machine {
    tracking,
    cpu_limit: service.store.cpu_limit(&known.name)?,
    read_at: None,
    hardware: None,
    failure: None,
    standing,
    kind: known.kind,
    label: known.label.clone(),
    name: known.name.clone(),
  };

  if !tracking {
    return Ok(machine);
  }

  let latest = recorded(service, &known.name).filter(|(at, _)| read == Read::Recorded || fresh(*at));

  if let Some(had) = latest {
    answer(&mut machine, had);

    return Ok(machine);
  }

  if read == Read::Recorded {
    return Ok(machine);
  }

  let Some(source) = known.source else {
    machine.read_at = Some(hardware::now_ms());
    machine.failure = Some("the row is missing a field its kind needs".into());

    return Ok(machine);
  };
  let cell = service.once_for(&known.name, hardware::now_ms());
  let road = service.road.clone();
  let name = &known.name;
  // The recorder's run may hold the machine, so whichever comes first answers, the run read once then dropped.
  let had = cell
    .get_or_init(|| async move {
      tokio::select! {
        read = read_once(&road, source) => (hardware::now_ms(), read.map(|snapshot| hardware_view(&snapshot))),
        had = next_recorded(service, name) => had,
      }
    })
    .await
    .clone();

  answer(&mut machine, had);

  Ok(machine)
}

/// A machine's change published, the machine as the recorder holds it.
pub async fn publish_changed(service: &Service, name: &str) -> Result<(), Reply> {
  let changed = machine(service, known(service, name)?, Read::Recorded).await?;

  service.events.publish(Change::MachineChanged(Box::new(changed)));

  Ok(())
}
