//! The registration of `node-exec` (docs/tools.md): what its manifest asks for against what the deployment
//! allows it, and the arguments of its bundle form. `pc`, registered the same way, is checked by the same.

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

/// Every capability `tool`'s manifest asks for is allowed where the deployment puts it.
pub fn every_capability_is_allowed(tool: &str) {
  let manifest: Table = toml::from_str(&read(&format!("tools/{tool}/tool.toml"))).unwrap();
  let testbed: Table = toml::from_str(&read("testbed.toml")).unwrap();

  let steps = testbed["deploy"]["step"].as_array().unwrap();
  let step = steps.iter().find(|step| step["id"].as_str() == Some("register-tools")).unwrap();
  let command = step["command"].as_str().unwrap();
  let placed = format!("tools/{tool}/.placed");
  let put = command.lines().find(|line| line.contains(&placed)).unwrap();
  let words = shlex::split(put).unwrap();
  let allowed: BTreeSet<&str> = words
    .windows(2)
    .filter(|pair| pair[0] == "--allow")
    .map(|pair| pair[1].as_str())
    .collect();
  let entries = manifest["entry"].as_array().unwrap().iter();
  let lines = manifest.get("line").and_then(toml::Value::as_array).into_iter().flatten();

  for asking in entries.chain(lines) {
    let forms = asking.get("bundle").and_then(toml::Value::as_table);
    let forms = forms.into_iter().flat_map(|forms| forms.keys().map(String::as_str));
    let held = asking.get("capabilities").into_iter().flat_map(texts);

    for capability in held.chain(forms) {
      assert!(allowed.contains(capability), "the put of {tool} does not allow {capability}");
    }
  }
}

/// The `node.exec` form of `tool`'s one entry shows every argument it takes and requires what it requires.
pub fn the_form_shows_every_argument(tool: &str) {
  let manifest: Table = toml::from_str(&read(&format!("tools/{tool}/tool.toml"))).unwrap();
  let input: Value = serde_json::from_str(&read(&format!("tools/{tool}/input.json"))).unwrap();

  let form = &manifest["entry"].as_array().unwrap()[0]["bundle"]["node.exec"];
  let shown: BTreeSet<&str> = texts(&form["shown"]).collect();
  let properties: BTreeSet<&str> =
    input["properties"].as_object().unwrap().keys().map(String::as_str).collect();
  let required: Vec<&str> =
    input["required"].as_array().unwrap().iter().filter_map(Value::as_str).collect();

  assert_eq!(shown, properties);
  assert_eq!(texts(&form["required"]).collect::<Vec<_>>(), required);
}

#[test]
fn every_capability_the_manifest_asks_for_is_allowed_where_it_is_put() {
  every_capability_is_allowed("node-exec");
}

#[test]
fn the_bundle_form_shows_every_argument_of_the_entry() {
  the_form_shows_every_argument("node-exec");
}
