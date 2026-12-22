//! The hubs hub nodes are reached through, listed, added and removed.

use super::{Hub, HubRemoved, checked_hub_url, checked_label, checked_word, refused};
use crate::{Result, Store, now_seconds};
use bmo_node_client::ErrorCode;
use rusqlite::{OptionalExtension, Row, params};

const HUB_SELECT: &str = "SELECT id, url, token_file, label, created_at FROM hubs";

fn hub_of(row: &Row<'_>) -> rusqlite::Result<Hub> {
  Ok(Hub {
    id: row.get(0)?,
    url: row.get(1)?,
    token_file: row.get(2)?,
    label: row.get(3)?,
    created_at: row.get(4)?,
  })
}

impl Store {
  /// Every hub, in the order they were listed.
  pub fn hubs(&self) -> Result<Vec<Hub>> {
    let connection = self.connection();
    let mut query = connection.prepare(&format!("{HUB_SELECT} ORDER BY id"))?;
    let hubs = query.query_map([], hub_of)?.collect::<rusqlite::Result<Vec<_>>>()?;

    Ok(hubs)
  }

  /// One hub by its id.
  pub fn hub(&self, id: i64) -> Result<Option<Hub>> {
    Ok(
      self
        .connection()
        .query_row(&format!("{HUB_SELECT} WHERE id = ?1"), [id], hub_of)
        .optional()?,
    )
  }

  /// One hub by its control address, held to the one form every address is kept in.
  pub fn hub_at(&self, url: &str) -> Result<Option<Hub>> {
    let url = checked_hub_url(url)?;

    Ok(
      self
        .connection()
        .query_row(&format!("{HUB_SELECT} WHERE url = ?1"), [&url], hub_of)
        .optional()?,
    )
  }

  /// A hub listed, with a label where one is given. A hub already listed is refused.
  pub fn add_hub(&self, url: &str, token_file: &str, label: Option<&str>) -> Result<Hub> {
    let url = checked_hub_url(url)?;
    let token_file = checked_word(token_file, "a token file")?;
    let label = label.map(checked_label).transpose()?;
    let connection = self.connection();
    let listed: bool =
      connection
        .query_row("SELECT EXISTS (SELECT 1 FROM hubs WHERE url = ?1)", [&url], |row| row.get(0))?;

    if listed {
      return Err(refused(ErrorCode::Conflict, format!("the hub {url} is already listed")));
    }

    connection.execute(
      "INSERT INTO hubs (url, token_file, label, created_at) VALUES (?1, ?2, ?3, ?4)",
      params![url, token_file, label, now_seconds()],
    )?;

    Ok(connection.query_row(&format!("{HUB_SELECT} WHERE id = last_insert_rowid()"), [], hub_of)?)
  }

  /// A hub taken off the list with every node reached through it, since none of them can be reached
  /// without it: its address and the names of the nodes removed, or none where no hub has that id.
  pub fn remove_hub(&self, id: i64) -> Result<Option<HubRemoved>> {
    let mut connection = self.connection();
    let unit = connection.transaction()?;
    let Some(url) = unit
      .query_row("SELECT url FROM hubs WHERE id = ?1", [id], |row| row.get::<_, String>(0))
      .optional()?
    else {
      return Ok(None);
    };
    let removed = {
      let mut query = unit
        .prepare("SELECT name FROM nodes WHERE kind = 'hub' AND hub_url = ?1 ORDER BY position, name")?;
      query
        .query_map([&url], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?
    };

    unit.execute("DELETE FROM nodes WHERE kind = 'hub' AND hub_url = ?1", [&url])?;
    unit.execute("DELETE FROM hubs WHERE id = ?1", [id])?;
    unit.commit()?;

    Ok(Some(HubRemoved { url, removed }))
  }
}
