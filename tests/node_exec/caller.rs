//! Who may run a command on which node: agency's access read judges every call, the administrator's
//! included; a caller reaches the nodes its account owns, the administrator the shared nodes and the nodes its
//! account is designated onto besides, and each refusal names whose the node is, or what agency answered.

use std::collections::HashMap;

use node_exec_tool::caller::{Agency, Caller, judge, node_of};
use serde_json::{Value, json};

use super::{ADMINISTRATOR_ACCOUNT, session, stood};

#[tokio::test]
async fn a_supervisor_reaches_its_own_account_s_node_and_not_another_s() {
  let stood = stood().await;

  stood.world.supervisors.lock().unwrap().insert("pc-agent".into(), json!(4));
  stood.world.person_nodes.lock().unwrap().extend([
    json!({ "ownerAccount": "4", "node": "pc-four", "setAt": 1 }),
    json!({ "ownerAccount": "7", "node": "pc-seven", "setAt": 2 }),
  ]);

  let agency = stood.ground.agency.as_ref().unwrap();
  let caller = session("pc-agent", &[]);

  assert_eq!(
    judge(&caller, "pc-four", Ok(agency)).await.map(|reached| reached.caller),
    Ok(Caller::Owner("4".into()))
  );
  assert_eq!(
    judge(&caller, "pc-seven", Ok(agency)).await,
    Err(
      "The node pc-seven is account 7's; this session's agent pc-agent is account 4's and does not hold the \
       administrator's grant, and the administrator holds nothing on an owned node unless its account is \
       designated onto it."
        .into()
    )
  );
}

#[tokio::test]
async fn the_access_read_names_the_record_s_holder_and_its_role_and_checkout_labels() {
  let stood = stood().await;
  let agency = stood.ground.agency.as_ref().unwrap();
  let seat = serde_json::from_value(json!({
    "holderName": "role-run",
    "labels": { "line": "worker", "role": "worker", "checkout": "/work/one", "reads": ["image"] },
  }))
  .unwrap();
  let _ = judge(&seat, "pc-four", Ok(agency)).await;
  let _ = judge(&session("pc-agent", &[]), "pc-four", Ok(agency)).await;

  let asked = |pairs: &[(&str, &str)]| -> HashMap<String, String> {
    pairs.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect()
  };

  assert_eq!(
    *stood.world.accessed.lock().unwrap(),
    [
      asked(&[("agent", "role-run"), ("role", "worker"), ("checkout", "/work/one")]),
      asked(&[("agent", "pc-agent")]),
    ]
  );
}

#[tokio::test]
async fn the_administrator_reaches_a_shared_node_and_one_its_account_owns_and_no_other_person_s() {
  let stood = stood().await;

  stood
    .world
    .supervisors
    .lock()
    .unwrap()
    .insert("admin-agent".into(), json!(ADMINISTRATOR_ACCOUNT));
  stood.world.person_nodes.lock().unwrap().extend([
    json!({ "ownerAccount": ADMINISTRATOR_ACCOUNT, "node": "this-machine", "own": true, "setAt": 1 }),
    json!({ "ownerAccount": "4", "node": "pc-four", "setAt": 2 }),
  ]);

  let agency = stood.ground.agency.as_ref().unwrap();
  let administrator = session("admin-agent", &["node.admin"]);

  for node in ["gpu-box", "this-machine"] {
    assert_eq!(
      judge(&administrator, node, Ok(agency)).await.map(|reached| reached.caller),
      Ok(Caller::Administrator)
    );
  }

  assert_eq!(
    judge(&administrator, "pc-four", Ok(agency)).await,
    Err(
      "The node pc-four is account 4's; this session's agent admin-agent is account 1's and holds the \
       administrator's grant, and the administrator holds nothing on an owned node unless its account is \
       designated onto it."
        .into()
    )
  );
}

/// A supervisor standing under an organisation unit alone is answered no account and no grant, whatever its
/// session record holds: the record's `node.admin` reaches nothing, and the shared nodes are the administrator's
/// alone (docs/tools.md, 「Who may run a command on which node」).
#[tokio::test]
async fn a_supervisor_of_no_account_holds_no_grant_and_reaches_no_node() {
  let stood = stood().await;

  stood.world.supervisors.lock().unwrap().insert("unit-agent".into(), json!(null));
  stood.world.person_nodes.lock().unwrap().push(
    json!({ "ownerAccount": ADMINISTRATOR_ACCOUNT, "node": "this-machine", "own": true, "setAt": 1 }),
  );

  let agency = stood.ground.agency.as_ref().unwrap();
  let caller = session("unit-agent", &["node.admin"]);

  assert_eq!(
    judge(&caller, "gpu-box", Ok(agency)).await,
    Err(
      "The node gpu-box is a shared node, the platform's own, which only the administrator's grant reaches; \
       this session's agent unit-agent belongs to no account and does not hold that grant."
        .into()
    )
  );
  assert_eq!(
    judge(&caller, "this-machine", Ok(agency)).await,
    Err(
      "The node this-machine is account 1's; this session's agent unit-agent belongs to no account and does not \
       hold the administrator's grant, and the administrator holds nothing on an owned node unless its account \
       is designated onto it."
        .into()
    )
  );
}

#[tokio::test]
async fn a_shared_node_refuses_a_caller_without_the_grant_and_a_unit_s_node_names_its_units() {
  let stood = stood().await;

  stood.world.supervisors.lock().unwrap().insert("pc-agent".into(), json!(4));
  stood.world.unit_nodes.lock().unwrap().extend([
    json!({ "unit": 3, "node": "team-box", "setAt": 1 }),
    json!({ "unit": 5, "node": "team-box", "setAt": 2 }),
  ]);

  let agency = stood.ground.agency.as_ref().unwrap();
  let caller = session("pc-agent", &[]);

  assert_eq!(
    judge(&caller, "gpu-box", Ok(agency)).await,
    Err(
      "The node gpu-box is a shared node, the platform's own, which only the administrator's grant reaches; \
       this session's agent pc-agent is account 4's and does not hold that grant."
        .into()
    )
  );
  assert_eq!(
    judge(&caller, "team-box", Ok(agency)).await,
    Err(
      "The node team-box is held by unit 3 and unit 5 and no account is designated onto it; this session's \
       agent pc-agent is account 4's and does not hold the administrator's grant, and the administrator holds \
       nothing on an owned node unless its account is designated onto it."
        .into()
    )
  );
}

#[tokio::test]
async fn every_account_a_co_owned_node_names_reaches_it_and_the_refusal_names_each_owner() {
  let stood = stood().await;

  stood.world.supervisors.lock().unwrap().extend([
    ("first".to_owned(), json!(2)),
    ("second".to_owned(), json!(56015103)),
    ("stranger".to_owned(), json!(9)),
  ]);
  stood.world.person_nodes.lock().unwrap().extend([
    json!({ "ownerAccount": "2", "node": "u2-shared", "coOwned": true, "setAt": 1 }),
    json!({ "ownerAccount": "56015103", "node": "u2-shared", "coOwned": true, "setAt": 2 }),
  ]);

  let agency = stood.ground.agency.as_ref().unwrap();

  assert_eq!(
    judge(&session("first", &[]), "u2-shared", Ok(agency))
      .await
      .map(|reached| reached.caller),
    Ok(Caller::Owner("2".into()))
  );
  assert_eq!(
    judge(&session("second", &[]), "u2-shared", Ok(agency))
      .await
      .map(|reached| reached.caller),
    Ok(Caller::Owner("56015103".into()))
  );
  assert!(
    judge(&session("stranger", &[]), "u2-shared", Ok(agency))
      .await
      .unwrap_err()
      .starts_with(
        "The node u2-shared is account 2's and account 56015103's; this session's agent stranger"
      )
  );
}

#[tokio::test]
async fn an_access_read_that_fails_or_names_no_account_with_the_grant_lets_nobody_through() {
  let app = axum::Router::new().route(
    "/nodes/{name}/access",
    axum::routing::get(|axum::extract::Path(name): axum::extract::Path<String>| async move {
      match name.as_str() {
        "pc-four" => (
          axum::http::StatusCode::BAD_REQUEST,
          axum::Json(json!({ "code": "invalid", "error": "the node is unreadable" })),
        ),
        "co-box" => (
          axum::http::StatusCode::OK,
          axum::Json(json!({
            "node": name, "owners": ["1", "4"], "shared": false, "units": [], "agent": "house", "account": null,
            "administrator": true, "reaches": true, "root": null,
          })),
        ),
        _ => (axum::http::StatusCode::OK, axum::Json(json!({ "node": name, "owners": [] }))),
      }
    }),
  );
  let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
  let url = format!("http://{}", listener.local_addr().unwrap());
  let served = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
  let agency = Agency::new(url, "token");
  let administrator = session("house", &["node.admin"]);
  let failed = judge(&administrator, "pc-four", Ok(&agency)).await;
  let odd = judge(&administrator, "odd-box", Ok(&agency)).await;
  let unnamed = judge(&administrator, "co-box", Ok(&agency)).await;

  served.abort();
  assert_eq!(
    failed,
    Err(
      "Whether this session reaches node pc-four could not be read, so nobody is let through: agency answered \
       400 to /nodes/pc-four/access: the node is unreadable"
        .into()
    )
  );
  assert_eq!(
    odd,
    Err(
      "Whether this session reaches node odd-box could not be read, so nobody is let through: agency answered \
       no units list to /nodes/odd-box/access: {\"node\":\"odd-box\",\"owners\":[]}"
        .into()
    )
  );
  assert_eq!(
    unnamed,
    Err(
      "The node co-box is owned, and agency answered the caller the administrator's grant yet named no account \
       for it, so whose secrets the administrator's call reads there cannot be told and nothing ran."
        .into()
    )
  );
}

#[tokio::test]
async fn agency_not_configured_refuses_the_administrator_too() {
  let unconfigured = "agency is not configured".to_owned();

  assert_eq!(
    judge(&session("house", &["node.admin"]), "gpu-box", Err(&unconfigured)).await,
    Err(
      "Whether this session reaches node gpu-box could not be read, so nobody is let through: agency is not \
       configured"
        .into()
    )
  );
}

#[tokio::test]
async fn an_account_s_node_is_its_default_else_its_own_machine_else_the_one_set_last() {
  let stood = stood().await;
  let records = |marked: &[(&str, &str)]| -> Vec<Value> {
    [("set-last", 3), ("own-machine", 1), ("default-node", 2)]
      .into_iter()
      .map(|(node, set_at)| {
        let mut record = json!({ "ownerAccount": 5, "node": node, "setAt": set_at });

        for (on, key) in marked {
          if *on == node {
            record[key] = json!(true);
          }
        }

        record
      })
      .chain([json!({ "ownerAccount": 6, "node": "another", "default": true, "setAt": 9 })])
      .collect()
  };
  let agency = stood.ground.agency.as_ref().unwrap();

  for (marked, picked) in [
    (&[("own-machine", "own"), ("default-node", "default")][..], "default-node"),
    (&[("own-machine", "own")][..], "own-machine"),
    (&[][..], "set-last"),
  ] {
    *stood.world.person_nodes.lock().unwrap() = records(marked);

    assert_eq!(node_of("5", Ok(agency)).await, Ok(picked.to_owned()));
  }
}
