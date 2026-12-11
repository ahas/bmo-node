//! The node verbs read from their arguments: nothing lists, each of list, show, add, set and remove reads its own
//! fields, a removal is confirmed by the name written again, and what makes no sense is refused before anything is
//! written.

use clap::Parser;
use node_server::cli::{NodeCommand, NodesArgs};
use node_server::hub_nodes::HubNode;
use policy::nodes::Ownership;
use store::nodes::{NodeChanges, SshLogin};

fn command(args: &[&str]) -> Result<NodeCommand, String> {
  let args = NodesArgs::try_parse_from(std::iter::once("node").chain(args.iter().copied()))
    .map_err(|why| why.to_string())?;

  args.command()
}

fn login(host: &str, user: &str, port: i64) -> SshLogin {
  SshLogin {
    port,
    ..SshLogin::new(host, user)
  }
}

#[test]
fn nothing_lists_and_each_verb_reads_its_own_fields() {
  assert_eq!(command(&[]), Ok(NodeCommand::List));
  assert_eq!(command(&["list"]), Ok(NodeCommand::List));
  assert_eq!(command(&["show", "pc-node"]), Ok(NodeCommand::Show("pc-node".into())));
  assert_eq!(
    command(&[
      "add",
      "pc-node",
      "--ssh",
      "someone@192.0.2.82",
      "--port",
      "2222",
      "--key",
      "~/.ssh/id_home",
      "--label",
      "home pc"
    ]),
    Ok(NodeCommand::Add {
      name: "pc-node".into(),
      label: Some("home pc".into()),
      role: None,
      login: SshLogin {
        key_path: Some("~/.ssh/id_home".into()),
        ..login("192.0.2.82", "someone", 2222)
      },
    })
  );
  assert!(matches!(
    command(&["add", "gpu-box", "--ssh", "me@box", "--role", "text"]),
    Ok(NodeCommand::Add { role: Some(role), .. }) if role == "text"
  ));
  assert_eq!(
    command(&["set", "n2", "--role", "none"]),
    Ok(NodeCommand::Set {
      name: "n2".into(),
      changes: NodeChanges {
        role: Some(None),
        ..NodeChanges::default()
      },
      callers: None,
    })
  );
  assert_eq!(
    command(&["set", "pc-four", "--callers", "desk-driver"]),
    Ok(NodeCommand::Set {
      name: "pc-four".into(),
      changes: NodeChanges::default(),
      callers: Some(Some("desk-driver".into())),
    })
  );
  assert_eq!(
    command(&["set", "u60", "--ownership", "personal", "--account", "61"]),
    Ok(NodeCommand::Set {
      name: "u60".into(),
      changes: NodeChanges {
        ownership: Some(Ownership::Personal),
        account: Some(Some("61".into())),
        ..NodeChanges::default()
      },
      callers: None,
    })
  );
  assert_eq!(
    command(&["set", "u60", "--account", "none"]),
    Ok(NodeCommand::Set {
      name: "u60".into(),
      changes: NodeChanges {
        account: Some(None),
        ..NodeChanges::default()
      },
      callers: None,
    })
  );
  assert_eq!(
    command(&["hub", "add", "http://127.0.0.1:8791", "--token-file", "~/hub.env"]),
    Ok(NodeCommand::AddHub {
      url: "http://127.0.0.1:8791".into(),
      token_file: "~/hub.env".into(),
      label: None,
    })
  );
  assert_eq!(
    command(&["set", "pc-node", "--key", "none", "--port", "22"]),
    Ok(NodeCommand::Set {
      name: "pc-node".into(),
      changes: NodeChanges {
        key_path: Some(None),
        port: Some(22),
        ..NodeChanges::default()
      },
      callers: None,
    })
  );
  assert_eq!(command(&["hub", "list"]), Ok(NodeCommand::ListHubs));
  assert_eq!(
    command(&["hub", "remove", "http://h", "--confirm", "http://h"]),
    Ok(NodeCommand::RemoveHub("http://h".into()))
  );
  assert_eq!(
    command(&["remove", "pc-node", "--confirm", "pc-node"]),
    Ok(NodeCommand::Remove {
      name: "pc-node".into(),
      leave: false
    })
  );
  assert_eq!(
    command(&["remove", "u60", "--confirm", "u60", "--leave"]),
    Ok(NodeCommand::Remove {
      name: "u60".into(),
      leave: true
    })
  );
  assert_eq!(command(&["check"]), Ok(NodeCommand::Check(None)));
  assert_eq!(command(&["check", "pc-node"]), Ok(NodeCommand::Check(Some("pc-node".into()))));
  assert_eq!(command(&["target", "pc-node"]), Ok(NodeCommand::Target("pc-node".into())));
  assert_eq!(command(&["system", "add", "n2"]), Ok(NodeCommand::SystemOwn("n2".into())));
  assert_eq!(command(&["system", "remove", "n2"]), Ok(NodeCommand::SystemRelease("n2".into())));
  assert_eq!(command(&["users", "list", "desk"]), Ok(NodeCommand::UsersList("desk".into())));
  assert_eq!(
    command(&["users", "add", "desk", "user:7"]),
    Ok(NodeCommand::UsersAdd {
      name: "desk".into(),
      subject: "user:7".into()
    })
  );
  assert_eq!(
    command(&["users", "remove", "desk", "unit:3"]),
    Ok(NodeCommand::UsersRemove {
      name: "desk".into(),
      subject: "unit:3".into()
    })
  );
  assert_eq!(
    command(&["add", "desk", "--hub", "http://h", "--agent", "u60-desk", "--label", "Desk PC"]),
    Ok(NodeCommand::AddAgent(HubNode {
      name: "desk".into(),
      label: Some("Desk PC".into()),
      role: None,
      hub: "http://h".into(),
      agent: "u60-desk".into(),
    }))
  );
  assert!(matches!(
    command(&["add", "win", "--ssh", "me@win", "--shell", "powershell"]),
    Ok(NodeCommand::Add { login, .. }) if login.shell == "powershell"
  ));
}

#[test]
fn an_ssh_node_added_with_no_port_and_no_key_takes_22_and_the_account_s_own_ssh_setup() {
  assert!(matches!(
    command(&["add", "box", "--ssh", "me@box"]),
    Ok(NodeCommand::Add { login: added, .. }) if added == login("box", "me", 22)
  ));
}

#[test]
fn refuses_what_it_cannot_make_sense_of() {
  for args in [
    &["add", "x"][..],
    &["add", "x", "--hub", "http://h"],
    &["add", "x", "--agent", "a"],
    &["add", "x", "--hub", "http://h", "--agent", "a", "--ssh", "a@b"],
    &["add", "x", "--ssh", "a@b", "--token-file", "f"],
    &["hub", "add", "http://h"],
    &["hub", "add", "http://h", "--token-file", "f", "--port", "22"],
    &["add", "x", "--ssh", "a@b", "--port", "twenty"],
    &["set", "x"],
    &["--label", "x"],
    &["add"],
    &["add", "x", "--ssh", "a@b", "--bogus", "1"],
    &["add", "x", "--ssh", "a@b", "--ssh", "c@d"],
    &["target"],
    &["target", "x", "--label", "y"],
    &["set", "x", "--shell", "cmd"],
    &["set", "x", "--ownership", "everyone"],
    &["add", "x", "--ssh", "a@b", "--ownership", "personal"],
    &["set", "x", "--callers"],
    &["remove", "x"],
    &["remove", "x", "--confirm", "y"],
    &["hub", "remove", "http://h"],
    &["system"],
    &["system", "add"],
    &["system", "add", "x", "--confirm", "x"],
    &["users"],
    &["users", "list"],
    &["users", "add", "desk"],
    &["users", "remove", "desk"],
  ] {
    assert!(command(args).is_err(), "{args:?} was read");
  }
}

#[test]
fn a_removal_unconfirmed_says_what_it_takes_away_and_how_to_confirm_it() {
  let unconfirmed = command(&["remove", "pc-node"]).unwrap_err();

  assert!(
    unconfirmed.contains("cannot be undone") && unconfirmed.contains("--confirm pc-node"),
    "{unconfirmed}"
  );
  assert!(unconfirmed.contains("an agent's home"), "{unconfirmed}");

  let mistyped = command(&["remove", "pc-node", "--confirm", "pc-nod"]).unwrap_err();

  assert!(
    mistyped.contains("nothing was removed") && mistyped.contains("--confirm pc-node"),
    "{mistyped}"
  );
  assert!(
    command(&["hub", "remove", "http://h"])
      .unwrap_err()
      .contains("every hub node reached through it")
  );
}

#[test]
fn a_change_with_nothing_named_says_to_name_a_field_such_as_the_label() {
  assert!(command(&["set", "x"]).unwrap_err().contains("--label <label> to rename the node"));
}
