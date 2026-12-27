//! The pictures of a PC's window read by the vision unit that fills `common/looks`, under the node service's
//! own key: what changed between two cuts, what a window shows, and where a thing asked for stands in it. Every
//! picture put up is deleted again, and a look still running is stopped, however the reading ends.

use std::path::Path;
use std::time::Duration;

use bmo_app_attach::{Account, Slots};
use reqwest::{Client, Method, RequestBuilder};
use serde_json::{Value, json};

const SLOT: &str = "common/looks";

/// The unit whose key the looks are asked under.
const NAMESPACE: &str = "node";

/// The longest one look is waited for.
const CEILING: Duration = Duration::from_secs(180);

/// What a request may take, and a look beyond the time it is waited for.
const MARGIN: Duration = Duration::from_secs(30);

/// The most sources one `see` look takes.
const SOURCES_MOST: usize = 16;

/// The vision unit as a call reaches it.
pub struct Eye {
  slots: Slots,
  key: String,
}

/// What a look answered: its text, whether it was cut at the backend's cap, and the size of its first picture.
struct Read {
  text: String,
  truncated: bool,
  size: Option<(u64, u64)>,
}

/// What a reading came to, and a line for each thing that did not go as asked.
#[derive(Debug, Default)]
pub struct Sight<T> {
  pub read: Option<T>,
  pub notes: Vec<String>,
}

/// One change of a window: the cut before it and the cut after.
pub struct Pair {
  pub before: Vec<u8>,
  pub after: Vec<u8>,
}

impl Eye {
  /// The vision unit, whichever fills the slot, asked for through `account` with the unit's `key`.
  pub fn new(account: Account, key: impl Into<String>) -> Self {
    Self {
      slots: Slots::new(account),
      key: key.into(),
    }
  }

  /// As the data root's account service and the unit's key name it.
  pub fn of_machine(data_root: &Path) -> Result<Self, String> {
    let account = Account::of_machine(data_root, NAMESPACE)?
      .ok_or_else(|| "this machine names no account service to say who reads pictures".to_owned())?;
    let key = bmo_chain::identity_key(data_root, NAMESPACE)?;

    Ok(Self::new(account, key))
  }

  /// What `whole` shows and what changed in each pair, read in one look.
  pub async fn described(&self, whole: Option<&[u8]>, pairs: &[Pair]) -> Sight<String> {
    let taken = pairs.len().min((SOURCES_MOST - usize::from(whole.is_some())) / 2);
    let mut pictures: Vec<&[u8]> = whole.into_iter().collect();
    let mut asked = Vec::new();

    if whole.is_some() {
      asked.push(
        "The first picture is a whole window of a screen: say what it shows, its fields, buttons and text, \
         briefly."
          .to_owned(),
      );
    }

    if taken > 0 {
      pictures.extend(pairs[..taken].iter().flat_map(|pair| [&*pair.before, &*pair.after]));
      asked.push(format!(
        "The {} {} pictures are {taken} pairs cut from that window, each pair a place before a change and then \
         after it, in order. For each pair, say briefly what changed, quoting the text that appeared or went.",
        if whole.is_some() { "other" } else { "following" },
        taken * 2
      ));
    }

    if pictures.is_empty() {
      return Sight::default();
    }

    let mut sight = self.look(&pictures, &asked.join(" "), "text").await;

    if pairs.len() > taken {
      sight.notes.push(format!("{} further changes were not read.", pairs.len() - taken));
    }

    if sight.read.as_ref().is_some_and(|read| read.truncated) {
      sight.notes.push("What was read was cut off at its length limit.".to_owned());
    }

    Sight {
      read: sight.read.map(|read| read.text),
      notes: sight.notes,
    }
  }

  /// Where `wanted` stands in `whole`, in that picture's pixels.
  pub async fn found(&self, whole: &[u8], wanted: &str) -> Sight<(u64, u64)> {
    let question = format!(
      "Find this in the picture: {wanted}\nAnswer with JSON only. Where it is there, {{\"found\": true, \"x\": X, \
       \"y\": Y}}, X and Y the middle of it in thousandths of the picture's width and height, from 0 at the left \
       and top to 1000. Where it is not, {{\"found\": false}}."
    );
    let mut sight = self.look(&[whole], &question, "json").await;
    let place = match sight.read.as_ref().map(placed) {
      Some(Ok(Some(place))) => Some(place),
      Some(Ok(None)) => {
        sight.notes.push("It was not found by sight.".to_owned());
        None
      }
      Some(Err(Unplaced)) => {
        sight.notes.push("The search by sight answered no usable place.".to_owned());
        None
      }
      None => None,
    };

    Sight {
      read: place,
      notes: sight.notes,
    }
  }

  /// One `see` look at `pictures`, the pictures put up for it deleted whatever it came to.
  async fn look(&self, pictures: &[&[u8]], question: &str, format: &str) -> Sight<Read> {
    let failed = |why: String| Sight {
      read: None,
      notes: vec![format!("The pictures were not read: {why}.")],
    };
    let address = match self.slots.first(SLOT).await {
      Ok(Some(filler)) => filler.address.trim_end_matches('/').to_owned(),
      Ok(None) => return failed(format!("nothing fills {SLOT}")),
      Err(why) => return failed(format!("who fills {SLOT} could not be read: {why}")),
    };
    let http = bmo_app_transport::apply(Client::builder(), &address)
      .timeout(MARGIN)
      .build()
      .expect("a client with no TLS always builds");
    let unit = Unit {
      http,
      address,
      key: &self.key,
    };
    let mut uploads = Vec::new();
    let mut sight = match unit.asked(pictures, &mut uploads, question, format).await {
      Ok(read) => Sight {
        read: Some(read),
        notes: Vec::new(),
      },
      Err(why) => failed(why),
    };

    for id in uploads {
      if let Err(why) = unit.sent(unit.request(Method::DELETE, &format!("/uploads/{id}"))).await {
        sight
          .notes
          .push(format!("A picture put up for reading could not be deleted: upload {id}, {why}."));
      }
    }

    sight
  }
}

/// The vision unit at its address, for one look.
struct Unit<'a> {
  http: Client,
  address: String,
  key: &'a str,
}

impl Unit<'_> {
  fn request(&self, method: Method, path: &str) -> RequestBuilder {
    self.http.request(method, format!("{}{path}", self.address)).bearer_auth(self.key)
  }

  /// The body of a successful answer, null where it has none.
  async fn sent(&self, request: RequestBuilder) -> Result<Value, String> {
    let answer = request.send().await.map_err(|why| format!("the vision unit did not answer: {why}"))?;
    let status = answer.status();
    let body = answer.json::<Value>().await.unwrap_or_default();

    if status.is_success() {
      return Ok(body);
    }

    let why = body["error"].as_str().unwrap_or_default();

    Err(format!("the vision unit answered {}: {why}", status.as_u16()))
  }

  /// The pictures put up, each id kept in `uploads` as it is made, and the look at them waited for.
  async fn asked(
    &self,
    pictures: &[&[u8]],
    uploads: &mut Vec<i64>,
    question: &str,
    format: &str,
  ) -> Result<Read, String> {
    for picture in pictures {
      let request = self
        .request(Method::POST, "/uploads")
        .header("content-type", "image/jpeg")
        .body(picture.to_vec());
      let id = self.sent(request).await?["id"].as_i64().ok_or("the upload was answered with no id")?;

      uploads.push(id);
    }

    let sources: Vec<Value> =
      uploads.iter().map(|id| json!({ "kind": "upload", "uploadId": id })).collect();
    let body = json!({
      "mode": "see",
      "question": question,
      "sources": sources,
      "options": { "format": format },
    });
    let waited = [("waitMs", CEILING.as_millis() as u64)];
    let request = self
      .request(Method::POST, "/looks")
      .query(&waited)
      .json(&body)
      .timeout(CEILING + MARGIN);
    let look = self.sent(request).await?;

    match look["state"].as_str() {
      Some("done") => {}
      Some("queued" | "running") => {
        let id = look["id"].as_i64().ok_or("the look was answered with no id")?;
        let stopped = self.sent(self.request(Method::DELETE, &format!("/looks/{id}"))).await;
        let left = stopped
          .err()
          .map(|why| format!(", and it could not be stopped: {why}"))
          .unwrap_or_default();

        return Err(format!("it was not read within {} seconds{left}", CEILING.as_secs()));
      }
      _ => return Err(look["error"].as_str().unwrap_or("the look did not end done").to_owned()),
    }

    let text = look["answer"]["text"].as_str().ok_or("the look ended with no answer")?.to_owned();
    let first = &look["sources"][0];

    Ok(Read {
      text,
      truncated: look["answer"]["truncated"] == true,
      size: first["width"].as_u64().zip(first["height"].as_u64()),
    })
  }
}

/// A finding answer that names neither a place in the picture nor that the thing is not there.
struct Unplaced;

/// The pixel a finding answer names, none where it says the thing is not there.
fn placed(read: &Read) -> Result<Option<(u64, u64)>, Unplaced> {
  let answer: Value = serde_json::from_str(&read.text).map_err(|_| Unplaced)?;

  match answer["found"].as_bool() {
    Some(false) => return Ok(None),
    Some(true) => {}
    None => return Err(Unplaced),
  }

  let (width, height) = read.size.ok_or(Unplaced)?;
  let part = |key: &str| answer[key].as_f64().filter(|part| (0.0..=1000.0).contains(part)).ok_or(Unplaced);
  let pixel = |part: f64, size: u64| ((part / 1000.0 * size as f64) as u64).min(size.saturating_sub(1));

  Ok(Some((pixel(part("x")?, width), pixel(part("y")?, height))))
}
