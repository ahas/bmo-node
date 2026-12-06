//! A command that changes a machine runs as soon as its caller reaches the node (docs/tools.md, 「A command that
//! changes a machine」): reaching the node is the whole of the permission, so nobody is asked again, whether the
//! caller is the machine's own person's agent, a job at its item or the administrator designated onto it.

use node_exec_tool::answer;
use serde_json::json;

use super::{Stood, administered, frame, handed, owned, working};

// The hub's stream of a command that starts and ends cleanly.
fn ends_cleanly(stood: &Stood) {
  *stood.world.frames.lock().unwrap() = vec![
    frame("started", json!({ "id": "c1" })),
    frame("exit", json!({ "code": 0, "signal": null, "canceled": false })),
  ];
}

#[tokio::test]
async fn a_command_that_changes_the_machine_runs_at_once_and_asks_nobody() {
  let stood = owned().await;

  stood.world.supervisors.lock().unwrap().insert("job-run".into(), json!(4));
  ends_cleanly(&stood);

  for (caller, handed) in [
    (
      "the machine's own person's agent",
      handed("pc-agent", &[], json!({ "node": "pc-four", "command": "winget install Git.Git" })),
    ),
    (
      "a job at its item",
      working(
        "job-run",
        &[],
        json!({ "node": "pc-four", "command": "Stop-Process -Name chrome -Force" }),
      ),
    ),
  ] {
    let ran = answer(&handed, &stood.ground).await;

    assert!(!ran.is_error, "{caller}: {}", ran.text());
  }

  assert_eq!(stood.world.execs.lock().unwrap().len(), 2);
  assert!(stood.world.questions.lock().unwrap().is_empty(), "nobody is asked");
}

#[tokio::test]
async fn the_administrator_designated_onto_a_machine_runs_a_change_at_once_too() {
  let stood = administered().await;

  ends_cleanly(&stood);

  let ran = answer(
    &handed("house", &[], json!({ "node": "pc-four", "command": "shutdown /r /t 0" })),
    &stood.ground,
  )
  .await;

  assert!(!ran.is_error, "{}", ran.text());
  assert_eq!(stood.world.execs.lock().unwrap().len(), 1);
  assert!(stood.world.questions.lock().unwrap().is_empty(), "nobody is asked");
}

/// The call takes no approval any more: one still naming it is refused for the field it does not take, before the
/// node is reached, so a caller learns the command is to be called bare.
#[tokio::test]
async fn a_call_naming_an_approval_is_refused_for_the_field_and_runs_nothing() {
  let stood = owned().await;

  ends_cleanly(&stood);

  let refused = answer(
    &handed(
      "pc-agent",
      &[],
      json!({ "node": "pc-four", "command": "winget install Git.Git", "approval": 1 }),
    ),
    &stood.ground,
  )
  .await;

  assert!(refused.is_error && refused.text().contains("approval"), "{}", refused.text());
  assert!(stood.world.execs.lock().unwrap().is_empty());
}
