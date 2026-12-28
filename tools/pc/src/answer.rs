//! The app's answer made the call's: its pictures taken out of what a program reads, handed as image pieces to
//! a caller whose model reads them, and read by sight for one that does not. A window that reports no controls
//! is searched by sight for what the call asks to find.

use std::time::Instant;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use node_exec_tool::Answer;
use serde_json::{Map, Value, json};

use crate::look::{Eye, Pair};
use crate::millis;

/// The largest picture an answer carries: one whose base64 fits in the 5 MB a model's API takes for one.
const PICTURE_CEILING: usize = 5 * 1024 * 1024;

/// What the call asked of its pictures.
pub struct Wanted<'a> {
  /// Whether the caller's model reads pictures.
  pub reads_pictures: bool,
  /// What to find in a window that reports no controls.
  pub question: Option<&'a str>,
}

/// One picture of the app's answer, base64 as it came.
struct Picture {
  name: String,
  data: String,
}

impl Picture {
  fn bytes(&self) -> Option<Vec<u8>> {
    STANDARD.decode(&self.data).ok()
  }
}

/// Takes `key` out of `holder` as a picture of that name.
fn taken(holder: &mut Map<String, Value>, key: &str, name: String) -> Option<Picture> {
  match holder.remove(key) {
    Some(Value::String(data)) => Some(Picture { name, data }),
    _ => None,
  }
}

/// The answer of a call whose app answered `answered`.
pub async fn made(
  mut answered: Map<String, Value>,
  wanted: &Wanted<'_>,
  eye: Result<&Eye, &String>,
) -> Answer {
  let whole = taken(&mut answered, "whole", "the whole window".to_owned());
  let mut changes = Vec::new();

  if let Some(list) = answered.get_mut("changes").and_then(Value::as_array_mut) {
    for (at, change) in list.iter_mut().filter_map(Value::as_object_mut).enumerate() {
      let number = at + 1;
      let before = taken(change, "before", format!("change {number}, before"));
      let after = taken(change, "after", format!("change {number}, after"));

      changes.extend(before.zip(after));
    }
  }

  // What the app noted stands before what the reading notes.
  let mut notes: Vec<String> = answered
    .remove("notes")
    .and_then(|notes| serde_json::from_value(notes).ok())
    .unwrap_or_default();
  let bare = answered.get("controls").and_then(Value::as_array).is_none_or(Vec::is_empty);
  let mut searched = false;
  let mut sighted = None;

  if let Some(question) = wanted.question {
    match whole.as_ref().and_then(Picture::bytes) {
      _ if !bare => notes.push(
        "The window's controls are reported, so nothing was searched for by sight: pick from controls."
          .to_owned(),
      ),
      None => notes.push("The PC sent no picture of the window to search.".to_owned()),
      Some(picture) => {
        searched = true;

        match eye {
          Ok(eye) => {
            let reading = Instant::now();
            let sight = eye.found(&picture, question).await;
            sighted = Some(reading.elapsed());

            if let Some((x, y)) = sight.read {
              answered.insert("found".to_owned(), json!({ "x": x, "y": y }));
            }

            notes.extend(sight.notes);
          }
          Err(why) => notes.push(format!("Nothing was searched for by sight: {why}.")),
        }
      }
    }
  }

  let mut pieces = Vec::new();

  if wanted.reads_pictures {
    let pictures = whole.iter().chain(changes.iter().flat_map(|(before, after)| [before, after]));

    for picture in pictures {
      if picture.data.len() > PICTURE_CEILING {
        notes.push(format!("The picture of {} is too large to hand over.", picture.name));
        continue;
      }

      pieces.push(json!({ "type": "text", "text": picture.name }));
      pieces.push(json!({ "type": "image", "data": picture.data, "mimeType": "image/jpeg" }));
    }
  } else {
    let pairs: Vec<Pair> = changes
      .iter()
      .filter_map(|(before, after)| before.bytes().zip(after.bytes()))
      .map(|(before, after)| Pair { before, after })
      .collect();
    // A picture already searched is not also described.
    let whole = whole.as_ref().filter(|_| !searched).and_then(Picture::bytes);

    if !pairs.is_empty() || whole.is_some() {
      match eye {
        Ok(eye) => {
          let reading = Instant::now();
          let sight = eye.described(whole.as_deref(), &pairs).await;
          sighted = Some(sighted.unwrap_or_default() + reading.elapsed());

          if let Some(seen) = sight.read {
            answered.insert("seen".to_owned(), Value::String(seen));
          }

          notes.extend(sight.notes);
        }
        Err(why) => notes.push(format!("The pictures were not read: {why}.")),
      }
    }
  }

  if let (Some(spent), Some(took)) = (sighted, answered.get_mut("took")) {
    took["sight"] = json!(millis(spent));
  }

  if !notes.is_empty() {
    answered.insert("notes".to_owned(), json!(notes));
  }

  let refused = answered.get("ok") != Some(&Value::Bool(true));
  let structured = Value::Object(answered);
  let mut answer = Answer::said(structured.to_string(), structured);

  answer.is_error = refused;
  answer.content.extend(pieces);
  answer
}
