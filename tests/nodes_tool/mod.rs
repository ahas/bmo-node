//! The hosted tool `nodes` (docs/tools.md, 「The node tools」): the node list read and changed against the
//! node service stood up, agency and the account service stood in beside it the way `node_exec` stands them in
//! (the relations judging every call by node ownership), and the job service stood in for, a removal running only
//! once a person settled the question it asks.

use std::net::{Ipv4Addr, SocketAddr};

use bmo_node_client::NodeClient;
use node_exec_tool::approval::Questions;
use node_exec_tool::caller::{Agency, Owners};
use node_server::relations::Relations;
use nodes_tool::{
  Answer, CAPABILITY, Ground, Handed, KEEP, NO_CAPABILITY, NO_HOLDER, NO_USERS_CAPABILITY, REMOVE, Session,
  USERS_CAPABILITY, answer, removal_text,
};
use policy::nodes::Ownership;
use serde_json::{Value, json};
use store::Store;
use store::nodes::{NodeChanges, SshLogin};

use crate::node_exec::{World, serve_at};
use crate::server::support::{Stand, Stood, TOKEN};

/// The account the PC `desk` belongs to in the stand-in of agency.
const OWNER_ACCOUNT: &str = "4";

/// An account that owns no node here.
const OTHER_ACCOUNT: &str = "9";

/// The account the supervisor `house` stands under, which holds what the relations written for it say alone.
const HOUSE_ACCOUNT: &str = "5";

/// The node service stood up, agency and the job service stood in for, and the ground a call reaches them
/// over.
struct Stage {
  stood: Stood,
  /// What the stand-in of agency and the account service holds: whose node is whose, and every read it was
  /// asked.
  agency: World,
  ground: Ground,
  /// The stand-in's task, aborted with the test so its port is held no further.
  served: tokio::task::JoinHandle<()>,
  /// The folder the account service's token file stands in.
  _keys: tempfile::TempDir,
}

impl Drop for Stage {
  /// Every stand-in the stage started taken down with the test: agency and the job service closing their
  /// port, and the node service draining.
  fn drop(&mut self) {
    self.served.abort();
    self.stood.stop();
  }
}

impl Stage {
  async fn new() -> Self {
    let stood = Stand::default().up().await;
    let agency = World::default();
    let (addr, served) = serve_at(&agency, SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).await;
    let url = format!("http://{addr}");
    let keys = tempfile::tempdir().unwrap();

    std::fs::write(keys.path().join("relations.token"), "relations-token").unwrap();

    let ground = Ground {
      nodes: NodeClient::new(&stood.base, TOKEN),
      agency: Ok(Agency::new(&url, "agency-token")),
      owners: Ok(Owners::new(Relations {
        url: url.clone(),
        token_file: keys.path().join("relations.token"),
        key: None,
      })),
      questions: Ok(Questions::new(&url, "job-token")),
    };

    Self {
      stood,
      agency,
      ground,
      served,
      _keys: keys,
    }
  }

  fn store(&self) -> &Store {
    self.stood.store()
  }

  /// The ground with agency past reading, as it stands where the data root names no agency control token:
  /// what the stand-in holds is kept, so only the judgement's own refusal answers a call.
  fn unreadable_agency(mut self) -> Self {
    self.ground.agency = Err("the data root's env/agency.env names no agency control token".to_owned());

    self
  }

  /// Agency's record of the caller `holder` acts for `account`, or for none.
  fn supervisor(&self, holder: &str, account: Value) {
    self.agency.supervisors.lock().unwrap().insert(holder.into(), account);
  }

  /// A node the list holds as `account`'s own PC, with agency's record that it is.
  fn pc(&self, name: &str, account: &str) {
    self.store().add_node(name, None, None, SshLogin::new("192.0.2.20", "someone")).unwrap();
    self
      .store()
      .update_node(
        name,
        NodeChanges {
          ownership: Some(Ownership::Personal),
          account: Some(Some(account.to_owned())),
          ..NodeChanges::default()
        },
      )
      .unwrap();
    self
      .agency
      .person_nodes
      .lock()
      .unwrap()
      .push(json!({ "ownerAccount": account, "node": name, "setAt": 1 }));
  }

  /// A machine the list holds shared, which no record names, so no relation names an owner of it.
  fn machine(&self, name: &str) {
    self.store().add_node(name, None, None, SshLogin::new("192.0.2.21", "someone")).unwrap();
  }

  /// Agency's record that `account` is designated onto `node`, beside any other owners, which stands in the
  /// account service as its `owner` relation of the node.
  fn designated(&self, node: &str, account: &str) {
    self.agency.person_nodes.lock().unwrap().push(json!({
      "ownerAccount": account,
      "node": node,
      "coOwned": true,
      "setAt": 2,
    }));
  }

  /// The account service's relation letting `account` add to the node list.
  fn lister(&self, account: &str) {
    self.agency.relations.lock().unwrap().push((
      format!("user:{account}"),
      "editor".into(),
      "node/list:nodes".into(),
    ));
  }

  /// One entry, called under `holder`'s record.
  async fn call(&self, holder: &str, entry: &str, arguments: Value) -> Answer {
    answer(&handed(holder, entry, arguments), &self.ground).await
  }

  /// One service-user entry, called under `holder`'s record with the chat line's capability, which is what
  /// opens these entries to an ordinary owner.
  async fn users_call(&self, holder: &str, entry: &str, arguments: Value) -> Answer {
    answer(&handed_with(holder, &[USERS_CAPABILITY], entry, arguments), &self.ground).await
  }

  /// The questions the job service was asked, in order.
  fn questions(&self) -> Vec<Value> {
    self
      .agency
      .questions
      .lock()
      .unwrap()
      .iter()
      .map(|(question, _)| question.clone())
      .collect()
  }

  /// The person's own reply settling question `id` with `choice`.
  fn reply(&self, id: usize, choice: &str) {
    let mut asked = self.agency.questions.lock().unwrap();
    let (question, replies) = &mut asked[id - 1];

    question["state"] = json!("answered");
    replies.push(json!({ "settles": true, "source": "person", "choice": choice }));
  }
}

/// The session record a call is made under, as the tool host hands it: its holder, and the capabilities.
fn record(holder: &str, capabilities: &[&str]) -> Session {
  serde_json::from_value(json!({
    "holderName": holder,
    "capabilities": capabilities,
  }))
  .unwrap()
}

/// A call of `entry` by a session held by `holder` whose record holds the capability the entries stand
/// behind.
fn handed(holder: &str, entry: &str, arguments: Value) -> Handed {
  handed_with(holder, &[CAPABILITY], entry, arguments)
}

/// A call of `entry` by a session held by `holder` whose record holds the capabilities named.
fn handed_with(holder: &str, capabilities: &[&str], entry: &str, arguments: Value) -> Handed {
  Handed {
    entry: format!("bmo/{entry}"),
    arguments,
    session: record(holder, capabilities),
  }
}

/// The nodes a listing answered, in the order it answered them.
fn names(answer: &Answer) -> Vec<String> {
  answer
    .structured
    .as_ref()
    .and_then(|said| said["items"].as_array())
    .map(|items| items.iter().filter_map(|one| one["name"].as_str().map(str::to_owned)).collect())
    .unwrap_or_default()
}

#[tokio::test]
async fn a_caller_whose_account_owns_a_node_lists_shows_changes_and_removes_it() {
  let stage = Stage::new().await;

  stage.pc("desk", OWNER_ACCOUNT);
  stage.machine("lab");
  stage.pc("other-pc", OTHER_ACCOUNT);
  stage.supervisor("pc-agent", json!(OWNER_ACCOUNT));

  // The listing answers the node they own, and nothing of anyone else's or of the platform's.
  let listed = stage.call("pc-agent", "node_list", json!({})).await;

  assert!(!listed.is_error, "{}", listed.text());
  assert_eq!(names(&listed), ["desk"]);

  let shown = stage.call("pc-agent", "node_show", json!({ "name": "desk" })).await;

  assert!(!shown.is_error, "{}", shown.text());
  assert_eq!(shown.text().split('"').nth(1), Some("desk"));

  let renamed = stage
    .call("pc-agent", "node_set", json!({ "name": "desk", "fields": { "label": "Home desk" } }))
    .await;

  assert!(!renamed.is_error, "{}", renamed.text());
  assert_eq!(stage.store().node("desk").unwrap().unwrap().label, "Home desk");

  // Their own node is removed once they settled the question it asks.
  let asked = stage.call("pc-agent", "node_remove", json!({ "name": "desk" })).await;

  assert!(asked.is_error && asked.text().contains("question #1"), "{}", asked.text());
  assert_eq!(stage.questions()[0]["askerName"], "pc-agent");
  assert_eq!(
    stage.questions()[0]["addresseeAccount"],
    OWNER_ACCOUNT.to_string(),
    "the removal is put to the account the machine belongs to"
  );
  stage.reply(1, REMOVE);

  let removed = stage.call("pc-agent", "node_remove", json!({ "name": "desk", "approval": 1 })).await;

  assert!(!removed.is_error, "{}", removed.text());
  assert!(stage.store().node("desk").unwrap().is_none());

  // What is nobody else's to touch: refused naming whose the node is, and the node service is never asked.
  for (entry, arguments) in [
    ("node_show", json!({ "name": "other-pc" })),
    ("node_set", json!({ "name": "other-pc", "fields": { "label": "Mine now" } })),
    ("node_remove", json!({ "name": "other-pc" })),
  ] {
    let refused = stage.call("pc-agent", entry, arguments).await;

    assert!(
      refused.is_error && refused.text().contains("no owner relation of it on agency/node:other-pc"),
      "{entry}: {}",
      refused.text()
    );
  }

  let shared = stage.call("pc-agent", "node_remove", json!({ "name": "lab" })).await;

  assert!(
    shared.is_error && shared.text().contains("has no owner") && shared.text().contains("agency/node:lab"),
    "{}",
    shared.text()
  );
  assert!(stage.store().node("lab").unwrap().is_some(), "a shared node stands untouched");
  assert_eq!(stage.questions().len(), 1, "a call the judgement refuses asks no question");
}

#[tokio::test]
async fn a_caller_that_owns_nothing_sees_no_nodes_and_is_refused_every_node_it_names() {
  let stage = Stage::new().await;

  stage.pc("desk", OWNER_ACCOUNT);
  stage.supervisor("stranger", json!(OTHER_ACCOUNT));

  let listed = stage.call("stranger", "node_list", json!({})).await;

  assert!(!listed.is_error, "{}", listed.text());
  assert_eq!((names(&listed), listed.text().as_str()), (Vec::new(), "no nodes are listed"));

  for (entry, arguments) in [
    ("node_show", json!({ "name": "desk" })),
    ("node_set", json!({ "name": "desk", "fields": { "label": "Mine now" } })),
    ("node_remove", json!({ "name": "desk" })),
  ] {
    let refused = stage.call("stranger", entry, arguments).await;

    assert!(
      refused.is_error && refused.text().contains(&format!("is not account {OTHER_ACCOUNT}'s")),
      "{entry}: {}",
      refused.text()
    );
  }

  // A name the list does not hold yet is added only by an editor of the list.
  let added = stage
    .call(
      "stranger",
      "node_add",
      json!({ "name": "my-box", "host": "192.0.2.30", "user": "someone" }),
    )
    .await;

  assert!(
    added.is_error && added.text().contains("no editor relation of it on node/list:nodes"),
    "{}",
    added.text()
  );

  let desk = stage.store().node("desk").unwrap().unwrap();

  assert_eq!(desk.label, "desk", "nothing of the node was changed");
  assert!(
    stage.store().node("my-box").unwrap().is_none(),
    "a name no record names reaches nothing"
  );
  assert!(stage.questions().is_empty(), "no question is asked for a call that reaches nothing");
  assert!(
    !stage.agency.checked.lock().unwrap().is_empty(),
    "every call was judged by the relations"
  );
}

#[tokio::test]
async fn an_account_reaches_a_node_once_a_relation_names_it_and_adds_one_as_an_editor_of_the_list() {
  let stage = Stage::new().await;

  stage.machine("lab");
  stage.pc("desk", OWNER_ACCOUNT);
  stage.supervisor("house", json!(HOUSE_ACCOUNT));

  assert_eq!(names(&stage.call("house", "node_list", json!({})).await), Vec::<String>::new());

  let unlisted = stage
    .call("house", "node_add", json!({ "name": "bench", "host": "192.0.2.31", "user": "someone" }))
    .await;

  assert!(unlisted.is_error, "{}", unlisted.text());

  for entry in ["node_show", "node_set", "node_remove"] {
    let arguments = match entry {
      "node_set" => json!({ "name": "desk", "fields": { "label": "Mine" } }),
      _ => json!({ "name": "desk" }),
    };
    let refused = stage.call("house", entry, arguments).await;

    assert!(
      refused.is_error && refused.text().contains(&format!("is not account {HOUSE_ACCOUNT}'s")),
      "{entry}: {}",
      refused.text()
    );
  }
  assert_eq!(stage.store().node("desk").unwrap().unwrap().label, "desk");

  // The relations are the one way through, and then the node answers as any other.
  stage.lister(HOUSE_ACCOUNT);

  let added = stage
    .call("house", "node_add", json!({ "name": "bench", "host": "192.0.2.31", "user": "someone" }))
    .await;

  assert!(!added.is_error, "{}", added.text());
  assert!(stage.store().node("bench").unwrap().is_some());

  for node in ["lab", "desk", "bench"] {
    stage.designated(node, HOUSE_ACCOUNT);
  }

  let shown = stage.call("house", "node_show", json!({ "name": "desk" })).await;

  assert!(!shown.is_error, "{}", shown.text());
  // The listing keeps the list's own order, each node the caller reaches answering in it.
  assert_eq!(names(&stage.call("house", "node_list", json!({})).await), ["lab", "desk", "bench"]);
}

#[tokio::test]
async fn where_agency_cannot_be_read_no_call_goes_through() {
  let stage = Stage::new().await.unreadable_agency();

  stage.pc("desk", OWNER_ACCOUNT);
  stage.machine("lab");
  stage.supervisor("pc-agent", json!(OWNER_ACCOUNT));
  stage.supervisor("house", json!(HOUSE_ACCOUNT));
  stage.lister(HOUSE_ACCOUNT);

  for holder in ["pc-agent", "house"] {
    for (entry, arguments) in [
      ("node_list", json!({})),
      ("node_show", json!({ "name": "desk" })),
      ("node_set", json!({ "name": "desk", "fields": { "label": "Renamed" } })),
      ("node_add", json!({ "name": "bench", "host": "192.0.2.31", "user": "someone" })),
      ("node_remove", json!({ "name": "lab" })),
    ] {
      let refused = stage.call(holder, entry, arguments).await;

      assert!(
        refused.is_error
          && refused.text().contains("could not be read")
          && (refused.text().contains("nobody is let through")
            || refused.text().contains("nobody adds it")),
        "{holder} {entry}: {}",
        refused.text()
      );
    }
  }

  assert_eq!(stage.store().node("desk").unwrap().unwrap().label, "desk");
  assert!(stage.store().node("lab").unwrap().is_some() && stage.store().node("bench").unwrap().is_none());
  assert!(stage.questions().is_empty(), "no approval is asked for a call that goes nowhere");
}

#[tokio::test]
async fn a_record_that_holds_no_capability_or_is_held_by_nobody_is_refused_in_the_tool_s_own_words() {
  let stage = Stage::new().await;

  stage.machine("lab");
  stage.supervisor("house", json!(HOUSE_ACCOUNT));

  for (session, said) in [
    (record("", &[CAPABILITY]), NO_HOLDER),
    (record("house", &["room.tools"]), NO_CAPABILITY),
  ] {
    for entry in ["node_list", "node_show", "node_remove"] {
      let handed = Handed {
        session: session.clone(),
        ..handed("house", entry, json!({ "name": "lab" }))
      };
      let refused = answer(&handed, &stage.ground).await;

      assert!(refused.is_error, "{entry} answered {}", refused.text());
      assert_eq!(refused.text(), said);
    }
  }

  // The service-user entries stand behind the chat line's capability alone: the administrator's record does
  // not open them, as the chat line's does not open the node entries.
  for entry in ["node_users_list", "node_users_add", "node_users_remove"] {
    let refused = answer(
      &handed_with("house", &[CAPABILITY], entry, json!({ "name": "lab", "subject": "user:7" })),
      &stage.ground,
    )
    .await;

    assert!(refused.is_error, "{entry} answered {}", refused.text());
    assert_eq!(refused.text(), NO_USERS_CAPABILITY);
  }

  assert!(
    stage.agency.accessed.lock().unwrap().is_empty() && stage.agency.checked.lock().unwrap().is_empty(),
    "a record the tool refuses itself reaches no judgement"
  );
}

#[tokio::test]
async fn an_owner_assigns_and_takes_off_the_service_users_of_their_own_node() {
  let stage = Stage::new().await;

  stage.pc("desk", OWNER_ACCOUNT);
  stage.machine("lab");
  stage.supervisor("pc-agent", json!(OWNER_ACCOUNT));
  stage.supervisor("stranger", json!(OTHER_ACCOUNT));

  let empty = stage.users_call("pc-agent", "node_users_list", json!({ "name": "desk" })).await;

  assert!(!empty.is_error && empty.text().contains("no one is assigned"), "{}", empty.text());

  let added = stage
    .users_call("pc-agent", "node_users_add", json!({ "name": "desk", "subject": "user:7" }))
    .await;

  assert!(!added.is_error, "{}", added.text());
  assert!(
    stage.agency.relations.lock().unwrap().contains(&(
      "user:7".into(),
      "member".into(),
      "agency/node:desk".into()
    )),
    "the assignment stands as a member tuple on the node's object"
  );

  let listed = stage.users_call("pc-agent", "node_users_list", json!({ "name": "desk" })).await;

  assert_eq!(listed.structured.as_ref().unwrap()["items"], json!(["user:7"]));

  let removed = stage
    .users_call("pc-agent", "node_users_remove", json!({ "name": "desk", "subject": "user:7" }))
    .await;

  assert!(!removed.is_error, "{}", removed.text());
  assert!(stage.agency.relations.lock().unwrap().is_empty());

  // What is nobody else's to do: a stranger reaches the node no more than the ownerless one takes an
  // assignment, and the platform's own subject is no service user.
  let foreign = stage
    .users_call("stranger", "node_users_add", json!({ "name": "desk", "subject": "user:7" }))
    .await;

  assert!(
    foreign.is_error && foreign.text().contains(&format!("is not account {OTHER_ACCOUNT}'s")),
    "{}",
    foreign.text()
  );

  let ownerless = stage
    .users_call("pc-agent", "node_users_add", json!({ "name": "lab", "subject": "user:7" }))
    .await;

  assert!(ownerless.is_error && ownerless.text().contains("has no owner"), "{}", ownerless.text());

  let shapeless = stage
    .users_call("pc-agent", "node_users_add", json!({ "name": "desk", "subject": "system:root" }))
    .await;

  assert!(
    shapeless.is_error && shapeless.text().contains("no service subject"),
    "{}",
    shapeless.text()
  );

  // A relation naming an owner of a name the list does not hold is the node service's to say it has no row:
  // a service user is written only on a listed node.
  stage.designated("gone", OWNER_ACCOUNT);

  let unlisted = stage
    .users_call("pc-agent", "node_users_add", json!({ "name": "gone", "subject": "user:7" }))
    .await;

  assert!(
    unlisted.is_error && unlisted.text().contains("shows the nodes there are"),
    "{}",
    unlisted.text()
  );
  assert!(
    stage.agency.relations.lock().unwrap().is_empty(),
    "nothing is written for a name the list lacks"
  );
}

#[tokio::test]
async fn an_administrator_governs_the_service_users_of_a_system_node_alone() {
  let stage = Stage::new().await;

  stage.machine("n2");
  stage.supervisor("house", json!(HOUSE_ACCOUNT));
  stage.supervisor("pc-agent", json!(OWNER_ACCOUNT));
  stage.agency.system_nodes.lock().unwrap().push("n2".into());
  stage.agency.admins.lock().unwrap().push(HOUSE_ACCOUNT.into());

  let added = stage
    .users_call("house", "node_users_add", json!({ "name": "n2", "subject": "unit:3" }))
    .await;

  assert!(!added.is_error, "{}", added.text());
  assert!(
    stage.agency.relations.lock().unwrap().contains(&(
      "unit:3".into(),
      "member".into(),
      "agency/node:n2".into()
    )),
    "an organisation unit stands as a service user beside accounts"
  );

  let listed = stage.users_call("house", "node_users_list", json!({ "name": "n2" })).await;

  assert_eq!(listed.structured.as_ref().unwrap()["items"], json!(["unit:3"]));

  // An account the account service does not answer an administrator of the platform's node governs nothing
  // of it, and the node's members reach it no more than they govern it.
  let refused = stage.users_call("pc-agent", "node_users_list", json!({ "name": "n2" })).await;

  assert!(refused.is_error && refused.text().contains("the platform's own"), "{}", refused.text());

  stage.agency.relations.lock().unwrap().push((
    format!("user:{OWNER_ACCOUNT}"),
    "member".into(),
    "agency/node:n2".into(),
  ));

  let member = stage.users_call("pc-agent", "node_users_list", json!({ "name": "n2" })).await;

  assert!(member.is_error && member.text().contains("the platform's own"), "{}", member.text());
}

#[tokio::test]
async fn a_registration_lists_shows_and_renames_a_node_by_its_label_keeping_its_name() {
  let stage = Stage::new().await;

  stage.supervisor("house", json!(HOUSE_ACCOUNT));
  stage.lister(HOUSE_ACCOUNT);

  let added = stage
    .call("house", "node_add", json!({ "name": "desk", "host": "192.0.2.5", "user": "someone" }))
    .await;

  assert!(!added.is_error, "{}", added.text());
  stage.designated("desk", HOUSE_ACCOUNT);

  let renamed = stage
    .call("house", "node_set", json!({ "name": "desk", "fields": { "label": "Front desk" } }))
    .await;

  assert!(!renamed.is_error, "{}", renamed.text());
  assert_eq!(renamed.structured.as_ref().unwrap()["name"], "desk");
  assert_eq!(stage.store().node("desk").unwrap().unwrap().label, "Front desk");

  let shown = stage.call("house", "node_show", json!({ "name": "desk" })).await;

  assert!(shown.text().starts_with("desk \"Front desk\" [ssh]"), "{}", shown.text());

  let listed = stage.call("house", "node_list", json!({})).await;

  assert_eq!(names(&listed), ["desk"]);
  assert!(listed.text().contains("desk \"Front desk\""), "{}", listed.text());
}

#[tokio::test]
async fn a_change_naming_the_key_the_callers_or_nothing_and_a_refusal_of_the_service_say_the_step_past_them()
 {
  let stage = Stage::new().await;

  stage.supervisor("house", json!(HOUSE_ACCOUNT));
  stage.machine("lab");

  stage
    .store()
    .add_node("desk", None, None, SshLogin::new("192.0.2.5", "someone"))
    .unwrap();

  for node in ["desk", "gone"] {
    stage.designated(node, HOUSE_ACCOUNT);
  }

  for (fields, said) in [
    (json!({ "name": "bench" }), "rename desk by setting its label"),
    (json!({ "callers": "desk-driver" }), "--callers"),
    (json!({}), "at least one field"),
    (json!({ "colour": "red" }), "colour is not a field"),
  ] {
    let refused = stage.call("house", "node_set", json!({ "name": "desk", "fields": fields })).await;

    assert!(refused.is_error && refused.text().contains(said), "{}", refused.text());
  }

  let taken = stage
    .call("house", "node_set", json!({ "name": "desk", "fields": { "label": "lab" } }))
    .await;

  assert!(taken.is_error && taken.text().contains("label-taken"), "{}", taken.text());
  assert!(taken.text().contains("node set lab --label"), "{}", taken.text());

  // A node a relation names the caller owner of, yet the list does not hold, is the service's to say it has no
  // row.
  let missing = stage.call("house", "node_show", json!({ "name": "gone" })).await;

  assert!(
    missing.is_error && missing.text().contains("shows the nodes there are"),
    "{}",
    missing.text()
  );
}

#[tokio::test]
async fn a_node_is_removed_only_once_a_person_settled_that_very_question_to_remove_it() {
  let stage = Stage::new().await;

  stage.supervisor("house", json!(HOUSE_ACCOUNT));
  stage.machine("desk");
  stage.machine("lab");

  for node in ["desk", "lab"] {
    stage.designated(node, HOUSE_ACCOUNT);
  }

  let first = stage.call("house", "node_remove", json!({ "name": "desk" })).await;

  assert!(first.is_error && first.text().contains("question #1") && first.text().contains("approval 1"));
  {
    let asked = stage.questions();

    assert_eq!(asked[0]["text"], removal_text("desk"));
    assert_eq!(asked[0]["choices"], json!([REMOVE, KEEP]));
    assert_eq!(asked[0]["recommendation"]["answer"], KEEP);
    assert_eq!(asked[0]["askerName"], "house");
    assert_eq!(
      asked[0]["addresseeAccount"],
      HOUSE_ACCOUNT.to_string(),
      "the removal is put to the account the machine belongs to"
    );
  }

  let open = stage.call("house", "node_remove", json!({ "name": "desk", "approval": 1 })).await;

  assert!(open.is_error && open.text().contains("has not approved"), "{}", open.text());
  stage.reply(1, KEEP);
  assert!(
    stage
      .call("house", "node_remove", json!({ "name": "desk", "approval": 1 }))
      .await
      .is_error
  );

  stage.call("house", "node_remove", json!({ "name": "desk" })).await;
  stage.reply(2, REMOVE);

  let other = stage.call("house", "node_remove", json!({ "name": "lab", "approval": 2 })).await;

  assert!(other.is_error, "an approval of another node removes nothing");
  assert!(stage.store().node("lab").unwrap().is_some() && stage.store().node("desk").unwrap().is_some());

  let leave = stage
    .call("house", "node_remove", json!({ "name": "desk", "approval": 2, "leave": true }))
    .await;

  assert!(leave.is_error && leave.text().contains("takes no leave"), "{}", leave.text());

  let removed = stage.call("house", "node_remove", json!({ "name": "desk", "approval": 2 })).await;

  assert!(!removed.is_error, "{}", removed.text());
  assert_eq!(removed.structured.unwrap(), json!({ "name": "desk", "removed": true, "left": false }));
  assert!(stage.store().node("desk").unwrap().is_none());
}

#[tokio::test]
async fn a_hub_node_is_removed_with_its_agent_sent_a_leave_unless_the_call_says_otherwise() {
  let stage = Stage::new().await;

  stage.supervisor("house", json!(HOUSE_ACCOUNT));
  stage.store().add_agent(store::HUB_SEED.0, "box").unwrap();
  stage.designated("box", HOUSE_ACCOUNT);
  stage.call("house", "node_remove", json!({ "name": "box" })).await;
  stage.reply(1, REMOVE);

  // The seed hub has no hub behind it, so the leave cannot be sent and the node stays.
  let unsent = stage.call("house", "node_remove", json!({ "name": "box", "approval": 1 })).await;

  assert!(unsent.is_error && unsent.text().contains("409"), "{}", unsent.text());
  assert!(stage.store().node("box").unwrap().is_some());

  let alone = stage
    .call("house", "node_remove", json!({ "name": "box", "approval": 1, "leave": false }))
    .await;

  assert!(alone.text().contains("stays attached to its hub unlisted"), "{}", alone.text());
  assert!(stage.store().node("box").unwrap().is_none());
}
