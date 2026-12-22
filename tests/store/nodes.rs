//! The node list and the hubs: registering, changing and removing a node, the refusals, the agents a hub
//! adds and removes, a check written to its row, every node read with its hub, and whose each node is.

use policy::node_states::NodeState;
use policy::nodes::{NodeKind, Ownership, PersonalCallers};
use store::Store;
use store::nodes::{Checked, NodeChanges, SshLogin, agent_node_name};

use crate::store::scratch;

fn login(host: &str) -> SshLogin {
  SshLogin::new(host, "someone")
}

fn code(error: store::StoreError) -> &'static str {
  error.refusal().map(|refusal| refusal.code.as_str()).unwrap_or("not a refusal")
}

#[test]
fn an_ssh_node_is_registered_last_with_its_defaults() {
  let scratch = scratch();
  let store = &scratch.store;
  let first = store.add_node("lab", None, None, login("192.0.2.4")).unwrap();
  let second = store
    .add_node(
      "box",
      Some(" The box "),
      Some("song+voice".into()),
      SshLogin {
        port: 2222,
        key_path: Some("~/.ssh/node".into()),
        shell: "powershell".into(),
        ..login("box.example")
      },
    )
    .unwrap();

  assert_eq!(first.label, "lab");
  assert_eq!((first.kind, first.ssh_port(), first.shell.as_str()), (NodeKind::Ssh, 22, "posix"));
  assert_eq!(first.state, NodeState::Unknown);
  assert_eq!(first.credential(), None);
  assert_eq!(first.address(), "someone@192.0.2.4");
  assert_eq!(second.label, "The box");
  assert_eq!(second.services(), ["song", "voice"]);
  assert_eq!(second.address(), "someone@box.example:2222 (PowerShell)");
  assert_eq!(second.credential(), Some("~/.ssh/node"));
  assert!(second.position > first.position);
  assert_eq!(
    store.nodes().unwrap().iter().map(|node| node.name.as_str()).collect::<Vec<_>>(),
    ["lab", "box"]
  );
}

#[test]
fn what_the_table_does_not_take_is_refused_and_nothing_is_written() {
  let scratch = scratch();
  let store = &scratch.store;

  store.add_node("lab", None, None, login("192.0.2.4")).unwrap();

  assert_eq!(code(store.add_node("lab", None, None, login("192.0.2.5")).unwrap_err()), "conflict");
  assert_eq!(code(store.add_node("Lab_1", None, None, login("192.0.2.5")).unwrap_err()), "name-rule");
  assert_eq!(code(store.add_node(&"a".repeat(33), None, None, login("h")).unwrap_err()), "name-rule");
  for refused in [
    SshLogin {
      port: 0,
      ..login("h")
    },
    SshLogin {
      port: 65_536,
      ..login("h")
    },
    SshLogin {
      shell: "cmd".into(),
      ..login("h")
    },
    SshLogin {
      host: "two words".into(),
      ..login("h")
    },
    SshLogin {
      user: " ".into(),
      ..login("h")
    },
  ] {
    assert_eq!(code(store.add_node("other", None, None, refused).unwrap_err()), "bad-field");
  }
  assert_eq!(
    code(store.add_node("other", Some("two\nlines"), None, login("h")).unwrap_err()),
    "bad-field"
  );
  assert_eq!(
    code(store.add_node("other", Some(&"x".repeat(49)), None, login("h")).unwrap_err()),
    "bad-field"
  );
  assert_eq!(
    code(store.add_node("other", None, Some("Voice".into()), login("h")).unwrap_err()),
    "bad-field"
  );
  assert_eq!(store.nodes().unwrap().len(), 1);
}

#[test]
fn a_changed_login_forgets_the_last_check_and_a_new_label_does_not() {
  let scratch = scratch();
  let store = &scratch.store;
  let checked = Checked {
    state: NodeState::Connected,
    detail: None,
    at: 1_000,
  };

  store.add_node("lab", None, Some("voice".into()), login("192.0.2.4")).unwrap();
  store.record_check("lab", &checked).unwrap();

  let relabelled = store
    .update_node(
      "lab",
      NodeChanges {
        label: Some("Lab".into()),
        role: Some(None),
        ..NodeChanges::default()
      },
    )
    .unwrap();

  assert_eq!((relabelled.label.as_str(), relabelled.role.as_deref()), ("Lab", None));
  assert_eq!((relabelled.state, relabelled.connected_at), (NodeState::Connected, Some(1_000)));

  let moved = store
    .update_node(
      "lab",
      NodeChanges {
        port: Some(2200),
        key_path: Some(Some("~/.ssh/lab".into())),
        ..NodeChanges::default()
      },
    )
    .unwrap();

  assert_eq!((moved.ssh_port(), moved.key_path.as_deref()), (2200, Some("~/.ssh/lab")));
  assert_eq!((moved.state, moved.checked_at, moved.connected_at), (NodeState::Unknown, None, None));

  let cleared = store
    .update_node(
      "lab",
      NodeChanges {
        key_path: Some(None),
        ..NodeChanges::default()
      },
    )
    .unwrap();

  assert_eq!(cleared.key_path, None);
  assert_eq!(code(store.update_node("gone", NodeChanges::default()).unwrap_err()), "not-found");
  assert_eq!(
    code(
      store
        .update_node(
          "lab",
          NodeChanges {
            port: Some(70_000),
            ..NodeChanges::default()
          }
        )
        .unwrap_err()
    ),
    "bad-field"
  );
}

#[test]
fn a_node_removed_is_gone_and_a_name_not_listed_is_no_removal() {
  let scratch = scratch();
  let store = &scratch.store;

  store.add_node("lab", None, None, login("192.0.2.4")).unwrap();

  assert!(store.node_exists("lab").unwrap());
  assert!(store.remove_node("lab").unwrap());
  assert!(!store.remove_node("lab").unwrap());
  assert_eq!(store.node("lab").unwrap(), None);
}

// A person's removal of a hub node records its agent beside its hub, is told once, and lifts only on a hand
// registration (docs/nodes.md, 「What a node is」).
#[test]
fn a_removed_hub_agent_is_recorded_told_once_and_lifted_by_a_hand_registration() {
  let scratch = scratch();
  let store = &scratch.store;
  let hub = "http://hub.example:8791";

  store.add_hub(hub, "~/hub.env", None).unwrap();
  store.add_agent(hub, "box").unwrap();
  assert_eq!(store.removed_agent(hub, "box").unwrap(), None);

  assert!(store.remove_node("box").unwrap());
  assert_eq!(store.removed_agent(hub, "box").unwrap(), Some(true));
  assert_eq!(store.removed_agent(hub, "box").unwrap(), Some(false));
  // The record belongs to its hub: the same agent name elsewhere stands free.
  assert_eq!(store.removed_agent("http://other.example", "box").unwrap(), None);

  store.add_hub_node("back", None, None, hub, "box").unwrap();
  assert_eq!(store.removed_agent(hub, "box").unwrap(), None);

  // Removing it again records afresh, so the first look after it is told once again.
  assert!(store.remove_node("back").unwrap());
  assert_eq!(store.removed_agent(hub, "box").unwrap(), Some(true));
}

// Only the removal of a hub node records an agent: an ssh node's removal and an agent its hub names
// departed leave nothing behind (docs/nodes.md, 「What a node is」).
#[test]
fn only_a_person_s_removal_of_a_hub_node_records_its_agent() {
  let scratch = scratch();
  let store = &scratch.store;
  let hub = "http://hub.example:8791";

  store.add_hub(hub, "~/hub.env", None).unwrap();
  store.add_node("pc", None, None, login("192.0.2.4")).unwrap();
  assert!(store.remove_node("pc").unwrap());
  store.add_agent(hub, "box").unwrap();
  assert!(store.remove_agent(hub, "box").unwrap());

  let held: i64 = rusqlite::Connection::open(scratch.dir.path().join("node/node.db"))
    .unwrap()
    .query_row("SELECT COUNT(*) FROM removed_hub_agents", [], |row| row.get(0))
    .unwrap();

  assert_eq!(held, 0);
}

#[test]
fn an_attached_agent_becomes_a_hub_node_read_with_its_hub_once() {
  let scratch = scratch();
  let store = &scratch.store;
  let hub = store.add_hub("http://hub.example:8791/", "~/hub.env", Some("Lab hub")).unwrap();

  assert_eq!(hub.url, "http://hub.example:8791");
  assert_eq!(hub.label.as_deref(), Some("Lab hub"));
  assert!(store.add_agent(&hub.url, "Lab Box").unwrap());
  assert!(!store.add_agent(&hub.url, "Lab Box").unwrap());
  assert!(store.add_agent("http://other.example", "lab box").unwrap());

  let nodes = store.nodes().unwrap();
  let hub_node = &nodes[0];

  assert_eq!(
    (hub_node.name.as_str(), hub_node.label.as_str(), hub_node.kind),
    ("lab-box", "Lab Box", NodeKind::Hub)
  );
  assert_eq!(hub_node.hub_id, Some(hub.id));
  assert_eq!(hub_node.token_file.as_deref(), Some("~/hub.env"));
  assert_eq!(hub_node.credential(), Some("~/hub.env"));
  assert_eq!(hub_node.address(), "Lab Box @ http://hub.example:8791");
  assert_eq!(nodes[1].name, "lab-box-2");
  assert_eq!(
    (nodes[1].hub_id, nodes[1].token_file.as_deref()),
    (None, None),
    "a hub not listed has neither"
  );
  assert_eq!(
    code(
      store
        .update_node(
          "lab-box",
          NodeChanges {
            host: Some("h".into()),
            ..NodeChanges::default()
          }
        )
        .unwrap_err()
    ),
    "bad-field"
  );
  assert!(store.remove_agent(&hub.url, "Lab Box").unwrap());
  assert!(!store.remove_agent(&hub.url, "Lab Box").unwrap());
}

#[test]
fn an_agent_whose_name_is_taken_gets_the_next_free_one() {
  let store = Store::in_memory().unwrap();

  store.add_node("alpha", None, None, login("192.0.2.82")).unwrap();
  store.add_agent(store::HUB_SEED.0, "alpha").unwrap();
  store.add_agent(store::HUB_SEED.0, "ALPHA").unwrap();

  assert_eq!(store.node("alpha-3").unwrap().unwrap().agent.as_deref(), Some("ALPHA"));
}

// A hub node is reached by its own name, or by the name its hub knows its agent by where no node bears that name
// (docs/api.md, 「Runs」); a name two agents share, or none, reaches nothing.
#[test]
fn a_hub_node_is_reached_by_its_agent_s_name_where_no_node_bears_it() {
  let scratch = scratch();
  let store = &scratch.store;
  let hub = store.add_hub("http://hub.example", "~/hub.env", None).unwrap();

  store.add_agent(&hub.url, "lab_box").unwrap();
  assert_eq!(
    store.node_or_agent("lab-box").unwrap().map(|node| node.name),
    Some("lab-box".to_owned())
  );
  assert_eq!(
    store.node_or_agent("lab_box").unwrap().map(|node| node.name),
    Some("lab-box".to_owned())
  );
  assert!(store.node_or_agent("other_box").unwrap().is_none());

  store.add_agent("http://other.example", "lab_box").unwrap();
  assert!(
    store.node_or_agent("lab_box").unwrap().is_none(),
    "two nodes stand for agents of that name"
  );
}

#[test]
fn an_agent_s_name_is_held_to_the_node_name_rule() {
  assert_eq!(agent_node_name("lab_box"), "lab-box");
  assert_eq!(agent_node_name("node2.lab.local"), "node2-lab-local");
  assert_eq!(agent_node_name("a_-b"), "a--b");
  assert_eq!(agent_node_name("--Lab  Box!!"), "lab-box");
  assert_eq!(agent_node_name("!!!"), "jake");
  assert_eq!(agent_node_name(&"a".repeat(40)).len(), 32);
}

#[test]
fn a_hub_is_listed_once_and_removed_with_every_node_reached_through_it() {
  let scratch = scratch();
  let store = &scratch.store;

  let hub = store.add_hub("http://hub.example", "~/hub.env", None).unwrap();

  assert_eq!(code(store.add_hub("http://hub.example/", "~/other.env", None).unwrap_err()), "conflict");
  assert_eq!(code(store.add_hub("ftp://hub.example", "~/hub.env", None).unwrap_err()), "bad-field");
  assert_eq!(store.hub_at("http://hub.example/").unwrap().map(|found| found.id), Some(hub.id));
  store.add_agent("http://hub.example", "one").unwrap();
  store.add_agent("http://hub.example", "two").unwrap();
  store.add_node("lab", None, None, login("192.0.2.4")).unwrap();

  let removed = store.remove_hub(hub.id).unwrap().unwrap();

  assert_eq!(
    (removed.url.as_str(), removed.removed),
    ("http://hub.example", vec!["one".to_owned(), "two".to_owned()])
  );
  assert_eq!(store.remove_hub(hub.id).unwrap(), None);
  assert_eq!(store.nodes().unwrap().len(), 1);

  let again = store.add_hub("http://hub.example", "~/hub.env", None).unwrap();

  assert!(again.id > hub.id, "an id once used is never given again");
}

#[test]
fn a_check_is_written_and_the_last_connection_stands_until_another_moves_it() {
  let scratch = scratch();
  let store = &scratch.store;

  store.add_node("lab", None, None, login("192.0.2.4")).unwrap();
  store
    .record_check(
      "lab",
      &Checked {
        state: NodeState::Connected,
        detail: None,
        at: 100,
      },
    )
    .unwrap();
  store
    .record_check(
      "lab",
      &Checked {
        state: NodeState::Unreachable,
        detail: Some("Connection timed out".into()),
        at: 200,
      },
    )
    .unwrap();
  store
    .record_check(
      "gone",
      &Checked {
        state: NodeState::Connected,
        detail: None,
        at: 300,
      },
    )
    .unwrap();

  let node = store.node("lab").unwrap().unwrap();

  assert_eq!(node.state, NodeState::Unreachable);
  assert_eq!(node.detail.as_deref(), Some("Connection timed out"));
  assert_eq!((node.checked_at, node.connected_at), (Some(200), Some(100)));
  assert!(!store.node_exists("gone").unwrap());
}

/// Whose a node is, as the store holds it.
fn owned(node: &store::nodes::Node) -> (Ownership, Option<&str>) {
  (node.ownership, node.account.as_deref())
}

#[test]
fn a_person_s_machine_joins_personal_with_its_account_and_every_other_node_joins_shared() {
  let scratch = scratch();
  let store = &scratch.store;

  for agent in ["u60", "u1-cdd7da85", "u07", "u-laptop", "user5", "lab"] {
    store.add_agent("http://hub.example", agent).unwrap();
  }
  store.add_node("box", None, None, login("192.0.2.4")).unwrap();

  let nodes = store.nodes().unwrap();

  assert_eq!(
    nodes.iter().map(owned).collect::<Vec<_>>(),
    [
      (Ownership::Personal, Some("60")),
      (Ownership::Personal, Some("1")),
      (Ownership::Shared, None),
      (Ownership::Shared, None),
      (Ownership::Shared, None),
      (Ownership::Shared, None),
      (Ownership::Shared, None),
    ]
  );
}

#[test]
fn a_person_s_machine_joins_with_the_personal_callers_and_a_listed_node_keeps_its_own() {
  let dir = tempfile::tempdir().unwrap();
  let callers =
    PersonalCallers::try_from(vec!["mail-reader".to_owned(), "desk-driver".to_owned()]).unwrap();
  let store = Store::open_in(dir.path()).unwrap().with_personal_callers(callers);
  let named = |name: &str| store.node(name).unwrap().unwrap().callers;

  store.add_agent("http://hub.example", "u60").unwrap();
  store.add_agent("http://hub.example", "lab").unwrap();

  assert_eq!(named("u60").as_deref(), Some("desk-driver+mail-reader"));
  assert_eq!(named("lab"), None, "a machine of the platform joins naming none");

  store.set_callers("u60", None).unwrap();
  store.add_agent("http://hub.example", "u60").unwrap();

  assert_eq!(named("u60"), None, "a node already listed keeps what the owner wrote");
}

#[test]
fn a_newly_declared_caller_is_offered_once_to_every_personal_node_listed() {
  let dir = tempfile::tempdir().unwrap();
  let callers = PersonalCallers::try_from(vec!["mail-reader".to_owned()]).unwrap();
  let store = Store::open_in(dir.path()).unwrap().with_personal_callers(callers);
  let named = |name: &str| store.node(name).unwrap().unwrap().callers;
  let declared = vec!["desk-driver".to_owned()];

  store.add_agent("http://hub.example", "u60").unwrap();
  store.add_agent("http://hub.example", "u61").unwrap();
  store.add_agent("http://hub.example", "lab").unwrap();
  store.set_callers("u61", None).unwrap();

  let written = store.offer_declared_callers(&declared).unwrap();

  assert_eq!(written.len(), 2);
  assert_eq!(named("u60").as_deref(), Some("mail-reader+desk-driver"));
  assert_eq!(named("u61").as_deref(), Some("desk-driver"));
  assert_eq!(named("lab"), None, "a machine of the platform is offered nothing");

  // Taken off by the owner, it stays off: the caller was offered once.
  store.set_callers("u60", Some("mail-reader".to_owned())).unwrap();

  assert!(store.offer_declared_callers(&declared).unwrap().is_empty());
  assert_eq!(named("u60").as_deref(), Some("mail-reader"));
}

#[test]
fn a_node_s_ownership_is_changed_and_a_shared_node_holds_no_account() {
  let scratch = scratch();
  let store = &scratch.store;
  let change = |name: &str, ownership: Option<Ownership>, account: Option<Option<&str>>| {
    store.update_node(
      name,
      NodeChanges {
        ownership,
        account: account.map(|account| account.map(str::to_owned)),
        ..NodeChanges::default()
      },
    )
  };

  store.add_agent("http://hub.example", "u60").unwrap();
  store.add_node("box", None, None, login("192.0.2.4")).unwrap();

  assert_eq!(owned(&change("u60", Some(Ownership::Shared), None).unwrap()), (Ownership::Shared, None));
  assert_eq!(
    owned(&change("u60", Some(Ownership::Personal), Some(Some("61"))).unwrap()),
    (Ownership::Personal, Some("61"))
  );
  assert_eq!(
    owned(&change("box", Some(Ownership::Personal), None).unwrap()),
    (Ownership::Personal, None),
    "an ssh node takes it as a hub node does, and a person's PC need not name its account"
  );
  assert_eq!(owned(&change("box", None, Some(Some("7"))).unwrap()), (Ownership::Personal, Some("7")));
  assert_eq!(owned(&change("box", None, Some(None)).unwrap()), (Ownership::Personal, None));

  for (name, ownership, account) in [
    ("u60", Some(Ownership::Shared), Some(Some("61"))),
    ("u60", None, Some(Some("007"))),
    ("u60", None, Some(Some("sixty"))),
  ] {
    assert_eq!(code(change(name, ownership, account).unwrap_err()), "bad-field", "{account:?}");
  }
  assert_eq!(owned(&store.node("u60").unwrap().unwrap()), (Ownership::Personal, Some("61")));
}

#[test]
fn the_monitor_reads_a_shared_node_and_a_personal_one_only_once_its_row_names_whose_it_is() {
  let scratch = scratch();
  let store = &scratch.store;
  let watched = |name: &str| store.node(name).unwrap().unwrap().monitored();
  let account = |account: Option<&str>| NodeChanges {
    account: Some(account.map(str::to_owned)),
    ..NodeChanges::default()
  };

  store.add_agent("http://hub.example", "lab").unwrap();
  store.add_agent("http://hub.example", "u60").unwrap();

  assert!(watched("lab"), "a machine of the platform is read");
  assert!(
    watched("u60"),
    "a person's PC is read where the row names its account, whichever account it is"
  );

  store.update_node("u60", account(None)).unwrap();

  assert!(
    !watched("u60"),
    "a personal node naming no account says whose machine it is to nobody, so nothing reads it"
  );
}

// Every object of a file as SQLite keeps it, and its version.
fn shape(path: &std::path::Path) -> (i64, Vec<(String, String)>) {
  let connection = rusqlite::Connection::open(path).unwrap();
  let version = connection.pragma_query_value(None, "user_version", |row| row.get(0)).unwrap();
  let objects = connection
    .prepare("SELECT name, COALESCE(sql, '') FROM sqlite_master WHERE name NOT LIKE 'sqlite_%' ORDER BY type, name")
    .unwrap()
    .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
    .unwrap()
    .collect::<rusqlite::Result<_>>()
    .unwrap();
  (version, objects)
}

#[test]
fn a_new_file_takes_the_baseline_whole_and_every_step_past_it() {
  let dir = tempfile::tempdir().unwrap();
  let opened = dir.path().join("opened.db");
  drop(Store::open(&opened).unwrap());
  let laid = dir.path().join("laid.db");
  rusqlite::Connection::open(&laid)
    .unwrap()
    .execute_batch(concat!(
      include_str!("../../crates/store/src/baseline.sql"),
      "ALTER TABLE nodes ADD COLUMN machine TEXT;",
      "ALTER TABLE nodes ADD COLUMN agent_kind TEXT NOT NULL DEFAULT 'installed';",
      "CREATE TABLE removed_hub_agents (hub_url TEXT NOT NULL, agent TEXT NOT NULL, removed_at INTEGER NOT \
       NULL, noticed_at INTEGER, PRIMARY KEY (hub_url, agent));",
      "PRAGMA user_version = 8;"
    ))
    .unwrap();

  assert_eq!(shape(&opened), shape(&laid));
  assert_eq!(shape(&opened).0, store::VERSION);
}

// Which kind of agent a node's row says it stands for, read straight off the file.
fn agent_kind(path: &std::path::Path, name: &str) -> String {
  rusqlite::Connection::open(path)
    .unwrap()
    .query_row("SELECT agent_kind FROM nodes WHERE name = ?1", [name], |row| row.get(0))
    .unwrap()
}

#[test]
fn an_install_at_the_baseline_takes_every_step_and_keeps_its_nodes() {
  let dir = tempfile::tempdir().unwrap();
  let path = dir.path().join("node.db");
  let connection = rusqlite::Connection::open(&path).unwrap();
  connection
    .execute_batch(concat!(include_str!("../../crates/store/src/baseline.sql"), "PRAGMA user_version = 5;"))
    .unwrap();
  connection
    .execute(
      "INSERT INTO nodes (name, label, kind, agent, hub_url, position, created_at, updated_at)
       VALUES ('n2', 'n2', 'hub', 'n2', 'http://hub.example', 0, 1, 1)",
      [],
    )
    .unwrap();
  drop(connection);

  let store = Store::open(&path).unwrap();
  store.set_agent_machine("http://hub.example", "n2", Some("pc-1")).unwrap();

  assert_eq!(store.node("n2").unwrap().unwrap().machine.as_deref(), Some("pc-1"));
  // A node listed before its hub ever said which kind of agent it stands for is read as an installed one.
  assert_eq!(agent_kind(&path, "n2"), "installed");
  store.set_agent_kind("http://hub.example", "n2", "desktop").unwrap();
  assert_eq!(agent_kind(&path, "n2"), "desktop");
  drop(store);
  assert_eq!(shape(&path).0, store::VERSION);
}

#[test]
fn an_install_at_this_build_s_version_is_read_as_it_stands() {
  let dir = tempfile::tempdir().unwrap();
  let path = dir.path().join("node.db");
  let store = Store::open(&path).unwrap();
  store.add_agent("http://hub.example", "n2").unwrap();
  drop(store);
  let before = shape(&path);

  let nodes = Store::open(&path).unwrap().nodes().unwrap();
  assert_eq!(nodes.len(), 1);
  assert_eq!(shape(&path), before);
}

#[test]
fn an_install_short_of_the_last_release_before_the_baseline_is_refused() {
  let dir = tempfile::tempdir().unwrap();
  let path = dir.path().join("node.db");
  drop(Store::open(&path).unwrap());
  rusqlite::Connection::open(&path)
    .unwrap()
    .execute_batch("PRAGMA user_version = 4;")
    .unwrap();

  let refused = Store::open(&path).err().expect("an older store is refused").to_string();
  assert!(refused.contains("version 4"), "{refused}");
  assert_eq!(shape(&path).0, 4);
}

// No two nodes read alike (docs/nodes.md, 「What a row holds」): a label another node is shown by or that is another
// node's name, and a name another node is shown by, is refused label-taken, case aside, naming that node.
#[test]
fn a_label_or_a_name_another_node_reads_alike_with_is_refused_naming_it() {
  let scratch = scratch();
  let store = &scratch.store;
  let relabel = |name: &str, label: &str| {
    store.update_node(
      name,
      NodeChanges {
        label: Some(label.into()),
        ..NodeChanges::default()
      },
    )
  };

  store.add_node("lab", Some("Lab Box"), None, login("192.0.2.4")).unwrap();
  store.add_node("desk", None, None, login("192.0.2.5")).unwrap();

  let taken = relabel("desk", "lab box").unwrap_err();
  let said = taken.refusal().unwrap().message.clone();

  assert_eq!(code(taken), "label-taken");
  assert!(
    said.contains("the node lab, shown as \"Lab Box\"") && said.contains("node set lab --label"),
    "{said}"
  );
  assert_eq!(code(relabel("desk", "LAB").unwrap_err()), "label-taken");
  assert_eq!(
    code(store.add_node("lab-box", Some("DESK"), None, login("192.0.2.6")).unwrap_err()),
    "label-taken"
  );
  relabel("desk", "Front").unwrap();
  assert_eq!(
    code(store.add_node("front", None, None, login("192.0.2.6")).unwrap_err()),
    "label-taken"
  );

  // A node renamed keeps the name every reference names it by, and may change the case of its own label.
  assert_eq!(relabel("lab", "LAB BOX").unwrap().name, "lab");
  assert!(store.node("lab").unwrap().is_some());
}

#[test]
fn a_role_reserves_a_node_for_one_service_or_several_on_either_connection_type() {
  let store = Store::in_memory().unwrap();

  assert_eq!(
    store
      .add_node("pc-node", None, Some("text".into()), login("192.0.2.82"))
      .unwrap()
      .role
      .as_deref(),
    Some("text")
  );
  store.add_agent(store::HUB_SEED.0, "agent_a").unwrap();
  assert_eq!(store.node("agent-a").unwrap().unwrap().role, None);

  let hub_node = store
    .update_node(
      "agent-a",
      NodeChanges {
        role: Some(Some("voice".into())),
        ..NodeChanges::default()
      },
    )
    .unwrap();

  assert_eq!((hub_node.role.as_deref(), hub_node.label.as_str()), (Some("voice"), "agent_a"));
  assert_eq!(
    store
      .update_node(
        "pc-node",
        NodeChanges {
          role: Some(None),
          ..NodeChanges::default()
        }
      )
      .unwrap()
      .role,
    None
  );
  assert_eq!(
    store
      .update_node(
        "pc-node",
        NodeChanges {
          label: Some("home".into()),
          ..NodeChanges::default()
        }
      )
      .unwrap()
      .role,
    None
  );

  for refused in ["Two Words", "text+"] {
    let error = store
      .update_node(
        "pc-node",
        NodeChanges {
          role: Some(Some(refused.into())),
          ..NodeChanges::default()
        },
      )
      .unwrap_err();

    assert_eq!(code(error), "bad-field", "{refused}");
  }
}

// A pass adding an agent whose name reads alike with another node's label names it apart and labels it by its name.
#[test]
fn an_agent_whose_name_another_node_is_shown_by_is_named_apart_and_labelled_by_its_name() {
  let scratch = scratch();
  let store = &scratch.store;

  store.add_node("lab", Some("Box"), None, login("192.0.2.4")).unwrap();
  store.add_agent("http://hub.example", "box").unwrap();

  let added = store.node("box-2").unwrap().unwrap();

  assert_eq!((added.label.as_str(), added.agent.as_deref()), ("box-2", Some("box")));
}

#[test]
fn a_row_holding_a_kind_or_shell_this_build_does_not_know_fails_to_read_naming_the_column_and_the_code() {
  let scratch = scratch();
  let store = &scratch.store;
  let database = scratch.dir.path().join("node/node.db");

  for (column, code) in [("kind", "boat"), ("shell", "fish")] {
    store.add_node("lab", None, None, login("192.0.2.4")).unwrap();
    rusqlite::Connection::open(&database)
      .unwrap()
      .execute(&format!("UPDATE nodes SET {column} = ?1 WHERE name = 'lab'"), [code])
      .unwrap();

    let said = store.node("lab").unwrap_err().to_string();

    assert!(said.contains(column) && said.contains(code), "{said}");
    rusqlite::Connection::open(&database).unwrap().execute("DELETE FROM nodes", []).unwrap();
  }
}
