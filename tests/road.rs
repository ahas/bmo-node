//! The road a call on another unit takes, and the road a unit is answered on: the unit's socket
//! where one answers beside its port on this machine, its address everywhere else
//! (`docs/api.md`, bmo-app-sdk's `docs/transport.md`).

use axum::Router;
use axum::routing::get;
use bmo_app_testing::{call_takes_the_address, call_takes_the_socket};
use bmo_node_client::NodeClient;
use node_check::Machine;
use serde_json::Value;

/// A unit answering the roads' health route, saying which road answered it.
fn road(said: &'static str) -> Router {
  Router::new().route(
    "/health",
    get(move || async move {
      axum::Json(serde_json::json!({ "ready": true, "reason": said, "version": "road" }))
    }),
  )
}

/// What the base's own client for this address is answered with.
async fn base_client_says(base: &str) -> String {
  let client = bmo_app_transport::client(base).expect("a client for one address always builds");
  let answered = client.get(format!("{base}/health")).send().await.expect("the unit answered");
  let answered: Value = answered.json().await.expect("the answer is JSON");

  answered["reason"].as_str().expect("the answer named its road").to_owned()
}

/// What the published client of the node service on this address is answered with.
async fn node_client_says(base: &str) -> String {
  let client = NodeClient::new(base, "road-token").expect("the address reads");
  let health = client.health().await.expect("the node service answered");

  health.reason.expect("the answer named its road")
}

/// What a machine's client of the hub on this address is answered with.
async fn hub_client_says(base: &str) -> String {
  let machine = Machine::new("ssh", "/tmp");
  let answered = machine
    .http_to(base)
    .get(format!("{base}/health"))
    .send()
    .await
    .expect("the hub answered");
  let answered: Value = answered.json().await.expect("the answer is JSON");

  answered["reason"].as_str().expect("the answer named its road").to_owned()
}

/// What each client of this address is answered with: the base's, the node service's and the hub's.
async fn every_client_says(base: String) -> Vec<String> {
  vec![
    base_client_says(&base).await,
    node_client_says(&base).await,
    hub_client_says(&base).await,
  ]
}

#[tokio::test]
async fn a_call_to_a_unit_with_a_socket_beside_its_port_is_answered_on_that_socket() {
  call_takes_the_socket(road, every_client_says).await;
}

#[tokio::test]
async fn a_call_to_a_unit_with_no_socket_beside_its_port_is_answered_on_its_address() {
  call_takes_the_address(road, every_client_says).await;
}
