//! Who may run a command on which node: the account service's relations judge every call. A caller reaches a
//! node its account holds `owner` of, its own relation or one of a unit it stands in; a node the platform owns
//! is reached by an account the account service holds an `admin` of; a node nobody owns is reached by nobody;
//! and nothing else reaches any of them, whatever a session record holds. Each refusal names the caller's
//! account and the relation it lacks, or what was answered where agency or the account service could not be
//! read.

use std::collections::HashMap;

use node_exec_tool::caller::{Agency, judge, judge_adding, node_of};
use serde_json::{Value, json};

use super::{RELATIONS_TOKEN, session, stood};

#[tokio::test]
async fn a_supervisor_reaches_its_own_account_s_node_and_not_another_s() {
  let stood = stood().await;

  stood.world.supervisors.lock().unwrap().insert("pc-agent".into(), json!(4));
  stood.world.person_nodes.lock().unwrap().extend([
    json!({ "ownerAccount": "4", "node": "pc-four", "setAt": 1 }),
    json!({ "ownerAccount": "7", "node": "pc-seven", "setAt": 2 }),
  ]);

  let (agency, owners) = (stood.ground.agency.as_ref(), stood.ground.owners.as_ref());
  let caller = session("pc-agent", &[]);

  assert_eq!(
    judge(&caller, "pc-four", agency, owners).await.map(|reached| reached.account),
    Ok("4".into())
  );
  assert_eq!(
    judge(&caller, "pc-seven", agency, owners).await,
    Err(
      "The node pc-seven is not account 4's: this session's agent pc-agent is account 4's, and the account \
       service holds no owner relation of it on agency/node:pc-seven."
        .into()
    )
  );
  assert_eq!(
    stood.world.checked.lock().unwrap()[0],
    (
      Some(format!("Bearer {RELATIONS_TOKEN}")),
      json!({ "subject": "user:4", "relation": "owner", "object": "agency/node:pc-four" })
    )
  );
}

#[tokio::test]
async fn the_access_read_names_the_record_s_holder_and_its_role_and_checkout_labels() {
  let stood = stood().await;
  let (agency, owners) = (stood.ground.agency.as_ref(), stood.ground.owners.as_ref());
  let seat = serde_json::from_value(json!({
    "holderName": "role-run",
    "labels": { "line": "worker", "role": "worker", "checkout": "/work/one", "reads": ["image"] },
  }))
  .unwrap();
  let _ = judge(&seat, "pc-four", agency, owners).await;
  let _ = judge(&session("pc-agent", &[]), "pc-four", agency, owners).await;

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

/// No standing on the platform reaches a node: a node another account owns refuses every caller alike,
/// whatever grants its session record holds (docs/tools.md, 「Who may run a command on which node」).
#[tokio::test]
async fn a_node_no_relation_names_the_caller_s_account_owner_of_refuses_it_whatever_its_record_holds() {
  let stood = stood().await;

  stood.world.supervisors.lock().unwrap().insert("house".into(), json!(1));
  stood
    .world
    .person_nodes
    .lock()
    .unwrap()
    .push(json!({ "ownerAccount": "4", "node": "pc-four", "setAt": 1 }));

  let (agency, owners) = (stood.ground.agency.as_ref(), stood.ground.owners.as_ref());
  let caller = session("house", &["node.admin"]);

  assert_eq!(
    judge(&caller, "pc-four", agency, owners).await,
    Err(
      "The node pc-four is not account 1's: this session's agent house is account 1's, and the account service \
       holds no owner relation of it on agency/node:pc-four."
        .into()
    )
  );
}

/// A node nobody owns is reached by nobody, whatever its caller holds: no standing on the platform, and no
/// relation but `owner`, reaches an ownerless node (docs/nodes.md, 「Who reaches a node」).
#[tokio::test]
async fn a_node_nobody_owns_is_reached_by_nobody() {
  let stood = stood().await;

  stood.world.supervisors.lock().unwrap().insert("house".into(), json!(1));
  stood.world.admins.lock().unwrap().push("1".into());

  let (agency, owners) = (stood.ground.agency.as_ref(), stood.ground.owners.as_ref());

  assert_eq!(
    judge(&session("house", &["node.admin"]), "gpu-box", agency, owners).await,
    Err(
      "The node gpu-box has no owner: the account service holds no owner relation on agency/node:gpu-box, and \
       a node nobody owns is reached by nobody."
        .into()
    )
  );
}

/// A node the platform owns is reached by the administrators the account service answers, and by no other
/// account: `owner` belongs to the recorded owners alone, and no administrator holds one written for
/// themselves (docs/nodes.md, 「Who reaches a node」).
#[tokio::test]
async fn a_node_the_platform_owns_is_reached_by_its_administrators_alone() {
  let stood = stood().await;

  stood
    .world
    .supervisors
    .lock()
    .unwrap()
    .extend([("house".to_owned(), json!(1)), ("stranger".to_owned(), json!(9))]);
  stood.world.system_nodes.lock().unwrap().push("gpu-box".into());
  stood.world.admins.lock().unwrap().push("1".into());

  let (agency, owners) = (stood.ground.agency.as_ref(), stood.ground.owners.as_ref());

  assert_eq!(
    judge(&session("house", &[]), "gpu-box", agency, owners)
      .await
      .map(|reached| reached.account),
    Ok("1".into())
  );
  assert_eq!(
    judge(&session("stranger", &[]), "gpu-box", agency, owners).await,
    Err(
      "The node gpu-box is the platform's own: this session's agent stranger is account 9's, and the account \
       service holds no admin relation of it on agency/node:gpu-box."
        .into()
    )
  );
}

#[tokio::test]
async fn a_supervisor_of_no_account_reaches_no_node_and_the_account_service_is_not_asked() {
  let stood = stood().await;

  stood.world.supervisors.lock().unwrap().insert("unit-agent".into(), json!(null));

  let (agency, owners) = (stood.ground.agency.as_ref(), stood.ground.owners.as_ref());

  assert_eq!(
    judge(&session("unit-agent", &[]), "gpu-box", agency, owners).await,
    Err(
      "This session's agent unit-agent belongs to no account, and a node is reached only by an account that owns \
       it."
        .into()
    )
  );
  assert!(stood.world.checked.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_unit_s_node_is_reached_by_the_accounts_standing_in_the_unit_and_by_nobody_else() {
  let stood = stood().await;

  stood
    .world
    .supervisors
    .lock()
    .unwrap()
    .extend([("member".to_owned(), json!(4)), ("outsider".to_owned(), json!(9))]);
  stood
    .world
    .unit_nodes
    .lock()
    .unwrap()
    .push(json!({ "unit": 3, "node": "team-box", "setAt": 1 }));
  stood.world.unit_members.lock().unwrap().insert(3, vec!["4".into()]);

  let (agency, owners) = (stood.ground.agency.as_ref(), stood.ground.owners.as_ref());

  assert_eq!(
    judge(&session("member", &[]), "team-box", agency, owners)
      .await
      .map(|reached| reached.account),
    Ok("4".into())
  );
  assert!(
    judge(&session("outsider", &[]), "team-box", agency, owners)
      .await
      .unwrap_err()
      .starts_with("The node team-box is not account 9's:")
  );
}

#[tokio::test]
async fn every_account_a_co_owned_node_names_reaches_it() {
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

  let (agency, owners) = (stood.ground.agency.as_ref(), stood.ground.owners.as_ref());
  let account = async |holder: &str| judge(&session(holder, &[]), "u2-shared", agency, owners).await;

  assert_eq!(account("first").await.map(|reached| reached.account), Ok("2".into()));
  assert_eq!(account("second").await.map(|reached| reached.account), Ok("56015103".into()));
  assert!(
    account("stranger")
      .await
      .unwrap_err()
      .starts_with("The node u2-shared is not account 9's:")
  );
}

#[tokio::test]
async fn a_node_is_added_by_an_editor_of_the_node_list_alone() {
  let stood = stood().await;

  stood
    .world
    .supervisors
    .lock()
    .unwrap()
    .extend([("lister".to_owned(), json!(5)), ("house".to_owned(), json!(1))]);
  stood
    .world
    .relations
    .lock()
    .unwrap()
    .push(("user:5".into(), "editor".into(), "node/list:nodes".into()));

  let (agency, owners) = (stood.ground.agency.as_ref(), stood.ground.owners.as_ref());

  assert_eq!(judge_adding(&session("lister", &[]), "new-box", agency, owners).await, Ok(()));
  assert_eq!(
    judge_adding(&session("house", &["node.admin"]), "new-box", agency, owners).await,
    Err(
      "Account 1 may not add node new-box: this session's agent house is account 1's, and the account service \
       holds no editor relation of it on node/list:nodes."
        .into()
    )
  );
}

#[tokio::test]
async fn an_access_read_or_a_relation_check_that_fails_lets_nobody_through() {
  let app = axum::Router::new()
    .route(
      "/nodes/{name}/access",
      axum::routing::get(|axum::extract::Path(name): axum::extract::Path<String>| async move {
        match name.as_str() {
          "pc-four" => (
            axum::http::StatusCode::BAD_REQUEST,
            axum::Json(json!({ "code": "invalid", "error": "the node is unreadable" })),
          ),
          _ => (axum::http::StatusCode::OK, axum::Json(json!({ "node": name, "account": 4 }))),
        }
      }),
    )
    .route(
      "/relations/check",
      axum::routing::post(|| async {
        (
          axum::http::StatusCode::SERVICE_UNAVAILABLE,
          axum::Json(json!({ "error": "sumida is down" })),
        )
      }),
    )
    .route(
      "/relations/subjects",
      axum::routing::post(|| async {
        (
          axum::http::StatusCode::SERVICE_UNAVAILABLE,
          axum::Json(json!({ "error": "sumida is down" })),
        )
      }),
    );
  let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
  let url = format!("http://{}", listener.local_addr().unwrap());
  let served = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
  let home = tempfile::tempdir().unwrap();

  std::fs::write(home.path().join("relations.token"), "token").unwrap();

  let agency = Agency::new(&url, "token");
  let owners = node_exec_tool::caller::Owners::new(node_server::relations::Relations {
    url: url.clone(),
    token_file: home.path().join("relations.token"),
    key: None,
  });
  let caller = session("pc-agent", &[]);
  let failed = judge(&caller, "pc-four", Ok(&agency), Ok(&owners)).await;
  let unchecked = judge(&caller, "odd-box", Ok(&agency), Ok(&owners)).await;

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
    unchecked,
    Err(
      "Whether this session reaches node odd-box could not be read, so nobody is let through: the account \
       service answered the relation subjects 503: sumida is down"
        .into()
    )
  );
}

#[tokio::test]
async fn agency_or_the_account_service_not_configured_lets_nobody_through() {
  let stood = stood().await;
  let unconfigured = "not configured".to_owned();
  let caller = session("house", &[]);

  assert_eq!(
    judge(&caller, "gpu-box", Err(&unconfigured), stood.ground.owners.as_ref()).await,
    Err("Whether this session reaches node gpu-box could not be read, so nobody is let through: not configured".into())
  );
  assert_eq!(
    judge(&caller, "gpu-box", stood.ground.agency.as_ref(), Err(&unconfigured)).await,
    Err(
      "Whether this session reaches node gpu-box could not be read, so nobody is let through: the account \
       service cannot be asked: not configured"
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
