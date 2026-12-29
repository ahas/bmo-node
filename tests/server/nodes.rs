//! The nodes and the node checks: the token every route needs, in either shape it is made in, the list paged in its order, an ssh node
//! added, changed and removed, whose a node is and how its state reads for it, the target a node is reached
//! by, and the check made now.

use bmo_node_client::NodeClient;
use bmo_node_client::nodes::CONTROL_TALK;
use pc_tool::road::Road;
use policy::node_states::NodeState;
use reqwest::{Method, StatusCode};
use serde_json::json;
use store::nodes::{Checked, SshLogin};

use crate::server::support::{Stand, TOKEN};
use crate::support::ssh::{KeptPc, PATIENCE, windows_node};

#[tokio::test]
async fn every_route_needs_the_token_and_a_path_none_answers_is_no_route() {
  let stood = Stand::default().up().await;

  for token in [None, Some("wrong")] {
    let (status, answer) = stood.ask_with(token, Method::GET, "/nodes", None).await;

    assert_eq!((status, answer["code"].clone()), (StatusCode::UNAUTHORIZED, json!("unauthorized")));
  }

  assert_eq!(stood.refused(Method::GET, "/nowhere", None).await, "no-route");
  assert_eq!(stood.refused(Method::POST, "/nodes/check", Some(json!({}))).await, "no-route");
}

#[tokio::test]
async fn the_token_is_taken_bare_as_before_or_with_the_installs_prefix_and_compared_whole() {
  let (bare, prefixed) = ("ab".repeat(32), format!("sk-bmo-{}", "cd".repeat(32)));

  for (token, near) in [(&bare, format!("sk-bmo-{bare}")), (&prefixed, "cd".repeat(32))] {
    let stood = Stand {
      token: token.clone(),
      ..Stand::default()
    }
    .up()
    .await;

    assert_eq!(stood.ask(Method::GET, "/nodes", None).await.0, StatusCode::OK);
    let (status, answer) = stood.ask_with(Some(&near), Method::GET, "/nodes", None).await;
    assert_eq!((status, answer["code"].clone()), (StatusCode::UNAUTHORIZED, json!("unauthorized")));
  }
}

#[tokio::test]
async fn the_list_comes_in_its_order_paged_after_a_name_and_each_node_says_how_it_is_reached() {
  let stood = Stand::default().up().await;
  let store = stood.store();
  let now = store::now_seconds();

  store.add_node("here", None, None, SshLogin::new("127.0.0.1", "someone")).unwrap();
  store
    .add_node(
      "work",
      Some("Work"),
      Some("voice".into()),
      SshLogin {
        port: 2200,
        ..SshLogin::new("192.0.2.5", "someone")
      },
    )
    .unwrap();
  store.add_hub("http://127.0.0.1:9999", "~/hub.env", None).unwrap();
  store.add_agent("http://127.0.0.1:9999", "box").unwrap();
  store
    .record_check(
      "work",
      &Checked {
        state: NodeState::Connected,
        detail: None,
        at: now - 30,
      },
    )
    .unwrap();

  let whole = stood.get("/nodes").await;

  assert_eq!(whole["more"], false);
  assert_eq!(
    whole["items"][1],
    json!({
      "name": "work", "label": "Work", "kind": "ssh", "hubId": null, "agentName": null, "machine": null,
      "address": "someone@192.0.2.5:2200", "credential": null, "ownership": "shared", "account": null, "monitored": true,
      "role": "voice", "callers": [], "state": "connected",
      "tone": "good", "detail": null, "checkedAt": (now - 30) * 1000, "connectedAt": (now - 30) * 1000,
      "up": true, "thisMachine": false,
    })
  );
  assert_eq!(whole["items"][0]["thisMachine"], true);
  assert_eq!(
    (
      whole["items"][2]["kind"].clone(),
      whole["items"][2]["address"].clone(),
      whole["items"][2]["credential"].clone()
    ),
    (json!("hub"), json!("box @ http://127.0.0.1:9999"), json!("~/hub.env"))
  );
  assert_eq!(whole["items"][2]["hubId"], 2);

  let first = stood.get("/nodes?limit=1").await;
  let next = stood.get("/nodes?after=here&limit=1").await;

  assert_eq!((first["items"][0]["name"].clone(), first["more"].clone()), (json!("here"), json!(true)));
  assert_eq!((next["items"][0]["name"].clone(), next["more"].clone()), (json!("work"), json!(true)));
  assert_eq!(stood.get("/nodes?after=box").await, json!({ "items": [], "more": false }));
  assert_eq!(stood.refused(Method::GET, "/nodes?after=gone", None).await, "bad-request");
  assert_eq!(stood.get("/nodes/work").await, whole["items"][1]);
  assert_eq!(stood.refused(Method::GET, "/nodes/gone", None).await, "not-found");
}

#[tokio::test]
async fn an_ssh_node_is_added_changed_and_removed_and_what_the_list_does_not_take_is_refused() {
  let stood = Stand::default().up().await;
  let added = stood
    .create(
      "/nodes",
      json!({ "name": "lab", "host": "192.0.2.4", "user": "someone", "port": 2222, "keyPath": "~/.ssh/lab", "role": "voice" }),
    )
    .await;

  assert_eq!(
    (
      added["name"].clone(),
      added["address"].clone(),
      added["credential"].clone(),
      added["role"].clone()
    ),
    (json!("lab"), json!("someone@192.0.2.4:2222"), json!("~/.ssh/lab"), json!("voice"))
  );

  let taken = json!({ "name": "lab", "host": "h", "user": "u" });

  assert_eq!(stood.refused(Method::POST, "/nodes", Some(taken)).await, "conflict");
  assert_eq!(
    stood
      .refused(Method::POST, "/nodes", Some(json!({ "name": "Lab_1", "host": "h", "user": "u" })))
      .await,
    "name-rule"
  );
  assert_eq!(
    stood
      .refused(
        Method::POST,
        "/nodes",
        Some(json!({ "name": "other", "host": "h", "user": "u", "port": 0 }))
      )
      .await,
    "bad-field"
  );
  assert_eq!(
    stood.refused(Method::POST, "/nodes", Some(json!({ "name": "other" }))).await,
    "bad-field"
  );

  let changed = stood
    .patch("/nodes/lab", json!({ "label": "Lab", "keyPath": null, "role": null }))
    .await;

  assert_eq!(
    (changed["label"].clone(), changed["credential"].clone(), changed["role"].clone()),
    (json!("Lab"), json!(null), json!(null))
  );
  // A change takes no run on the node down: the run goes on, and the change holds from the next run.
  assert_eq!(changed["runningWork"], json!("run-to-end"));
  assert_eq!(
    stood.refused(Method::PATCH, "/nodes/lab", Some(json!({ "port": "many" }))).await,
    "bad-request"
  );
  assert_eq!(
    stood.refused(Method::PATCH, "/nodes/gone", Some(json!({ "label": "x" }))).await,
    "not-found"
  );

  stood.delete("/nodes/lab").await;
  assert_eq!(stood.refused(Method::DELETE, "/nodes/lab", None).await, "not-found");
}

// A removal through the route, which is the road a screen removes by, records the hub agent beside its hub
// so the node stays off the list while the agent attaches (docs/nodes.md, 「What a node is」).
#[tokio::test]
async fn a_route_removal_of_a_hub_node_records_its_agent_beside_its_hub() {
  let stood = Stand::default().up().await;
  let store = stood.store();

  store.add_hub("http://127.0.0.1:9999", "~/hub.env", None).unwrap();
  store.add_agent("http://127.0.0.1:9999", "box").unwrap();

  stood.delete("/nodes/box").await;

  assert!(store.node("box").unwrap().is_none());
  assert_eq!(store.removed_agent("http://127.0.0.1:9999", "box").unwrap(), Some(true));
}

#[tokio::test]
async fn a_node_s_ownership_and_account_round_trip_and_a_person_s_pc_is_monitored_where_its_row_names_its_account_and_reads_unknown_off()
 {
  let stood = Stand::default().up().await;
  let off = Checked {
    state: NodeState::Disconnected,
    detail: None,
    at: 1_000,
  };
  let owned = |node: &serde_json::Value| {
    (
      node["ownership"].clone(),
      node["account"].clone(),
      node["tone"].clone(),
      node["monitored"].clone(),
    )
  };

  stood.store().add_agent(store::HUB_SEED.0, "u60").unwrap();
  stood.store().record_check("u60", &off).unwrap();

  // A PC is read wherever its row says whose it is, and still reads unknown when off.
  assert_eq!(
    owned(&stood.get("/nodes/u60").await),
    (json!("personal"), json!("60"), json!("unknown"), json!(true))
  );
  assert_eq!(
    owned(&stood.patch("/nodes/u60", json!({ "ownership": "shared" })).await),
    (json!("shared"), json!(null), json!("bad"), json!(true))
  );
  assert_eq!(
    stood.refused(Method::PATCH, "/nodes/u60", Some(json!({ "account": "61" }))).await,
    "bad-field"
  );
  assert_eq!(
    owned(&stood.patch("/nodes/u60", json!({ "ownership": "personal", "account": "61" })).await),
    (json!("personal"), json!("61"), json!("unknown"), json!(true))
  );
  assert_eq!(
    owned(&stood.get("/nodes").await["items"][0]),
    (json!("personal"), json!("61"), json!("unknown"), json!(true))
  );
  // A personal node naming no account says whose machine it is to nobody, so the monitor lets it go.
  assert_eq!(
    owned(&stood.patch("/nodes/u60", json!({ "account": null })).await),
    (json!("personal"), json!(null), json!("unknown"), json!(false))
  );
  assert_eq!(
    stood
      .refused(Method::PATCH, "/nodes/u60", Some(json!({ "ownership": "everyone" })))
      .await,
    "bad-request"
  );
}

#[tokio::test]
async fn a_node_s_target_is_how_it_is_reached_without_a_credential_and_a_row_missing_a_field_has_none() {
  let stood = Stand::default().up().await;

  stood
    .create(
      "/nodes",
      json!({ "name": "lab", "host": "192.0.2.4", "user": "someone", "port": 2222, "keyPath": "~/.ssh/lab", "role": "voice" }),
    )
    .await;

  let hub = stood
    .create("/hubs", json!({ "address": "http://hub.example", "tokenFile": "~/hub.env" }))
    .await;

  stood.store().add_agent("http://hub.example", "box").unwrap();
  stood.store().add_agent("http://unlisted.example", "far").unwrap();

  let lab = stood.get("/nodes/lab/target").await;
  let line = lab["sshArgs"]
    .as_array()
    .unwrap()
    .iter()
    .map(|one| one.as_str().unwrap())
    .collect::<Vec<_>>()
    .join(" ");

  assert_eq!(
    (
      lab["kind"].clone(),
      lab["host"].clone(),
      lab["port"].clone(),
      lab["shell"].clone(),
      lab["role"].clone()
    ),
    (json!("ssh"), json!("192.0.2.4"), json!(2222), json!("posix"), json!("voice"))
  );
  assert!(lab["sshOptions"].as_array().unwrap().contains(&json!("BatchMode=yes")));
  assert!(line.starts_with("-o BatchMode=yes"));
  assert!(line.contains(&format!("-o IdentitiesOnly=yes -i {}/.ssh/lab", stood.home().display())));
  assert!(line.ends_with("-p 2222 someone@192.0.2.4"));
  assert_eq!(lab.get("hubVariables"), None);
  assert_eq!(
    stood.get("/nodes/box/target").await,
    json!({
      "nodeName": "box", "kind": "hub", "role": null, "host": null, "port": null, "user": null, "keyPath": null,
      "shell": "posix", "sshOptions": [], "sshArgs": [], "hubId": hub["id"], "hubAddress": "http://hub.example",
      "hubTokenFile": "~/hub.env", "agentName": "box",
      "hubVariables": {
        "key": "JAKE_CONTROL_KEY", "credential": "JAKE_CONTROL_CREDENTIAL", "port": "JAKE_CONTROL_PORT",
        "streamPorts": "JAKE_STREAM_PORTS",
      },
    })
  );

  stood.store().set_agent_shell("http://hub.example", "box", "powershell").unwrap();
  assert_eq!(stood.get("/nodes/box/target").await["shell"], json!("powershell"));
  assert_eq!(stood.refused(Method::GET, "/nodes/far/target", None).await, "incomplete");
  assert_eq!(stood.refused(Method::GET, "/nodes/gone/target", None).await, "not-found");
}

#[tokio::test]
async fn a_check_made_now_writes_each_named_node_s_state_and_answers_them_as_they_stand() {
  let stood = Stand::default().up().await;
  let store = stood.store();

  store.add_node("lab", None, None, SshLogin::new("192.0.2.4", "someone")).unwrap();
  store.add_node("work", None, None, SshLogin::new("192.0.2.5", "someone")).unwrap();

  let checked = stood.create("/node-checks", json!({ "nodeNames": ["lab"] })).await;
  let items = checked["items"].as_array().unwrap();

  assert_eq!(items.len(), 1);
  assert_eq!(
    (
      items[0]["name"].clone(),
      items[0]["state"].clone(),
      items[0]["tone"].clone(),
      items[0]["up"].clone()
    ),
    (json!("lab"), json!("connected"), json!("good"), json!(true))
  );
  assert_eq!(store.node("work").unwrap().unwrap().state, NodeState::Unknown);

  let every = stood.create("/node-checks", json!({})).await;

  assert_eq!(every["items"].as_array().unwrap().len(), 2);
  assert_eq!(store.node("work").unwrap().unwrap().state, NodeState::Connected);
  assert_eq!(
    stood
      .refused(Method::POST, "/node-checks", Some(json!({ "nodeNames": ["gone"] })))
      .await,
    "bad-field"
  );
  assert_eq!(
    stood.refused(Method::POST, "/node-checks", Some(json!({ "nodeNames": "lab" }))).await,
    "bad-request"
  );
}

// A new node is an ssh node by its host and user or a hub node by its hub and agent, never a half or a mix of the
// two, and a label another node reads alike with is refused on the add and the change alike (docs/api.md, 「Nodes」).
#[tokio::test]
async fn a_new_node_takes_one_connection_type_whole_and_no_label_another_node_reads_alike_with() {
  let stood = Stand::default().up().await;

  for body in [
    json!({ "name": "desk" }),
    json!({ "name": "desk", "host": "192.0.2.5" }),
    json!({ "name": "desk", "hubAddress": store::HUB_SEED.0 }),
    json!({ "name": "desk", "agentName": "u60" }),
    json!({ "name": "desk", "hubAddress": store::HUB_SEED.0, "agentName": "u60", "host": "192.0.2.5" }),
    json!({ "name": "desk", "hubAddress": "http://127.0.0.1:9", "agentName": "u60" }),
  ] {
    assert_eq!(stood.refused(Method::POST, "/nodes", Some(body.clone())).await, "bad-field", "{body}");
  }

  // The seed hub has no hub listening behind it, so asking it fails before anything is written.
  let unanswered = json!({ "name": "desk", "hubAddress": store::HUB_SEED.0, "agentName": "u60" });

  assert_eq!(stood.refused(Method::POST, "/nodes", Some(unanswered)).await, "upstream-failed");
  assert!(stood.store().node("desk").unwrap().is_none());

  stood
    .create(
      "/nodes",
      json!({ "name": "lab", "host": "192.0.2.4", "user": "someone", "label": "Lab" }),
    )
    .await;
  stood
    .create("/nodes", json!({ "name": "desk", "host": "192.0.2.5", "user": "someone" }))
    .await;

  let renamed = stood.patch("/nodes/desk", json!({ "label": "Front desk" })).await;

  assert_eq!(
    (renamed["name"].clone(), renamed["label"].clone()),
    (json!("desk"), json!("Front desk"))
  );
  assert_eq!(
    stood.refused(Method::PATCH, "/nodes/desk", Some(json!({ "label": "LAB" }))).await,
    "label-taken"
  );
  assert_eq!(
    stood
      .refused(
        Method::POST,
        "/nodes",
        Some(json!({ "name": "front-desk", "host": "h", "user": "u", "label": "front desk" }))
      )
      .await,
    "label-taken"
  );
}

#[tokio::test]
async fn a_request_for_a_pc_is_one_line_and_is_stopped_on_the_pc_once_its_caller_leaves() {
  let stood = Stand::default().up().await;
  let (mut pc, _) = KeptPc::new(stood.dir.path());
  let node = json!({ "name": "desk", "host": "h", "user": "u", "shell": "powershell" });
  let (status, answer) = stood.ask(Method::POST, "/nodes", Some(node)).await;

  assert_eq!(status, StatusCode::CREATED, "{answer}");

  let two = json!({ "request": "one\n7", "waitMs": 1000 });
  let (status, answer) = stood.ask(Method::POST, "/nodes/desk/control", Some(two)).await;

  assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{answer}");
  assert_eq!(pc.started(), 0);

  let call = tokio::spawn(
    stood
      .client
      .post(format!("{}/nodes/desk/control", stood.base))
      .bearer_auth(TOKEN)
      .json(&json!({ "request": "drag", "waitMs": 600_000 }))
      .send(),
  );
  let mut login = pc.login().await;

  login.ready().await;

  let (number, request) = login.heard().await;

  assert_eq!(request.as_deref(), Some("drag"));
  call.abort();
  assert_eq!(login.heard().await, (number, None));
}

#[tokio::test]
async fn a_kept_call_takes_one_line_at_a_time_from_its_own_node_and_ends_once_its_reader_leaves() {
  let stood = Stand::default().up().await;
  let (mut pc, machine) = KeptPc::new(stood.dir.path());

  for name in ["desk", "other"] {
    let node = json!({ "name": name, "host": name, "user": "u", "shell": "powershell" });
    let (status, answer) = stood.ask(Method::POST, "/nodes", Some(node)).await;

    assert_eq!(status, StatusCode::CREATED, "{answer}");
  }

  let two = json!({ "line": "one\n7" });

  assert_eq!(
    stood.refused(Method::POST, "/nodes/desk/control/live", Some(two.clone())).await,
    "bad-field"
  );
  assert_eq!(pc.started(), 0);

  let nodes = NodeClient::new(&stood.base, TOKEN).unwrap();
  let road = Road::Ssh(windows_node());
  let opening = tokio::spawn(async move { road.open(&machine, &nodes, "desk", "watch").await });
  let mut login = pc.login().await;

  login.ready().await;

  let (number, request) = login.heard().await;
  let mut talk = opening.await.unwrap().unwrap();

  assert_eq!(request.as_deref(), Some("watch"));
  talk.say("seen".to_owned());
  assert_eq!(login.heard().await, (number, Some("seen".to_owned())));

  for line in [r#"{"live":"frame"}"#, r#"{"ok":true}"#] {
    login.answer(number, line).await;
    assert_eq!(tokio::time::timeout(PATIENCE, talk.hear()).await.unwrap(), Ok(line.to_owned()));
  }

  let call = stood
    .client
    .post(format!("{}/nodes/desk/control/live", stood.base))
    .bearer_auth(TOKEN)
    .json(&json!({ "line": "again" }))
    .send();
  let (call, (number, _)) = tokio::join!(call, login.heard());
  let call = call.unwrap();
  let talk = call.headers()[CONTROL_TALK].to_str().unwrap().to_owned();
  let into = |node: &str| format!("/nodes/{node}/control/live/{talk}");
  let line = json!({ "line": "stop" });

  assert_eq!(stood.refused(Method::POST, &into("other"), Some(line.clone())).await, "not-found");
  assert_eq!(stood.refused(Method::POST, &into("desk"), Some(two)).await, "bad-field");
  stood
    .answered(Method::POST, &into("desk"), Some(line.clone()), StatusCode::NO_CONTENT)
    .await;
  assert_eq!(login.heard().await, (number, Some("stop".to_owned())));

  drop(call);
  assert_eq!(login.heard().await, (number, None));
  assert_eq!(stood.refused(Method::POST, &into("desk"), Some(line)).await, "not-found");
}
