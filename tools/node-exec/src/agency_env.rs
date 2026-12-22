//! The data root's `env/agency.env`, which names the services a hosted tool asks and their tokens, a variable
//! of the process's own environment standing first; and which bearer a call to one of them carries.

use std::path::{Path, PathBuf};

use crate::key::unit_key;

pub(crate) struct AgencyEnv {
  pub file: PathBuf,
  pairs: Vec<(String, String)>,
}

impl AgencyEnv {
  pub fn read(data_root: &Path, environment: Vec<(String, String)>) -> Result<Self, String> {
    let file = data_root.join("env/agency.env");
    let mut pairs: Vec<(String, String)> = match dotenvy::from_path_iter(&file) {
      Ok(pairs) => pairs.filter_map(Result::ok).collect(),
      Err(why) => return Err(format!("{} cannot be read: {why}", file.display())),
    };

    pairs.extend(environment);

    Ok(Self { file, pairs })
  }

  pub fn named(&self, key: &str) -> Option<String> {
    self.pairs.iter().rev().find(|(name, _)| name == key).map(|(_, value)| value.clone())
  }
}

/// The bearer and the token a refusal of it is retried under: the unit's key where the data root holds one,
/// with the old token behind it; else the old token alone, or why there is none.
pub(crate) fn bearer(
  data_root: &Path,
  old: Result<String, String>,
) -> Result<(String, Option<String>), String> {
  match unit_key(data_root) {
    Some(key) => Ok((key, old.ok())),
    None => Ok((old?, None)),
  }
}
