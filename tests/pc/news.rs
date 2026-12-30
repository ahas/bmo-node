//! The measurement of the standing watching's news (docs/tools.md, 「Watching the screen」): the deployment's own
//! model on a drawn screen that changes at known times: almost still, under swaying light, and with the scene
//! around its window moving.

use std::io::Cursor;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use image::codecs::jpeg::JpegEncoder;
use image::{Rgb, RgbImage};
use node_check::talk::{Carrier, Talk};
use serde_json::{Value, json};
use tokio::time::{Instant, sleep};
use tokio_util::sync::CancellationToken;
use watching::drawn::{CHANGES, SIZE, filled, label, moving, screen, swayed};
use watching::ready::TOTAL_MS_MOST;
use watching::screen::{Figures, Timing, Watched};
use watching::watcher::Watcher;

use super::live::real_watcher;

const APART: Duration = Duration::from_secs(6);
const QUIET: Duration = Duration::from_secs(120);
const TOLD_LEAST: usize = 18;

#[derive(Clone, Copy, PartialEq)]
enum Scene {
  Still,
  Swaying,
  Moving,
}

/// The PC: a picture ten times a second at most, sent where the screen is not the one sent last and no more than
/// two are unacknowledged.
async fn pictured(mut carrier: Carrier, changes: Arc<AtomicUsize>, scene: Scene) {
  let began = Instant::now();
  let mut sent: Option<RgbImage> = None;
  let (mut frames, mut seen) = (0, 0);

  loop {
    while let Ok(line) = carrier.said.try_recv() {
      let line: Value = serde_json::from_str(&line).unwrap();

      seen = line["frame"].as_u64().unwrap_or(seen);
    }

    let mut picture = screen(changes.load(Ordering::Relaxed));

    // A caret that blinks, as an almost still screen has.
    if scene != Scene::Moving && (began.elapsed().as_millis() / 530).is_multiple_of(2) {
      filled(&mut picture, [300, 62, 302, 80], Rgb([20, 20, 20]));
    }

    let tick = u32::try_from(began.elapsed().as_millis() / 100).unwrap_or(u32::MAX);

    picture = match scene {
      Scene::Still => picture,
      Scene::Swaying => swayed(picture, tick),
      Scene::Moving => moving(picture, tick),
    };

    if frames - seen < 2 && sent.as_ref() != Some(&picture) {
      let mut bytes = Cursor::new(Vec::new());

      JpegEncoder::new_with_quality(&mut bytes, 85).encode_image(&picture).unwrap();
      frames += 1;

      let whole = json!(STANDARD.encode(bytes.into_inner()));
      let line =
        format!("{{\"live\":\"frame\",\"n\":{frames},\"size\":{},\"whole\":{whole}}}", json!(SIZE));

      if carrier.heard.send(Ok(line)).is_err() {
        return;
      }

      sent = Some(picture);
    }

    sleep(Duration::from_millis(100)).await;
  }
}

/// The pieces of news with changes that came within `span`.
async fn told_within(watched: &Watched, span: Duration) -> Vec<String> {
  let until = Instant::now() + span;
  let mut pieces = Vec::new();

  while Instant::now() < until {
    sleep(Duration::from_millis(100)).await;
    assert_eq!(watched.ended(), None);
    pieces.extend(watched.take("desk").0.filter(|text| text.contains("\nChanges:")));
  }

  pieces
}

/// What one screen came to: the changes told, the pieces of news while nothing changed, what the looks cost.
async fn run(watcher: Watcher, scene: Scene) -> (usize, usize, Figures) {
  let key = watcher.key().unwrap().unwrap();
  let (talk, carrier) = Talk::pair();
  let talk = std::sync::Mutex::new(Some(talk));
  let watched = Watched::new(CancellationToken::new());
  let open = Box::new(move || {
    let talk = talk.lock().unwrap().take().ok_or_else(|| "opened already".to_owned());

    Box::pin(async move { talk }) as _
  });
  let changes = Arc::new(AtomicUsize::new(0));
  let pc = tokio::spawn(pictured(carrier, changes.clone(), scene));

  tokio::spawn(watched.clone().run(open, watcher, key, Timing::default()));
  // The first answer says how the screen stands and is no change.
  told_within(&watched, APART).await;

  let mut told = 0;

  for number in 1..=CHANGES {
    changes.store(number, Ordering::Relaxed);

    let news = told_within(&watched, APART).await;
    // Told only where the news names the box that appeared.
    let named = label(number).to_lowercase();

    match news.iter().any(|text| text.to_lowercase().contains(&named)) {
      true => told += 1,
      false => println!("missed {named}: {news:?}"),
    }
  }

  let quiet = told_within(&watched, QUIET).await.len();
  let figures = watched.figures();

  watched.end("measured");
  pc.abort();

  (told, quiet, figures)
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "measures a real model for many minutes; run with BMO_PC_LIVE_KEY_FILE"]
async fn measure_the_news_of_a_still_and_a_swaying_screen() {
  let mut missed = Vec::new();

  for (name, scene) in [("still", Scene::Still), ("swaying", Scene::Swaying), ("moving", Scene::Moving)] {
    let (told, quiet, figures) = run(real_watcher(), scene).await;
    let total = figures.total_ms.unwrap();
    let (first, answer) = (figures.first_ms.unwrap(), figures.answer_ms.unwrap());
    let looks = figures.looks;
    let minutes = QUIET.as_secs() / 60;

    println!(
      "{name}: {told}/{CHANGES} changes told, {quiet} false news in {minutes} min, {looks} looks, median to \
       the first words {first} ms, answering {answer} ms, whole look {total} ms"
    );

    if told < TOLD_LEAST || quiet as u64 > minutes || total > TOTAL_MS_MOST {
      missed.push(name);
    }
  }

  assert!(missed.is_empty(), "not met on: {missed:?}");
}
