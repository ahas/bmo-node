//! The configuration read from its file (docs/api.md, 「Configuration」): the callers it lets onto every
//! personal node as one joins the list.

use node_server::config::Config;

#[test]
fn the_callers_a_personal_node_joins_with_are_those_whose_table_says_personal_nodes() {
  let dir = tempfile::tempdir().unwrap();
  let path = dir.path().join("node.toml");

  std::fs::write(
    &path,
    "listen = \"127.0.0.1:0\"\ntoken = \"t\"\ndata_root = \"/data\"\n\n\
     [callers.desk-driver]\ntoken_file = \"desk\"\npersonal_nodes = true\n\n\
     [callers.mail-reader]\ntoken_file = \"mail\"\npersonal_nodes = true\n\n\
     [callers.other-driver]\ntoken_file = \"other\"\n",
  )
  .unwrap();

  assert_eq!(
    Config::read(&path).unwrap().personal_callers().unwrap().joined(),
    Some("desk-driver+mail-reader".to_owned())
  );
}

#[test]
fn a_caller_declares_itself_in_the_callers_folder_and_the_table_wins_a_name_both_hold() {
  let dir = tempfile::tempdir().unwrap();
  let folder = dir.path().join("env/node-callers");
  let path = dir.path().join("node.toml");

  std::fs::create_dir_all(&folder).unwrap();
  std::fs::write(folder.join("desk-driver.toml"), "token_file = \"desk\"\npersonal_nodes = true\n")
    .unwrap();
  std::fs::write(folder.join("mail-reader.toml"), "token_file = \"mail\"\npersonal_nodes = true\n")
    .unwrap();
  std::fs::write(folder.join("notes.txt"), "not a declaration").unwrap();
  std::fs::write(
    &path,
    format!(
      "listen = \"127.0.0.1:0\"\ntoken = \"t\"\ndata_root = {:?}\n\n[callers.mail-reader]\ntoken_file = \"mail\"\n",
      dir.path().display().to_string()
    ),
  )
  .unwrap();

  let config = Config::read(&path).unwrap();

  assert_eq!(config.personal_callers().unwrap().joined(), Some("desk-driver".to_owned()));
  assert_eq!(config.declared_personal(), vec!["desk-driver".to_owned()]);
  assert_eq!(config.every_caller().len(), 2);
}

#[test]
fn a_file_still_holding_monitored_accounts_reads() {
  let dir = tempfile::tempdir().unwrap();
  let path = dir.path().join("node.toml");

  std::fs::write(
    &path,
    "listen = \"127.0.0.1:0\"\ntoken = \"t\"\ndata_root = \"/data\"\nmonitored_accounts = [\"1\"]\n",
  )
  .unwrap();

  assert!(
    Config::read(&path).is_ok(),
    "monitoring follows each node's row, so the key is read and left unused"
  );
}

#[test]
fn a_path_under_the_home_with_no_home_set_stops_the_read_naming_home() {
  let dir = tempfile::tempdir().unwrap();
  let path = dir.path().join("node.toml");

  std::fs::write(&path, "listen = \"127.0.0.1:0\"\ntoken = \"t\"\ndata_root = \"~/data\"\n").unwrap();

  let done = std::process::Command::new(env!("CARGO_BIN_EXE_test-bmo-node"))
    .args(["health", "--config", path.to_str().unwrap()])
    .env_remove("HOME")
    .stdin(std::process::Stdio::null())
    .output()
    .unwrap();
  let said = String::from_utf8_lossy(&done.stderr);

  assert_eq!(done.status.code(), Some(2), "{said}");
  assert!(said.contains("~/data") && said.contains("HOME"), "{said}");
}

#[test]
fn the_offer_words_the_machine_screens_in_every_language() {
  let words = node_server::attach::offer().words;
  assert!(
    words.contains_key("machines.machines.error.install_no_hub"),
    "the reader strips one `machines.`"
  );
  for (key, said) in &words {
    assert!(key.starts_with("machines."), "{key}");
    assert_eq!(
      said.keys().map(String::as_str).collect::<Vec<_>>(),
      ["en", "ja", "ko", "zh-CN"],
      "{key}"
    );
  }
}
