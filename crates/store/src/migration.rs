//! The store's tables, made where they are missing, from the 1.0.0 baseline (docs/store.md, 「The tables」).
//! The schema's version is the database's own `user_version`: the baseline's is 5, the version an install
//! from the last release before 1.0.0 holds already, and each step past it moves it on.

use rusqlite::{Connection, params};

/// The hub every store starts with: the local hub and the environment file its token stands in. It is
/// written once, when the tables are made, so a hub removed stays removed.
pub const HUB_SEED: (&str, &str) = ("http://127.0.0.1:8791", "~/.local/share/jake/hub.env");

/// The baseline's version.
pub const BASELINE: i64 = 5;

/// The steps past the baseline, each the version it brings the store to and what it runs, in order. A node
/// listed before its hub told which kind of agent it stands for stands as an installed one
/// (docs/nodes.md, 「What a node is」); the last step makes the table of hub agents a person removed by hand,
/// which is what keeps their nodes off the list.
const STEPS: [(i64, &str); 3] = [
  (6, "ALTER TABLE nodes ADD COLUMN machine TEXT"),
  (7, "ALTER TABLE nodes ADD COLUMN agent_kind TEXT NOT NULL DEFAULT 'installed'"),
  (
    8,
    "CREATE TABLE removed_hub_agents (hub_url TEXT NOT NULL, agent TEXT NOT NULL, removed_at INTEGER NOT \
     NULL, noticed_at INTEGER, PRIMARY KEY (hub_url, agent))",
  ),
];

/// The version this build reads: the last step's.
pub const VERSION: i64 = STEPS[STEPS.len() - 1].0;

/// The tables made where they are missing, with the seed hub, and every step past the baseline applied where the
/// store is short of it; a store of an older version than the baseline, from a release before 1.0.0 short of its
/// last, refused, and one of a later version than this build reads too.
pub fn settle(connection: &mut Connection, now: i64) -> rusqlite::Result<()> {
  let mut version: i64 = connection.pragma_query_value(None, "user_version", |row| row.get(0))?;

  if version == 0 {
    let unit = connection.transaction()?;

    unit.execute_batch(include_str!("baseline.sql"))?;
    unit.execute(
      "INSERT INTO hubs (url, token_file, created_at) VALUES (?1, ?2, ?3)",
      params![HUB_SEED.0, HUB_SEED.1, now],
    )?;
    unit.pragma_update(None, "user_version", BASELINE)?;
    unit.commit()?;
    version = BASELINE;
  }

  if !(BASELINE..=VERSION).contains(&version) {
    let why = if version < BASELINE {
      format!(
        "the store's schema is version {version}, from a release before 1.0.0 short of its last; that release \
         brings it to version {BASELINE} first"
      )
    } else {
      format!("the store's schema is version {version}, and this build reads version {VERSION}")
    };
    return Err(rusqlite::Error::SqliteFailure(
      rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_MISMATCH),
      Some(why),
    ));
  }

  for (step, change) in STEPS.into_iter().filter(|(step, _)| *step > version) {
    let unit = connection.transaction()?;

    unit.execute_batch(change)?;
    unit.pragma_update(None, "user_version", step)?;
    unit.commit()?;
  }

  Ok(())
}
