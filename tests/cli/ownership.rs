//! The platform's own owner and a node's service users, as the command writes them against a stand-in of the
//! account service: a node nobody owns is made the platform's own and taken back, a node a person or a unit
//! owns is refused, service users stand only where a node has an owner, and a removal clears the tuples this
//! service wrote (docs/nodes.md, 「Who reaches a node」).

use std::net::{Ipv4Addr, SocketAddr};

use clap::Parser;
use node_check::Machine;
use node_server::cli::{NodesArgs, nodes};
use node_server::relations::Relations;
use serde_json::json;
use store::Store;
use store::nodes::SshLogin;

use crate::node_exec::{World, serve_at};

/// The command over a store of its own and the account service stood in beside it.
struct Ground {
  world: World,
  relations: Relations,
  store: Store,
  machine: Machine,
  _home: tempfile::TempDir,
  /// The stand-in's task, aborted with the test so its port is held no further.
  _served: tokio::task::JoinHandle<()>,
}

impl Drop for Ground {
  fn drop(&mut self) {
    self._served.abort();
  }
}

async fn stood() -> Ground {
  let world = World::default();
  let (addr, served) = serve_at(&world, SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).await;
  let home = tempfile::tempdir().unwrap();

  std::fs::write(home.path().join("relations.token"), "relations-token").unwrap();

  Ground {
    world,
    relations: Relations {
      url: format!("http://{addr}"),
      token_file: home.path().join("relations.token"),
      key: None,
    },
    store: Store::in_memory().unwrap(),
    machine: Machine::new("ssh", home.path()),
    _home: home,
    _served: served,
  }
}

fn args(words: &[&str]) -> NodesArgs {
  NodesArgs::try_parse_from(std::iter::once("node").chain(words.iter().copied())).unwrap()
}

impl Ground {
  async fn run(&self, words: &[&str]) -> Result<Vec<String>, String> {
    nodes(&self.store, &self.machine, Some(&self.relations), args(words)).await
  }

  /// An ssh node the list holds.
  fn node(&self, name: &str) {
    self.store.add_node(name, None, None, SshLogin::new("192.0.2.40", "someone")).unwrap();
  }

  /// Agency's record that `account` owns `node`, which the stand-in answers as its written owner.
  fn owner(&self, node: &str, account: &str) {
    self
      .world
      .person_nodes
      .lock()
      .unwrap()
      .push(json!({ "ownerAccount": account, "node": node, "setAt": 1 }));
  }

  fn tuples(&self) -> Vec<(String, String, String)> {
    self.world.relations.lock().unwrap().clone()
  }
}

#[tokio::test]
async fn a_node_nobody_owns_becomes_the_platform_s_own_and_a_person_s_node_is_refused() {
  let stood = stood().await;

  stood.node("n2");
  stood.node("desk");
  stood.owner("desk", "4");

  let owned = stood.run(&["system", "add", "desk"]).await.unwrap_err();

  assert!(owned.contains("owned by user:4") && owned.contains("no person or unit owns"), "{owned}");

  let made = stood.run(&["system", "add", "n2"]).await.unwrap();

  assert!(made[0].contains("the platform's own now"), "{made:?}");
  assert!(
    stood
      .tuples()
      .contains(&("system:root".into(), "owner".into(), "agency/node:n2".into())),
    "the platform's owner stands as a written tuple"
  );

  let again = stood.run(&["system", "add", "n2"]).await.unwrap();

  assert!(again[0].contains("already"), "{again:?}");

  // A name the list does not hold is refused before the account service is asked.
  let missing = stood.run(&["system", "add", "gone"]).await.unwrap_err();

  assert!(missing.contains("no node named gone"), "{missing}");
  assert!(!stood.tuples().iter().any(|(_, _, object)| object == "agency/node:gone"));
}

#[tokio::test]
async fn taking_the_platform_s_owner_back_takes_the_service_users_with_it() {
  let stood = stood().await;

  stood.node("n2");
  stood.node("desk");
  stood.owner("desk", "4");
  stood.run(&["system", "add", "n2"]).await.unwrap();
  stood.run(&["users", "add", "n2", "user:7"]).await.unwrap();
  stood.run(&["users", "add", "n2", "unit:3"]).await.unwrap();

  let not_system = stood.run(&["system", "remove", "desk"]).await.unwrap_err();

  assert!(not_system.contains("not by the platform"), "{not_system}");

  let released = stood.run(&["system", "remove", "n2"]).await.unwrap();

  assert!(released[0].contains("the platform's own no more"), "{released:?}");
  assert!(
    released.iter().any(|line| line.contains("service users were taken off")),
    "{released:?}"
  );
  assert!(stood.tuples().is_empty(), "the platform's owner and the members alike are gone");

  let ownerless = stood.run(&["system", "remove", "n2"]).await.unwrap_err();

  assert!(ownerless.contains("no one owns n2"), "{ownerless}");
}

#[tokio::test]
async fn service_users_stand_only_where_a_node_has_an_owner() {
  let stood = stood().await;

  stood.node("n2");
  stood.node("desk");
  stood.owner("desk", "4");

  let ownerless = stood.run(&["users", "add", "n2", "user:7"]).await.unwrap_err();

  assert!(
    ownerless.contains("has no owner") && ownerless.contains("node system add n2"),
    "{ownerless}"
  );

  // The platform's own node takes them once it has its owner.
  stood.run(&["system", "add", "n2"]).await.unwrap();

  let added = stood.run(&["users", "add", "n2", "user:7"]).await.unwrap();

  assert!(added[0].contains("may use the services on n2"), "{added:?}");
  assert!(
    stood.tuples().contains(&("user:7".into(), "member".into(), "agency/node:n2".into())),
    "the assignment is a member tuple on the node's object"
  );

  let listed = stood.run(&["users", "list", "n2"]).await.unwrap();

  assert_eq!(listed, ["user:7"]);

  let removed = stood.run(&["users", "remove", "n2", "user:7"]).await.unwrap();

  assert!(removed[0].contains("no longer a service user of n2"), "{removed:?}");
  assert!(
    !stood.tuples().contains(&("user:7".into(), "member".into(), "agency/node:n2".into())),
    "the member tuple is gone; the platform's owner stands"
  );

  // An owned node takes them too, and a unit stands beside an account.
  let unit = stood.run(&["users", "add", "desk", "unit:3"]).await.unwrap();

  assert!(unit[0].contains("may use the services on desk"), "{unit:?}");

  let shapeless = stood.run(&["users", "add", "desk", "system:root"]).await.unwrap_err();

  assert!(shapeless.contains("no service subject"), "{shapeless}");

  let negative = stood.run(&["users", "add", "desk", "user:-1"]).await.unwrap_err();

  assert!(negative.contains("no service subject"), "{negative}");

  // A node that lost its owner keeps no assignment the operator cannot clear: taking one off asks nothing.
  stood.world.person_nodes.lock().unwrap().clear();

  let cleared = stood.run(&["users", "remove", "desk", "unit:3"]).await.unwrap();

  assert!(cleared[0].contains("no longer a service user of desk"), "{cleared:?}");
  assert!(!stood.tuples().iter().any(|(_, relation, _)| relation == "member"));
}

#[tokio::test]
async fn a_removal_clears_the_tuples_this_service_wrote_and_leaves_agency_s_alone() {
  let stood = stood().await;

  stood.node("n2");
  stood.node("desk");
  stood.owner("desk", "4");
  stood.run(&["system", "add", "n2"]).await.unwrap();
  stood.run(&["users", "add", "n2", "user:7"]).await.unwrap();
  stood.run(&["users", "add", "desk", "user:7"]).await.unwrap();

  let removed = stood.run(&["remove", "n2", "--confirm", "n2"]).await.unwrap();

  assert!(removed[0].contains("removed n2"), "{removed:?}");
  assert!(stood.store.node("n2").unwrap().is_none());
  assert!(
    !stood.tuples().iter().any(|(_, _, object)| object == "agency/node:n2"),
    "the platform's owner and the members of a removed node go with it"
  );

  // The owner agency wrote for a person's node is agency's: the removal of that node clears only what this
  // service wrote.
  let removed = stood.run(&["remove", "desk", "--confirm", "desk"]).await.unwrap();

  assert!(removed[0].contains("removed desk"), "{removed:?}");
  assert!(stood.tuples().is_empty(), "the member this service wrote goes with the node");
  assert!(
    stood
      .world
      .person_nodes
      .lock()
      .unwrap()
      .iter()
      .any(|record| record["node"] == json!("desk")),
    "agency's own record of the owner stands untouched"
  );
}

#[tokio::test]
async fn without_an_account_service_named_the_relation_verbs_are_refused() {
  let stood = stood().await;

  stood.node("n2");

  for words in [
    vec!["system", "add", "n2"],
    vec!["system", "remove", "n2"],
    vec!["users", "list", "n2"],
    vec!["users", "add", "n2", "user:7"],
    vec!["users", "remove", "n2", "user:7"],
  ] {
    let refused = nodes(&stood.store, &stood.machine, None, args(&words)).await.unwrap_err();

    assert!(refused.contains("names no account service"), "{words:?}: {refused}");
  }
}
