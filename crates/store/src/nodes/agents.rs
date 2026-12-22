//! The agents a hub says are attached, joining the list as hub nodes, followed and removed (docs/nodes.md,
//! 「What a node is」).

use super::{
  LABEL_MOST, Node, OFFERED_PREFIX, agent_node_name, checked_label, checked_role, checked_word, exists_on,
  get_on, next_position, no_node, reads_alike, refused, taken_name, unconfused,
};
use crate::{Result, Store, now_seconds};
use bmo_node_client::ErrorCode;
use policy::nodes::{Ownership, is_node_name, personal_account};
use rusqlite::{Connection, OptionalExtension, params};

/// The name of the hub node standing for an agent on a hub, where one does.
fn agent_node_on(connection: &Connection, hub: &str, agent: &str) -> rusqlite::Result<Option<String>> {
  connection
    .query_row(
      "SELECT name FROM nodes WHERE kind = 'hub' AND hub_url = ?1 AND agent = ?2",
      [hub, agent],
      |row| row.get(0),
    )
    .optional()
}

/// The label a pass gives an agent's node: the agent's own name, its runs of white space made one, cut to the
/// most a label holds.
fn agent_label(agent: &str) -> String {
  agent
    .split_whitespace()
    .collect::<Vec<_>>()
    .join(" ")
    .chars()
    .take(LABEL_MOST)
    .collect()
}

impl Store {
  /// What a pass reading the list meets in an agent its hub says is attached, where a person may have
  /// removed its node: `None` where no removal stands recorded and the agent may join; where one does,
  /// `Some(true)` the first time it is read since the removal — the moment is kept then, so only one read
  /// says so — and `Some(false)` every time after (docs/nodes.md, 「What a node is」).
  pub fn removed_agent(&self, hub: &str, agent: &str) -> Result<Option<bool>> {
    let connection = self.connection();
    let Some(noticed): Option<Option<i64>> = connection
      .query_row(
        "SELECT noticed_at FROM removed_hub_agents WHERE hub_url = ?1 AND agent = ?2",
        [hub, agent],
        |row| row.get(0),
      )
      .optional()?
    else {
      return Ok(None);
    };

    if noticed.is_some() {
      return Ok(Some(false));
    }

    Ok(Some(
      connection.execute(
        "UPDATE removed_hub_agents SET noticed_at = ?3 WHERE hub_url = ?1 AND agent = ?2 AND noticed_at IS NULL",
        params![hub, agent, now_seconds()],
      )? == 1,
    ))
  }

  /// The hub node for an agent attached to a hub, added last in the list where none stands for it yet,
  /// named after the agent and labelled with its name, and personal where the name is a person's machine's
  /// (docs/nodes.md, 「A node's ownership」), a personal one naming the callers the store was given for
  /// personal nodes (「A node's callers」); whether one was added. A label another node reads alike with gives way
  /// to the node's own name.
  pub fn add_agent(&self, hub: &str, agent: &str) -> Result<bool> {
    let connection = self.connection();

    if agent_node_on(&connection, hub, agent)?.is_some() {
      return Ok(false);
    }

    let base = agent_node_name(agent);
    let mut name = base.clone();
    let mut count = 2;

    while exists_on(&connection, &name)? || reads_alike(&connection, &name, "")?.is_some() {
      let suffix = format!("-{count}");
      let kept: String = base.chars().take(policy::nodes::NAME_MAX - suffix.len()).collect();

      name = format!("{}{suffix}", kept.trim_end_matches('-'));
      count += 1;
    }

    let label = match agent_label(agent) {
      label if label.is_empty() || reads_alike(&connection, &label, &name)?.is_some() => name.clone(),
      label => label,
    };

    self.insert_hub_node(&connection, &name, &label, hub, agent, None)?;

    Ok(true)
  }

  /// An agent attached to a listed hub registered by hand as a hub node under the name given (docs/nodes.md,
  /// 「Registering and changing a node」), its ownership and callers read off the agent's name as a pass reads
  /// them, labelled as given or else by its name. Whether the hub has the agent attached is its caller's to ask
  /// first; a hub not listed, an agent a node stands for already, a name taken or a label read alike is refused.
  /// This is the one road that lifts a hub's record of the agent's removal, so it is the only way back for an
  /// agent a person removed (「What a node is」).
  pub fn add_hub_node(
    &self,
    name: &str,
    label: Option<&str>,
    role: Option<String>,
    hub: &str,
    agent: &str,
  ) -> Result<Node> {
    if !is_node_name(name) {
      return Err(refused(
        ErrorCode::NameRule,
        format!("a node's name is lowercase letters, digits and hyphens, at most 32, not \"{name}\""),
      ));
    }

    let role = checked_role(role)?;
    let label = checked_label(label.unwrap_or(name))?;
    let agent = checked_word(agent, "an agent's name")?;
    let connection = self.connection();
    let listed: bool =
      connection.query_row("SELECT EXISTS (SELECT 1 FROM hubs WHERE url = ?1)", [hub], |row| row.get(0))?;

    if !listed {
      return Err(refused(
        ErrorCode::BadField,
        format!("no hub is listed at {hub}: list it first with node hub add {hub} --token-file <path>"),
      ));
    }

    if let Some(standing) = agent_node_on(&connection, hub, &agent)? {
      return Err(refused(
        ErrorCode::Conflict,
        format!(
          "the agent {agent} on {hub} is the node {standing} already: rename it with node set {standing} --label \
           <label>, which every reference to it survives"
        ),
      ));
    }

    if exists_on(&connection, name)? {
      return Err(taken_name(name));
    }

    unconfused(&connection, name, name)?;
    unconfused(&connection, &label, name)?;
    self.insert_hub_node(&connection, name, &label, hub, &agent, role)?;
    connection
      .execute("DELETE FROM removed_hub_agents WHERE hub_url = ?1 AND agent = ?2", [hub, &agent])?;

    get_on(&connection, name)?.ok_or_else(|| no_node(name))
  }

  fn insert_hub_node(
    &self,
    connection: &Connection,
    name: &str,
    label: &str,
    hub: &str,
    agent: &str,
    role: Option<String>,
  ) -> Result<()> {
    let at = now_seconds();
    let account = personal_account(agent);
    let ownership = if account.is_some() { Ownership::Personal } else { Ownership::Shared };
    let callers = account.as_ref().and_then(|_| self.personal_callers.joined());

    connection.execute(
      "INSERT INTO nodes (name, label, kind, agent, hub_url, ownership, account, callers, role, position, created_at, updated_at)
       VALUES (?1, ?2, 'hub', ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?10)",
      params![name, label, agent, hub, ownership.name(), account, callers, role, next_position(connection)?, at],
    )?;

    Ok(())
  }

  /// An agent no node stands for taken as the agent of the hub node on the same hub that holds the same machine's
  /// fingerprint, stands for an agent of the kind the joining one is, and has an agent that is not among those
  /// attached now: the same machine's agent under a new name (docs/nodes.md, 「What a node is」). An agent whose name
  /// says a person's account takes only a node personal to that account, so another person's pairing on the
  /// machine never takes it. The node keeps its name and all it holds; a label that was its old agent's name
  /// becomes the new one's. The name of the node that followed, where one did.
  pub fn follow_agent(
    &self,
    hub: &str,
    agent: &str,
    machine: &str,
    agent_kind: &str,
    attached: &[String],
  ) -> Result<Option<String>> {
    let connection = self.connection();

    if machine.is_empty() || agent_node_on(&connection, hub, agent)?.is_some() {
      return Ok(None);
    }

    let rows = {
      let mut query = connection.prepare(
        "SELECT name, agent, label FROM nodes WHERE kind = 'hub' AND hub_url = ?1 AND machine = ?2
         AND agent_kind = ?3 AND (?4 IS NULL OR account = ?4)
         ORDER BY position, name",
      )?;

      query
        .query_map(params![hub, machine, agent_kind, personal_account(agent)], |row| {
          Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?, row.get::<_, String>(2)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?
    };
    let Some((name, before, label)) = rows
      .into_iter()
      .find(|(_, before, _)| before.as_ref().is_none_or(|before| !attached.contains(before)))
    else {
      return Ok(None);
    };
    let renamed = agent_label(agent);
    let was_its_agent = before.as_deref().map(agent_label).as_deref() == Some(label.as_str());
    let label =
      if was_its_agent && !renamed.is_empty() && reads_alike(&connection, &renamed, &name)?.is_none() {
        renamed
      } else {
        label
      };

    connection.execute(
      "UPDATE nodes SET agent = ?1, label = ?2, updated_at = ?3 WHERE name = ?4",
      params![agent, label, now_seconds(), name],
    )?;

    Ok(Some(name))
  }

  /// Every caller a caller's own declaration lets onto personal nodes and that was never offered before, added
  /// once to every personal node listed now (docs/nodes.md, 「A node's callers」): a node already naming it is
  /// left as it is, and the caller is marked offered, so a node its owner takes it off later keeps that. The node
  /// and the caller, for each node written.
  pub fn offer_declared_callers(&self, callers: &[String]) -> Result<Vec<(String, String)>> {
    let mut written = Vec::new();

    for caller in callers {
      let key = format!("{OFFERED_PREFIX}{caller}");

      if !is_node_name(caller) || self.setting(&key)?.is_some() {
        continue;
      }

      for node in self.nodes()? {
        if node.ownership != Ownership::Personal || node.callers().contains(&caller.as_str()) {
          continue;
        }

        let mut named: Vec<&str> = node.callers();
        named.push(caller);
        self.set_callers(&node.name, Some(named.join("+")))?;
        written.push((node.name.clone(), caller.clone()));
      }

      self.set_setting(&key, &now_seconds().to_string())?;
    }

    Ok(written)
  }

  /// Every personal hub node found standing for an agent whose name says another account's, put back on the agent
  /// its own name says where that name is its account's, its label with it where the label was the other agent's
  /// (docs/nodes.md, 「What a node is」): the other agent joins the list as a node of its own at the next pass. The
  /// node, the agent it stood for and the agent it is put back on, for each put back.
  pub fn put_back_others(&self) -> Result<Vec<(String, String, String)>> {
    let connection = self.connection();
    let rows = {
      let mut query = connection.prepare(
        "SELECT name, hub_url, agent, label, account FROM nodes WHERE kind = 'hub' AND ownership = 'personal'
         AND agent IS NOT NULL AND account IS NOT NULL ORDER BY position, name",
      )?;

      query
        .query_map([], |row| {
          Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, String>(3)?,
            row.get::<_, String>(4)?,
          ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?
    };
    let mut put_back = Vec::new();

    for (name, hub, agent, label, account) in rows {
      let stood_for = personal_account(&agent);
      let own = personal_account(&name);

      if stood_for.is_none()
        || stood_for.as_deref() == Some(account.as_str())
        || own.as_deref() != Some(account.as_str())
      {
        continue;
      }

      if agent_node_on(&connection, &hub, &name)?.is_some() {
        continue;
      }

      let label = if label == agent_label(&agent) { agent_label(&name) } else { label };

      connection.execute(
        "UPDATE nodes SET agent = ?1, label = ?2, updated_at = ?3 WHERE name = ?4",
        params![name, label, now_seconds(), name],
      )?;
      put_back.push((name.clone(), agent, name));
    }

    Ok(put_back)
  }

  /// The machine's fingerprint a hub says an agent runs on, written to its hub node where it differs.
  pub fn set_agent_machine(&self, hub: &str, agent: &str, machine: Option<&str>) -> Result<()> {
    self.connection().execute(
      "UPDATE nodes SET machine = ?3 WHERE kind = 'hub' AND hub_url = ?1 AND agent = ?2 AND machine IS DISTINCT FROM ?3",
      params![hub, agent, machine],
    )?;

    Ok(())
  }

  /// Which of one machine's two agents an agent is, as its hub says: `desktop` for a desktop app's built-in
  /// agent, `installed` for the other (docs/nodes.md, 「What a node is」). Written to its hub node where it differs.
  pub fn set_agent_kind(&self, hub: &str, agent: &str, agent_kind: &str) -> Result<()> {
    self.connection().execute(
      "UPDATE nodes SET agent_kind = ?3 WHERE kind = 'hub' AND hub_url = ?1 AND agent = ?2 AND agent_kind IS \
       DISTINCT FROM ?3",
      params![hub, agent, agent_kind],
    )?;

    Ok(())
  }

  /// The shell an agent's host takes a command in, as its hub says, written to its hub node where it differs.
  pub fn set_agent_shell(&self, hub: &str, agent: &str, shell: &str) -> Result<()> {
    self.connection().execute(
      "UPDATE nodes SET shell = ?3 WHERE kind = 'hub' AND hub_url = ?1 AND agent = ?2 AND shell IS DISTINCT FROM ?3",
      params![hub, agent, shell],
    )?;

    Ok(())
  }

  /// The hub node of an agent its hub says has departed, removed; whether there was one.
  pub fn remove_agent(&self, hub: &str, agent: &str) -> Result<bool> {
    Ok(
      self
        .connection()
        .execute("DELETE FROM nodes WHERE kind = 'hub' AND hub_url = ?1 AND agent = ?2", [hub, agent])?
        > 0,
    )
  }
}
