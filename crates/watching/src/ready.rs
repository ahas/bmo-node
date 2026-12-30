//! The check made before watching is switched on: drawn screens put to the model the way a watched PC's are, and
//! what the looks cost.

use std::io::Cursor;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use image::RgbImage;
use image::codecs::jpeg::JpegEncoder;
use node_check::talk::Talk;
use serde_json::json;
use tokio_util::sync::CancellationToken;

use crate::drawn::{CHANGES, SIZE, moving, screen};
use crate::screen::{Figures, Timing, Watched};
use crate::watcher::Watcher;

/// The longest median of a whole look a watching is switched on with.
pub const TOTAL_MS_MOST: u64 = 1_200;

const QUALITY: u8 = 80;

/// How many looks of the moving screen go by to one change of its window.
const LOOKS_A_CHANGE: usize = 5;
/// How far the moving screen's scene goes on from one look to the next, about a second of it.
const TICKS_A_LOOK: u32 = 10;

/// A drawn scene: its name, and its screen at the look `number`.
type Scene = (&'static str, fn(usize) -> RgbImage);

const SCENES: [Scene; 2] = [
  ("changing screen", screen),
  ("moving screen", |number| {
    moving(screen(number / LOOKS_A_CHANGE), number as u32 * TICKS_A_LOOK)
  }),
];

fn frame(number: usize, picture: &RgbImage) -> Result<String, String> {
  let mut bytes = Cursor::new(Vec::new());

  JpegEncoder::new_with_quality(&mut bytes, QUALITY)
    .encode_image(picture)
    .map_err(|why| format!("a screen could not be drawn: {why}"))?;

  let whole = json!(STANDARD.encode(bytes.into_inner()));

  // A PC writes `live` first, which is all the road reads of a line.
  Ok(format!(
    "{{\"live\":\"frame\",\"n\":{number},\"size\":{},\"whole\":{whole}}}",
    json!(SIZE)
  ))
}

/// The figures of the looks at 20 screens of each drawn scene under its name: a screen one change past the one
/// before each time, and a moving screen that changes its window at every fifth.
pub async fn measure(
  watcher: Watcher,
  key: String,
  timing: Timing,
) -> Result<Vec<(&'static str, Figures)>, String> {
  let mut measured = Vec::new();

  for (name, drawn) in SCENES {
    measured.push((name, timed(drawn, watcher.clone(), key.clone(), timing).await?));
  }

  Ok(measured)
}

async fn timed(
  drawn: fn(usize) -> RgbImage,
  watcher: Watcher,
  key: String,
  timing: Timing,
) -> Result<Figures, String> {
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
    let _ = carrier.heard.send(Ok(frame(number, &drawn(number))?));

    let looked = watched.figures().looks;

    // What a look leaves for later is asked about before the next screen comes.
    while watched.figures().looks == looked || !watched.current() {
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
pub fn verdict(measured: &[(&str, Figures)]) -> Result<(), String> {
  for (name, figures) in measured {
    match figures.total_ms {
      Some(total) if total <= TOTAL_MS_MOST => {}
      Some(total) => {
        return Err(format!(
          "a look at the {name} takes {total} ms at the median, over {TOTAL_MS_MOST} ms"
        ));
      }
      None => return Err(format!("no look at the {name} was timed")),
    }
  }

  Ok(())
}
