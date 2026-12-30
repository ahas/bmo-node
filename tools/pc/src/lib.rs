//! The hosted tool `pc` (docs/tools.md): `bmo/pc` hands a list of actions to a person's PC, for a caller whose
//! account owns the node, and answers what the PC answers, its pictures handed over or read by sight; `bmo/pc_news`
//! hands what changed on the screen watched meanwhile.
//! The desktop app answers where it runs; elsewhere the control engine, which the tool lays on the PC itself.

mod answer;
pub mod controller;
pub mod engine;
mod live;
pub mod look;
mod orders;
pub mod road;
mod standing;
mod yes;

use std::path::Path;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use bmo_node_client::NodeClient;
use node_check::Machine;
use node_check::hub_stream::Unanswered;
pub use node_exec_tool::Answer;
use node_exec_tool::call::services;
use node_exec_tool::caller::{Agency, Owners, Session, judge, named_node};
use node_exec_tool::key::unit_key;
use node_exec_tool::receiver::Receiver;
use node_server::config::Config;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use watching::watcher::Watcher;

use crate::answer::{Wanted, made};
use crate::controller::{Controller, named};
use crate::look::Eye;
use crate::road::Road;
use crate::yes::Said;

/// The entry this executable answers, as its manifest declares it.
pub const ENTRY: &str = "bmo/pc";

/// The entry that answers the news of a watched screen, which the platform's hooks call.
pub const NEWS_ENTRY: &str = "bmo/pc_news";

/// The version of the request the app reads.
const VERSION: u32 = 1;

const WAIT_MS: u64 = 30_000;
const WAIT_MS_MOST: u64 = 600_000;

/// How long laying the engine may take, beside what the call waits for.
const LAY_WAIT: Duration = Duration::from_secs(180);

/// What the app may take beyond the waits asked of it before the call gives it up.
const MARGIN: Duration = Duration::from_secs(120);

/// The widest a picture of a watched screen is sent.
const LIVE_WIDTH: u32 = 1280;

/// One call handed by the tool host.
#[derive(Debug, Deserialize)]
pub struct Handed {
  #[serde(default)]
  pub entry: String,
  #[serde(default)]
  pub arguments: Value,
  #[serde(default)]
  pub session: Session,
}

/// The entry's arguments.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Ask {
  #[serde(default)]
  node: Option<String>,
  #[serde(default)]
  account: Option<Value>,
  actions: Vec<Value>,
  #[serde(default)]
  wait_ms: Option<u64>,
  /// What to find on a screen whose controls the PC does not report.
  #[serde(default)]
  question: Option<String>,
  /// Watch the screen once the actions are done, and work it toward a goal.
  #[serde(default)]
  live: Option<Goal>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Goal {
  goal: String,
}

impl Ask {
  fn wait_ms(&self) -> u64 {
    self.wait_ms.unwrap_or(WAIT_MS).min(WAIT_MS_MOST)
  }

  /// The longest the answer is waited for: every wait the request may make for a held window, and the margin.
  fn deadline(&self) -> Duration {
    let may_wait = |action: &&Value| {
      matches!(action["kind"].as_str(), Some("window" | "open" | "front" | "back" | "approve"))
    };
    let waits = 1 + self.actions.iter().filter(may_wait).count();

    MARGIN + Duration::from_millis(self.wait_ms()) * u32::try_from(waits).unwrap_or(u32::MAX)
  }
}

/// What a call reaches: the node service, agency, the account service's relations, the vision unit, the
/// receiver and this machine's hub requests and home. A part that could not be read is the reason a call needing it is refused.
pub struct Ground {
  pub nodes: Result<NodeClient, String>,
  pub agency: Result<Agency, String>,
  pub owners: Result<Owners, String>,
  pub eye: Result<Eye, String>,
  pub receiver: Result<Receiver, String>,
  /// The agent screens are watched with.
  pub watcher: Result<Watcher, String>,
  pub machine: Machine,
}

impl Ground {
  /// The services as the data root's configuration names them, each called under the unit's key where the data
  /// root holds one, else under its token.
  pub fn read(data_root: &Path) -> Self {
    let (nodes, owners) = services(data_root, unit_key(data_root));

    Self {
      nodes,
      agency: Agency::read(data_root),
      owners,
      eye: Eye::of_machine(data_root),
      receiver: Receiver::read(data_root),
      watcher: Config::read(&data_root.join("env/node.toml"))
        .map(|config| Watcher::screen(&config.gateway.address, data_root)),
      machine: Machine::local(),
    }
  }

  fn unrooted() -> Self {
    let why = "the call's environment names no BMO_DATA_DIR".to_owned();

    Self {
      nodes: Err(why.clone()),
      agency: Err(why.clone()),
      owners: Err(why.clone()),
      eye: Err(why.clone()),
      receiver: Err(why.clone()),
      watcher: Err(why),
      machine: Machine::local(),
    }
  }
}

/// The call this process was handed, answered on standard output.
pub async fn run_call() -> ExitCode {
  node_exec_tool::call::run_call(async |handed: Handed, data_root| {
    let ground = data_root.map_or_else(Ground::unrooted, Ground::read);

    answer(&handed, &ground).await
  })
  .await
}

/// The entry asked for, answered over `ground`: the node named, the caller judged on it and named, then the
/// node read and the request sent to its PC.
pub async fn answer(handed: &Handed, ground: &Ground) -> Answer {
  let started = Instant::now();

  if handed.entry == NEWS_ENTRY {
    return standing::news(handed, ground).await;
  }

  if handed.entry != ENTRY {
    return Answer::refusal(format!("this executable holds no entry {}", handed.entry));
  }

  let asked = match serde_json::from_value::<Ask>(handed.arguments.clone()) {
    Ok(asked) if asked.actions.is_empty() => {
      return Answer::refusal("actions names at least one action");
    }
    Ok(asked) => asked,
    Err(why) => return Answer::refusal(format!("the arguments are not the shape this tool takes: {why}")),
  };
  let agency = ground.agency.as_ref();
  let node = match named_node(asked.node.as_deref(), asked.account.as_ref(), agency).await {
    Ok(node) => node,
    Err(why) => return Answer::refusal(why),
  };

  let reached = match judge(&handed.session, &node, agency, ground.owners.as_ref()).await {
    Ok(reached) => reached,
    Err(why) => return Answer::refusal(why),
  };

  let controller = match named(&handed.session, agency).await {
    Ok(controller) => controller,
    Err(why) => return Answer::refusal(why),
  };
  let said = Said {
    role: controller.role,
    account: &reached.account,
    receiver: ground.receiver.as_ref(),
    owners: ground.owners.as_ref(),
  };
  let actions = match said.checked(&asked.actions).await {
    Ok(actions) => actions,
    Err(why) => return Answer::refusal(why),
  };

  let asked = Ask { actions, ..asked };
  let wanted = Wanted {
    reads_pictures: handed.session.labels.reads.iter().any(|one| one == "image"),
    question: asked.question.as_deref(),
  };

  let done = asked.actions.iter().any(|action| action["kind"] == "done");
  let mut answer = sent(&node, &asked, &controller, &wanted, ground, started).await;

  // A call that gives the window up ends the watching, however the PC took it.
  if done && let Ok(nodes) = &ground.nodes {
    match standing::close(nodes, &node, &controller.key).await {
      Ok(Some(news)) => with(&mut answer, "news", news),
      Ok(None) => {}
      Err(why) => with(&mut answer, "news", format!("The watching could not be ended: {why}.")),
    }
  }

  answer
}

/// Adds `value` to the answer under `key`, among what a program reads and in the text.
fn with(answer: &mut Answer, key: &str, value: String) {
  match &mut answer.structured {
    Some(Value::Object(structured)) => {
      structured.insert(key.to_owned(), Value::String(value));

      if let Some(text) = answer.content.first_mut() {
        text["text"] = Value::String(Value::Object(structured.clone()).to_string());
      }
    }
    _ => answer.content.push(json!({ "type": "text", "text": value })),
  }
}

/// The request sent to the PC of `node`, and its answer. A PC that holds no engine, or an older one, has this one
/// laid and is asked once more.
async fn sent(
  node: &str,
  asked: &Ask,
  controller: &Controller,
  wanted: &Wanted<'_>,
  ground: &Ground,
  started: Instant,
) -> Answer {
  let nodes = match &ground.nodes {
    Ok(nodes) => nodes,
    Err(why) => return Answer::refusal(format!("the node service cannot be reached: {why}")),
  };
  let target = match nodes.target(node).await {
    Ok(target) => target,
    Err(why) => return Answer::refusal(format!("the node {node} could not be read: {why}")),
  };
  let road = match Road::of(node, target) {
    Ok(road) => road,
    Err(why) => return Answer::refusal(why),
  };
  let engine = engine::wanted(&ground.machine, &road, nodes).await;
  let version = engine.as_ref().ok().map(|engine| engine.version().to_owned());
  let mut request = json!({
    "version": VERSION,
    "controller": controller,
    "actions": asked.actions,
    "waitMs": asked.wait_ms(),
  });

  // A window that reports no controls is searched in its picture, which the PC sends on this word.
  if asked.question.is_some() {
    request["wholeIfNoControls"] = json!(true);
  }

  if let Ok(engine) = &engine {
    request["engine"] = json!(engine.version());
  }

  let mut watching = request.clone();
  let request = request.to_string();
  let asking = Instant::now();
  let mut answered = match answered(&road, nodes, node, &request, asked.deadline(), ground).await {
    Ok(answered) => answered,
    Err(why) => return Answer::refusal(why),
  };

  if lacks_engine(&answered) {
    let engine = match engine {
      Ok(engine) => engine,
      Err(why) => {
        return Answer::refusal(format!(
          "The PC {node} holds no control engine that answers, and none could be laid: {why}."
        ));
      }
    };
    let laid = tokio::time::timeout(LAY_WAIT, engine.lay(&ground.machine, &road, node))
      .await
      .unwrap_or_else(|_| Err("it was not done in time".to_owned()));

    if let Err(why) = laid {
      return Answer::refusal(format!("The control engine could not be laid on the PC {node}: {why}."));
    }

    answered = match self::answered(&road, nodes, node, &request, asked.deadline(), ground).await {
      Ok(answered) => answered,
      Err(why) => return Answer::refusal(why),
    };

    // An agent not yet updated says so though the version is laid: it looks for the relay under a former name.
    if answered.get("code").and_then(Value::as_str) == Some("engine-absent") {
      let copied = tokio::time::timeout(LAY_WAIT, engine.copy_former(&ground.machine, &road, node))
        .await
        .unwrap_or_else(|_| Err("it was not done in time".to_owned()));

      match copied {
        Ok(true) => {
          answered = match self::answered(&road, nodes, node, &request, asked.deadline(), ground).await {
            Ok(answered) => answered,
            Err(why) => return Answer::refusal(why),
          };
        }
        Ok(false) => {}
        Err(why) => {
          return Answer::refusal(format!("The control engine could not be laid on the PC {node}: {why}."));
        }
      }
    }

    if lacks_engine(&answered) {
      let said = answered.get("message").and_then(Value::as_str).unwrap_or_default();

      return Answer::refusal(format!(
        "The control engine was laid on the PC {node}, which still answers without it, and nothing was done: \
         {said}"
      ));
    }
  }

  let took = answered.entry("took").or_insert_with(|| json!({}));
  took["before"] = json!(millis(asking - started));
  took["pc"] = json!(millis(asking.elapsed()));

  if let Some(goal) = &asked.live {
    watching["actions"] = json!([]);
    watching["live"] = json!({ "width": LIVE_WIDTH });

    let pc = Watch {
      road: &road,
      nodes,
      node,
      request: watching.to_string(),
      goal: &goal.goal,
      wait: Duration::from_millis(asked.wait_ms()) + MARGIN,
    };
    // Two models would look at one screen: the standing watching's looks wait for the goal's.
    let paused = standing::pause(nodes, node, &controller.key).await;

    answered = watched(answered, pc, ground).await;
    drop(paused);
  }

  let done = asked.actions.iter().any(|action| action["kind"] == "done");

  // A window chosen is a PC in use, whatever came of the actions.
  if !done
    && answered.get("window").is_some_and(Value::is_object)
    && let Some(why) = standing::open(nodes, node, controller, version).await
  {
    answered = noted(
      answered,
      format!("Changes on the screen are not watched for: {}.", why.trim_end_matches('.')),
    );
  }

  made(answered, wanted, ground.eye.as_ref()).await
}

/// The watching a call asks for.
struct Watch<'a> {
  road: &'a Road,
  nodes: &'a NodeClient,
  node: &'a str,
  /// The first line of the kept call.
  request: String,
  goal: &'a str,
  /// The longest the kept call is waited for to open.
  wait: Duration,
}

fn noted(mut answered: Map<String, Value>, note: String) -> Map<String, Value> {
  match answered.entry("notes").or_insert_with(|| json!([])) {
    Value::Array(notes) => notes.push(Value::String(note)),
    other => *other = json!([note]),
  }

  answered
}

/// The answer of a call that asks to watch, after its actions were answered `answered`: the PC's screen as the
/// watching left it, or, where it was not watched, `answered` with why.
async fn watched(answered: Map<String, Value>, pc: Watch<'_>, ground: &Ground) -> Map<String, Value> {
  if answered.get("ok") != Some(&Value::Bool(true)) {
    return answered;
  }

  if !answered.get("window").is_some_and(Value::is_object) {
    let note = "The screen was not watched: no window is chosen.".to_owned();

    return noted(answered, note);
  }

  let unwatched = |why: &str| format!("The screen was not watched: {}.", why.trim_end_matches('.'));
  let watcher = match &ground.watcher {
    Ok(watcher) => watcher,
    Err(why) => return noted(answered, unwatched(why)),
  };
  // Asked for by name, so a feature switched off is told too.
  let key = match watcher.ready().await {
    Ok(Some(key)) => key,
    Ok(None) => {
      let note = "Watching the screen is not set up here, so only the actions were done.".to_owned();

      return noted(answered, note);
    }
    Err(refused) => return noted(answered, unwatched(&refused.why)),
  };
  let started = Instant::now();
  let opening = pc.road.open(&ground.machine, pc.nodes, pc.node, &pc.request);
  let talk = match tokio::time::timeout(pc.wait, opening).await {
    Ok(Ok(talk)) => talk,
    Ok(Err(why)) => {
      return noted(answered, format!("The screen was not watched: {}", pc.road.unanswered(pc.node, why)));
    }
    Err(_) => return noted(answered, "The screen was not watched: the PC did not answer.".to_owned()),
  };
  let windows = answered.get("windows").cloned().unwrap_or_default();
  let watched = live::watch(talk, watcher, &key, pc.goal, &windows).await;
  let Some(last) = watched.last else {
    return noted(answered, watched.note);
  };

  joined(answered, last, watched.note, watched.looks, watched.look_ms, millis(started.elapsed()))
}

/// The watching's last answer, with what the actions' answer alone tells and both of their notes.
fn joined(
  mut first: Map<String, Value>,
  mut last: Map<String, Value>,
  note: String,
  looks: u64,
  look_ms: u64,
  ms: u64,
) -> Map<String, Value> {
  let mut notes: Vec<Value> = [&mut first, &mut last]
    .iter_mut()
    .filter_map(|answer| answer.remove("notes"))
    .flat_map(|notes| notes.as_array().cloned().unwrap_or_default())
    .collect();
  notes.push(Value::String(note));

  // The PC sends a caller what it has not been sent, so the pictures of the actions' answer are not sent again.
  if first["window"]["id"] == last["window"]["id"]
    && !last.contains_key("whole")
    && let Some(whole) = first.remove("whole")
  {
    last.insert("whole".to_owned(), whole);

    let mut changes = first
      .remove("changes")
      .and_then(|changes| changes.as_array().cloned())
      .unwrap_or_default();

    changes.extend(
      last
        .remove("changes")
        .and_then(|changes| changes.as_array().cloned())
        .unwrap_or_default(),
    );
    last.insert("changes".to_owned(), Value::Array(changes));
    notes.push(json!(
      "The whole picture of the window is from before the watching; the changes follow it."
    ));
  }

  let pc = last.remove("took").unwrap_or_default();
  let mut took = first.remove("took").unwrap_or_else(|| json!({}));
  took["live"] = json!({
    "ms": ms,
    "looks": looks,
    "lookMs": look_ms,
    "frames": pc["live"]["frames"],
    "actions": pc["live"]["actions"],
  });

  for kept in ["did", "opened"] {
    if let Some(value) = first.remove(kept) {
      last.insert(kept.to_owned(), value);
    }
  }

  last.insert("took".to_owned(), took);
  last.insert("notes".to_owned(), Value::Array(notes));
  last
}

pub(crate) fn millis(spent: Duration) -> u64 {
  u64::try_from(spent.as_millis()).unwrap_or(u64::MAX)
}

/// The line the PC answered `request` with, read; or why there is none, as the caller reads it.
async fn answered(
  road: &Road,
  nodes: &NodeClient,
  node: &str,
  request: &str,
  wait: Duration,
  ground: &Ground,
) -> Result<Map<String, Value>, String> {
  let line = road
    .ask(&ground.machine, nodes, node, request, wait)
    .await
    .map_err(|why| road.unanswered(node, why))?;

  match serde_json::from_str::<Value>(&line) {
    Ok(Value::Object(answered)) => Ok(answered),
    _ => Err(road.unanswered(node, Unanswered::Ended("the answer does not read".into()))),
  }
}

/// Whether the PC did nothing for want of an engine of the version asked.
fn lacks_engine(answered: &Map<String, Value>) -> bool {
  matches!(answered.get("code").and_then(Value::as_str), Some("engine-absent" | "engine-outdated"))
}
