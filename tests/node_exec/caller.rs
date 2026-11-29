//! Who may run a command on which node: the node's owners and the administrator, and nobody else, each refusal
//! naming the node and its owners, or what agency answered where they could not be read.

use node_exec_tool::caller::{Agency, Caller, judge};
use serde_json::json;

use super::{session, stood};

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

  assert_eq!(judge(&caller, "pc-four", Ok(agency)).await, Ok(Caller::Owner("4".into())));
  assert_eq!(
    judge(&caller, "pc-seven", Ok(agency)).await,
    Err(
      "The node pc-seven is account 7's; this session's agent pc-agent is account 4's and holds no \
       administrator's grant (node.admin)."
        .into()
    )
  );
}

#[tokio::test]
async fn a_role_agent_s_account_is_read_from_agency_s_role_agents() {
  let stood = stood().await;

  stood
    .world
    .role_agents
    .lock()
    .unwrap()
    .push(json!({ "name": "helper", "role": "worker", "ownerAccount": 7 }));
  stood
    .world
    .person_nodes
    .lock()
    .unwrap()
    .push(json!({ "ownerAccount": "7", "node": "pc-seven", "setAt": 2 }));

  let agency = stood.ground.agency.as_ref().unwrap();

  assert_eq!(
    judge(&session("helper", &[]), "pc-seven", Ok(agency)).await,
    Ok(Caller::Owner("7".into()))
  );
}

#[tokio::test]
async fn an_agent_of_no_account_reaches_no_node_and_a_node_of_no_person_is_the_administrator_s_alone() {
  let stood = stood().await;

  stood.world.supervisors.lock().unwrap().insert("house".into(), json!(null));
  stood
    .world
    .person_nodes
    .lock()
    .unwrap()
    .push(json!({ "ownerAccount": "4", "node": "pc-four", "setAt": 1 }));

  let agency = stood.ground.agency.as_ref().unwrap();

  assert_eq!(
    judge(&session("house", &[]), "pc-four", Ok(agency)).await,
    Err(
      "The node pc-four is account 4's; this session's agent house belongs to no account and holds no \
       administrator's grant (node.admin)."
        .into()
    )
  );
  assert_eq!(
    judge(&session("worker", &[]), "build-box", Ok(agency)).await,
    Err(
      "The node build-box is no person's node and is the administrator's alone; this session's agent worker \
       belongs to no account and holds no administrator's grant (node.admin)."
        .into()
    )
  );
}

#[tokio::test]
async fn every_account_a_shared_node_names_reaches_it_and_the_refusal_names_each_owner() {
  let stood = stood().await;

  stood.world.supervisors.lock().unwrap().extend([
    ("first".to_owned(), json!(1)),
    ("second".to_owned(), json!(56015103)),
    ("stranger".to_owned(), json!(9)),
  ]);
  stood.world.person_nodes.lock().unwrap().extend([
    json!({ "ownerAccount": "1", "node": "u1-shared", "shared": true, "setAt": 1 }),
    json!({ "ownerAccount": "56015103", "node": "u1-shared", "shared": true, "setAt": 2 }),
  ]);

  let agency = stood.ground.agency.as_ref().unwrap();

  assert_eq!(
    judge(&session("first", &[]), "u1-shared", Ok(agency)).await,
    Ok(Caller::Owner("1".into()))
  );
  assert_eq!(
    judge(&session("second", &[]), "u1-shared", Ok(agency)).await,
    Ok(Caller::Owner("56015103".into()))
  );
  assert_eq!(
    judge(&session("stranger", &[]), "u1-shared", Ok(agency)).await,
    Err(
      "The node u1-shared is account 1's and account 56015103's; this session's agent stranger is account 9's \
       and holds no administrator's grant (node.admin)."
        .into()
    )
  );
}

#[tokio::test]
async fn a_failed_owners_read_names_what_agency_answered_and_says_nothing_of_whose_the_node_is() {
  let app = axum::Router::new().route(
    "/nodes/{name}/access",
    axum::routing::get(|| async {
      (
        axum::http::StatusCode::BAD_REQUEST,
        axum::Json(json!({ "code": "invalid", "error": "an agent is required" })),
      )
    }),
  );
  let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
  let url = format!("http://{}", listener.local_addr().unwrap());
  let served = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

  let refused = judge(&session("pc-agent", &[]), "pc-four", Ok(&Agency::new(url, "token")))
    .await
    .unwrap_err();

  served.abort();
  assert_eq!(
    refused,
    "Whose node pc-four is could not be read, and the session holds no administrator's grant (node.admin): \
     agency answered 400 to /nodes/pc-four/access: an agent is required"
  );
}

#[tokio::test]
async fn the_administrator_s_grant_reaches_every_node_without_asking_agency() {
  let unreachable = "agency is not configured".to_owned();

  assert_eq!(
    judge(&session("house", &["node.admin"]), "pc-four", Err(&unreachable)).await,
    Ok(Caller::Administrator)
  );
}

#[tokio::test]
async fn an_owner_that_cannot_be_read_lets_nobody_but_the_administrator_through() {
  let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
  let gone = format!("http://{}", listener.local_addr().unwrap());

  drop(listener);

  let refused = judge(&session("pc-agent", &[]), "pc-four", Ok(&Agency::new(gone, "token")))
    .await
    .unwrap_err();

  assert!(
    refused.starts_with(
      "Whose node pc-four is could not be read, and the session holds no administrator's grant"
    ),
    "{refused}"
  );
}
