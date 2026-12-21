//! The registration of `node-exec` (docs/tools.md): what its manifest asks for against what the deployment
//! allows it, and the arguments of its bundle form.

use std::collections::BTreeSet;
use std::path::Path;

use serde_json::Value;
use toml::Table;

fn read(path: &str) -> String {
  std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(path)).unwrap()
}

fn texts(value: &toml::Value) -> impl Iterator<Item = &str> {
  value.as_array().unwrap().iter().map(|item| item.as_str().unwrap())
}

#[test]
fn every_capability_the_manifest_asks_for_is_allowed_where_it_is_put() {
  let manifest: Table = toml::from_str(&read("tools/node-exec/tool.toml")).unwrap();
  let testbed: Table = toml::from_str(&read("testbed.toml")).unwrap();

  let steps = testbed["deploy"]["step"].as_array().unwrap();
  let step = steps.iter().find(|step| step["id"].as_str() == Some("register-tools")).unwrap();
  let command = step["command"].as_str().unwrap();
  let put = command.lines().find(|line| line.contains("tools/node-exec/.placed")).unwrap();
  let words = shlex::split(put).unwrap();
  let allowed: BTreeSet<&str> = words
    .windows(2)
    .filter(|pair| pair[0] == "--allow")
    .map(|pair| pair[1].as_str())
    .collect();

  for entry in manifest["entry"].as_array().unwrap() {
    let forms = entry.get("bundle").and_then(toml::Value::as_table);
    let forms = forms.into_iter().flat_map(|forms| forms.keys().map(String::as_str));

    for capability in texts(&entry["capabilities"]).chain(forms) {
      assert!(allowed.contains(capability), "the put does not allow {capability}");
    }
  }
}

#[test]
fn the_bundle_form_shows_every_argument_of_the_entry() {
  let manifest: Table = toml::from_str(&read("tools/node-exec/tool.toml")).unwrap();
  let input: Value = serde_json::from_str(&read("tools/node-exec/input.json")).unwrap();

  let form = &manifest["entry"].as_array().unwrap()[0]["bundle"]["node.exec"];
  let shown: BTreeSet<&str> = texts(&form["shown"]).collect();
  let properties: BTreeSet<&str> =
    input["properties"].as_object().unwrap().keys().map(String::as_str).collect();
  let required: Vec<&str> =
    input["required"].as_array().unwrap().iter().filter_map(Value::as_str).collect();

  assert_eq!(shown, properties);
  assert_eq!(texts(&form["required"]).collect::<Vec<_>>(), required);
}
