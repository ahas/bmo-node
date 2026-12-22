//! A Windows login and a hub node's fields as the store keeps them: the shell kept, carried in the node's
//! target and said beside its address, and a hub node taking a label and a role alone.

use node_check::Machine;
use node_server::views::target;
use policy::node_states::NodeState;
use serde_json::json;
use store::Store;
use store::nodes::{Checked, NodeChanges, SshLogin};

fn home() -> SshLogin {
  SshLogin {
    port: 2222,
    key_path: Some("~/.ssh/id_home".into()),
    ..SshLogin::new("192.0.2.82", "someone")
  }
}

fn code(error: store::StoreError) -> &'static str {
  error.refusal().map(|refusal| refusal.code.as_str()).unwrap_or("not a refusal")
}

#[test]
fn a_windows_login_is_kept_carried_in_its_target_said_beside_its_address_and_a_change_of_it_clears_the_check()
 {
  let store = Store::in_memory().unwrap();

  store.add_node("pc-node", None, None, home()).unwrap();
  store
    .record_check(
      "pc-node",
      &Checked {
        state: NodeState::Connected,
        detail: None,
        at: 100,
      },
    )
    .unwrap();

  let moved = store
    .update_node(
      "pc-node",
      NodeChanges {
        shell: Some("powershell".into()),
        user: Some("tester".into()),
        ..NodeChanges::default()
      },
    )
    .unwrap();

  assert_eq!(
    (moved.shell.as_str(), moved.state, moved.connected_at),
    ("powershell", NodeState::Unknown, None)
  );
  assert_eq!(
    serde_json::to_value(target(&moved, &Machine::new("ssh", "/srv/tester")).unwrap()).unwrap(),
    json!({
      "nodeName": "pc-node", "kind": "ssh", "role": null,
      "host": "192.0.2.82", "port": 2222, "user": "tester", "keyPath": "~/.ssh/id_home", "shell": "powershell",
      "sshOptions": ["BatchMode=yes", "StrictHostKeyChecking=accept-new", "LogLevel=ERROR", "ServerAliveInterval=15",
        "ServerAliveCountMax=3", "IdentitiesOnly=yes"],
      "sshArgs": [
        "-o", "BatchMode=yes", "-o", "StrictHostKeyChecking=accept-new", "-o", "LogLevel=ERROR",
        "-o", "ServerAliveInterval=15", "-o", "ServerAliveCountMax=3",
        "-o", "IdentitiesOnly=yes", "-i", "/srv/tester/.ssh/id_home", "-p", "2222", "tester@192.0.2.82",
      ],
      "hubId": null, "hubAddress": null, "hubTokenFile": null, "agentName": null,
    })
  );
  assert_eq!(moved.address(), "tester@192.0.2.82:2222 (PowerShell)");
  assert_eq!(
    code(
      store
        .update_node(
          "pc-node",
          NodeChanges {
            shell: Some("cmd".into()),
            ..NodeChanges::default()
          }
        )
        .unwrap_err()
    ),
    "bad-field"
  );

  store.add_agent(store::HUB_SEED.0, "agent_a").unwrap();
  assert_eq!(
    code(
      store
        .update_node(
          "agent-a",
          NodeChanges {
            shell: Some("powershell".into()),
            ..NodeChanges::default()
          }
        )
        .unwrap_err()
    ),
    "bad-field"
  );

  let relabelled = store
    .update_node(
      "agent-a",
      NodeChanges {
        label: Some("WSL".into()),
        ..NodeChanges::default()
      },
    )
    .unwrap();

  assert_eq!((relabelled.label.as_str(), relabelled.agent.as_deref()), ("WSL", Some("agent_a")));
  assert_eq!(
    code(
      store
        .update_node(
          "nobody",
          NodeChanges {
            label: Some("x".into()),
            ..NodeChanges::default()
          }
        )
        .unwrap_err()
    ),
    "not-found"
  );
  assert_eq!(code(store.add_node("blank", Some("  "), None, home()).unwrap_err()), "bad-field");
  assert_eq!(store.add_node("desk", None, None, home()).unwrap().label, "desk");
}
