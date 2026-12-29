//! The check made before watching is switched on: drawn screens put to the model the way a watched PC's are, and
//! what the looks cost.

use std::io::Cursor;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use image::codecs::jpeg::JpegEncoder;
use node_check::talk::Talk;
use serde_json::json;
use tokio_util::sync::CancellationToken;

use crate::drawn::{CHANGES, SIZE, screen};
use crate::screen::{Figures, Timing, Watched};
use crate::watcher::Watcher;

/// The longest median of a whole look a watching is switched on with.
pub const TOTAL_MS_MOST: u64 = 1_200;

const QUALITY: u8 = 80;

fn frame(number: usize) -> Result<String, String> {
  let mut bytes = Cursor::new(Vec::new());

  JpegEncoder::new_with_quality(&mut bytes, QUALITY)
    .encode_image(&screen(number))
    .map_err(|why| format!("a screen could not be drawn: {why}"))?;

  let whole = json!(STANDARD.encode(bytes.into_inner()));

  // A PC writes `live` first, which is all the road reads of a line.
  Ok(format!(
    "{{\"live\":\"frame\",\"n\":{number},\"size\":{},\"whole\":{whole}}}",
    json!(SIZE)
  ))
}

/// The figures of 20 looks at drawn screens, each one change past the one before.
pub async fn measure(watcher: Watcher, key: String, timing: Timing) -> Result<Figures, String> {
  let (talk, carrier) = Talk::pair();
  let talk = std::sync::Mutex::new(Some(talk));
  let watched = Watched::new(CancellationToken::new());
  let open = Box::new(move || {
    let talk = talk
      .lock()
      .ok()
      .and_then(|mut talk| talk.take())
      .ok_or_else(|| "opened already".to_owned());

    Box::pin(async move { talk }) as _
  });
  let run = tokio::spawn(watched.clone().run(open, watcher, key, timing));

  for number in 1..=CHANGES {
    let _ = carrier.heard.send(Ok(frame(number)?));

    while watched.figures().looks < number as u64 {
      if let Some(why) = watched.ended() {
        return Err(why);
      }

      tokio::time::sleep(Duration::from_millis(5)).await;
    }

    watched.take("drawn");
  }

  let figures = watched.figures();

  watched.end("measured");
  drop(carrier);
  run.await.map_err(|why| why.to_string())?;

  Ok(figures)
}

/// Why watching is not switched on with these figures, where it is not.
pub fn verdict(figures: &Figures) -> Result<(), String> {
  match figures.total_ms {
    Some(total) if total <= TOTAL_MS_MOST => Ok(()),
    Some(total) => Err(format!("a look takes {total} ms at the median, over {TOTAL_MS_MOST} ms")),
    None => Err("no look was timed".to_owned()),
  }
}
