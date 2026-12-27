//! The person's yes for a check, said in a room: an `approve` action names the message, and it is handed to the
//! PC only where the receiver keeps that message as a person's own, written under a sender of the account that
//! reaches the PC. The PC is told how long ago it was said, so no two clocks are compared.

use std::time::{SystemTime, UNIX_EPOCH};

use node_exec_tool::caller::Owners;
use node_exec_tool::receiver::Receiver;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::controller::Role;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Approve {
  #[serde(rename = "kind")]
  _kind: String,
  check: String,
  room: i64,
  message: i64,
}

/// What the yes is checked against.
pub struct Said<'a> {
  pub role: Role,
  /// The account the node was reached for.
  pub account: &'a str,
  pub receiver: Result<&'a Receiver, &'a String>,
  pub owners: Result<&'a Owners, &'a String>,
}

impl Said<'_> {
  /// The actions as the PC takes them, each `approve` among them checked and made anew.
  pub async fn checked(&self, actions: &[Value]) -> Result<Vec<Value>, String> {
    let mut checked = Vec::with_capacity(actions.len());

    for action in actions {
      checked.push(match action["kind"].as_str() {
        Some("approve") => self.approve(action).await?,
        _ => action.clone(),
      });
    }

    Ok(checked)
  }

  async fn approve(&self, action: &Value) -> Result<Value, String> {
    let asked = Approve::deserialize(action)
      .map_err(|why| format!("an approve action takes check, room and message: {why}"))?;

    if self.role != Role::Supervisor {
      return Err("Only a supervisor carries the person's yes from a room.".to_owned());
    }

    let unread = |why: &str| format!("The message could not be checked, so nothing is pressed: {why}");
    let receiver = self.receiver.map_err(|why| unread(why))?;
    let owners = self.owners.map_err(|why| unread(why))?;
    let line = receiver.message(asked.room, asked.message).await.map_err(|why| unread(&why))?;
    let senders = owners.senders(self.account).await.map_err(|why| unread(&why))?;

    if line.agent_name.is_some() || line.sender_id.is_none_or(|sender| !senders.contains(&sender)) {
      return Err(format!(
        "The message {} of room {} is not a message the PC's person wrote, so it is no yes of theirs.",
        asked.message, asked.room
      ));
    }

    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis();
    let ago = u64::try_from(now)
      .unwrap_or(u64::MAX)
      .saturating_sub(u64::try_from(line.sent_at).unwrap_or_default());

    Ok(json!({
      "kind": "approve",
      "check": asked.check,
      "message": format!("{}/{}", asked.room, asked.message),
      "agoMs": ago,
    }))
  }
}
