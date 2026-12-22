//! One event of a stand-in's stream.

use serde_json::Value;

pub fn frame(event: &str, data: Value) -> String {
  format!("event: {event}\ndata: {data}\n\n")
}
