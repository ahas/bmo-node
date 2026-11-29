//! A peer of the tool stopped in the middle of the work and started again: a hub stopped while a command
//! runs is said as a command with no known end, with what it said before; a call while the hub is down is the
//! hub not answering; and the hub started again on the same address runs the next call. Agency stopped lets
//! nobody through, the administrator included, and started again lets the node's owners through once more. Each call
//! is a fresh process of the tool's, so nothing of a stopped peer is held from one call to the next.

use std::net::SocketAddr;

use bmo_node_client::nodes::LoginShell;
use node_exec_tool::answer;
use node_exec_tool::caller::{Agency, Caller, judge};
use serde_json::json;

use super::{
  ADMINISTRATOR_ACCOUNT, administered, frame, handed, held_hub, hub_target, out, owned, serve_at, session,
};

#[tokio::test]
async fn a_hub_stopped_in_the_middle_of_a_command_and_started_again_runs_the_next_call() {
  let stood = owned().await;
  let held = held_hub(frame("started", json!({ "id": "c1" })) + &out("stdout", b"step one\n", 0)).await;
  let target = hub_target("pc-four", &held.url, "agent_w", LoginShell::Powershell);

  stood.world.targets.lock().unwrap().insert("pc-four".into(), target);

  let asked = handed("pc-agent", &[], json!({ "node": "pc-four", "command": "uptime" }));
  let (stop, streaming) = (held.stop, held.streaming);
  let stopping = async move {
    streaming.await.unwrap();
    stop.send(()).unwrap();
  };
  let (cut, ()) = tokio::join!(answer(&asked, &stood.ground), stopping);

  assert!(cut.is_error);
  assert_eq!(
    cut.text(),
    "The command on pc-four has no known end: the hub's stream broke off.\n--- stdout before that\nstep one\n"
  );

  let down = answer(&asked, &stood.ground).await;

  assert!(down.is_error);
  assert!(
    down
      .text()
      .starts_with("The command on pc-four has no known end: the hub did not answer:"),
    "{}",
    down.text()
  );

  *stood.world.frames.lock().unwrap() = vec![
    frame("started", json!({ "id": "c2" })),
    out("stdout", b"step two\n", 0),
    frame("exit", json!({ "code": 0, "signal": null, "canceled": false })),
  ];
  let (_, again) = serve_at(&stood.world, held.addr).await;
  let ran = answer(&asked, &stood.ground).await;

  again.abort();
  assert!(!ran.is_error, "{}", ran.text());
  assert_eq!(ran.structured.as_ref().unwrap()["stdout"], json!("step two\n"));
  assert_eq!(ran.structured.as_ref().unwrap()["exitCode"], json!(0));
}

#[tokio::test]
async fn agency_stopped_lets_nobody_through_the_administrator_included_and_started_again_lets_the_owners_in()
 {
  let stood = administered().await;
  let (addr, agency) = serve_at(&stood.world, SocketAddr::from(([127, 0, 0, 1], 0))).await;
  let url = format!("http://{addr}");
  let owner = session("pc-agent", &[]);
  let administrator = session("house", &["node.admin"]);

  agency.abort();
  assert!(agency.await.unwrap_err().is_cancelled());

  for caller in [&owner, &administrator] {
    let refused = judge(caller, "pc-four", Ok(&Agency::new(&url, "token"))).await.unwrap_err();

    assert!(
      refused.starts_with(
        "Whether this session reaches node pc-four could not be read, so nobody is let through: agency did not \
         answer:"
      ),
      "{refused}"
    );
  }

  let (_, again) = serve_at(&stood.world, addr).await;
  let owner_in = judge(&owner, "pc-four", Ok(&Agency::new(&url, "token")))
    .await
    .map(|reached| reached.caller);
  let administrator_in = judge(&administrator, "pc-four", Ok(&Agency::new(&url, "token")))
    .await
    .map(|reached| reached.caller);

  again.abort();
  assert_eq!(owner_in, Ok(Caller::Owner("4".into())));
  assert_eq!(administrator_in, Ok(Caller::Owner(ADMINISTRATOR_ACCOUNT.into())));
}
