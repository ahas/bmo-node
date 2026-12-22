//! The contract: the committed `docs/openapi.json` is what the code generates, it names the harness plugin,
//! and every tool in it calls a route it states.

use std::path::Path;

use serde_json::Value;

fn committed() -> String {
  std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/openapi.json")).unwrap()
}

#[test]
fn the_committed_document_is_what_the_code_generates() {
  assert!(
    committed() == bmo_node_plugin::openapi_json(),
    "docs/openapi.json differs from the code; run cargo run -p bmo-node-plugin --example openapi > docs/openapi.json"
  );
}

#[test]
fn the_document_names_the_harness_plugin_and_its_tools_call_routes_it_states() {
  let document: Value = serde_json::from_str(&committed()).unwrap();
  let routes: Vec<String> = document["paths"]
    .as_object()
    .unwrap()
    .iter()
    .flat_map(|(path, methods)| {
      methods
        .as_object()
        .unwrap()
        .keys()
        .map(move |method| format!("{} {path}", method.to_uppercase()))
    })
    .collect();

  assert_eq!(
    (document["x-harness"]["plugin"].as_str(), document["x-harness"]["mcp"].as_str()),
    (Some("bmo-node"), Some("bmo-node mcp"))
  );
  assert_eq!(document["info"]["version"], env!("CARGO_PKG_VERSION"));

  // Every tool calls a route the document states.
  for tool in document["x-tools"].as_array().unwrap() {
    let route = tool["route"].as_str().unwrap();

    assert!(routes.iter().any(|one| one == route), "{route}");
  }
}
