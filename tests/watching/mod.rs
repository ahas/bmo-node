//! A watched screen (docs/api.md, 「Watchings」): the conversation the model is asked in, the news kept of its
//! answers, and the loop between a stand-in PC and a stand-in model.

mod changed;

use std::time::Duration;

use image::{Rgb, RgbImage};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;
use watching::conversation::{Conversation, turn};
use watching::drawn::filled;
use watching::news::{News, Taken};
use watching::ready::{self, TOTAL_MS_MOST};
use watching::screen::{Figures, Timing, Watched};
use watching::watcher::Watcher;

use node_check::talk::{Carrier, Talk};

use crate::support::watch::{Model, frame, line, until};

fn pictured(message: &Value) -> Option<&str> {
  message["content"][0]["image_url"]["url"]
    .as_str()?
    .strip_prefix("data:image/jpeg;base64,")
}

#[test]
fn each_request_keeps_what_the_last_one_sent_until_the_conversation_starts_over_from_its_last_picture() {
  const PICTURES: usize = 4;

  let mut conversation = Conversation::new("told", PICTURES);
  let mut before = conversation.asking(&turn(None, "p1"), "");

  conversation.answered(turn(None, "p1"), "a room\nwith a door");

  for number in 2..=PICTURES {
    let asked = conversation.asking(&turn(None, &format!("p{number}")), "a room");

    assert_eq!(asked[..before.len()], before[..], "{number}");
    conversation.answered(turn(None, &format!("p{number}")), "same");
    before = asked;
  }

  let over = conversation.asking(&turn(None, "new"), "the door is open");

  assert_eq!(over[0], before[0]);
  assert_eq!(over.len(), 4);
  assert_eq!(pictured(&over[1]), Some(format!("p{PICTURES}").as_str()));
  assert_eq!(over[2], json!({ "role": "assistant", "content": "the door is open" }));
  assert_eq!(pictured(&over[3]), Some("new"));
}

#[test]
fn the_first_answer_is_the_state_and_each_change_is_told_once() {
  let mut news = News::default();

  news.heard("a chat window\nan empty box", Taken::now());

  let first = news.take("desk", true, None).unwrap();

  assert!(first.text.contains("\nNow: a chat window; an empty box") && !first.text.contains("Changes:"));
  assert!(first.changed.is_empty());

  for answer in [
    "same",
    "a line said hello\nnow: the box holds hello",
    "a line said hello\nnow: other words",
  ] {
    news.heard(answer, Taken::now());
  }

  let second = news.take("desk", true, None).unwrap();

  assert_eq!(second.changed.len(), 1, "{}", second.text);
  assert!(second.text.contains("\nNow: other words\nChanges:\n- "), "{}", second.text);
  assert!(news.take("desk", true, None).is_none());

  news.heard("same", Taken::now());

  assert!(news.take("desk", true, None).is_none());

  news.heard("a line said hello", Taken::now());

  assert_eq!(news.take("desk", true, None).unwrap().changed.len(), 1);

  news.heard("now:\nthe door is open\nand the light is on", Taken::now());

  let third = news.take("desk", true, None).unwrap();

  assert!(third.changed.is_empty(), "{}", third.text);
  assert!(third.text.ends_with("Now: the door is open and the light is on"), "{}", third.text);
}

#[test]
fn a_first_answer_keeps_same_out_of_how_the_screen_stands() {
  let mut news = News::default();

  news.heard("same", Taken::now());

  assert!(news.take("desk", true, None).is_none());

  news.heard("a box appeared", Taken::now());

  assert_eq!(news.take("desk", true, None).unwrap().changed.len(), 1);
}

fn timing() -> Timing {
  Timing {
    seen: Duration::from_millis(20),
    look: Duration::from_secs(10),
    pause: Duration::from_millis(10),
    light: Duration::from_secs(600),
    lapse: Duration::from_secs(600),
    hold: Duration::from_millis(100),
    last: Duration::from_millis(100),
  }
}

/// A watching run against `model`, and the PC's end of its call.
async fn watching(model: &Model, timing: Timing) -> (std::sync::Arc<Watched>, Carrier, tempfile::TempDir) {
  let (watched, mut carriers, home) = opening(model, timing, 1).await;

  (watched, carriers.remove(0), home)
}

/// The same with `calls` calls to be opened one after another.
async fn opening(
  model: &Model,
  timing: Timing,
  calls: usize,
) -> (std::sync::Arc<Watched>, Vec<Carrier>, tempfile::TempDir) {
  let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
  let base = format!("http://{}", listener.local_addr().unwrap());
  let routes = model.routes();

  tokio::spawn(async move { axum::serve(listener, routes).await.unwrap() });

  let home = tempfile::tempdir().unwrap();

  Model::settings(home.path(), &base);

  let watcher = Watcher::read(home.path()).unwrap().unwrap();
  let key = watcher.key("4").unwrap();
  let (talks, carriers): (std::collections::VecDeque<Talk>, Vec<Carrier>) =
    (0..calls).map(|_| Talk::pair()).unzip();
  let talks = std::sync::Mutex::new(talks);
  let watched = Watched::new(CancellationToken::new());
  let open = Box::new(move || {
    let talk = talks.lock().unwrap().pop_front().ok_or_else(|| "opened already".to_owned());

    Box::pin(async move { talk }) as _
  });

  tokio::spawn(watched.clone().run(open, watcher, key, timing));

  (watched, carriers, home)
}

async fn said(carrier: &mut Carrier) -> Value {
  let line = tokio::time::timeout(crate::support::ssh::PATIENCE, carrier.said.recv())
    .await
    .unwrap()
    .unwrap();

  serde_json::from_str(&line).unwrap()
}

#[tokio::test]
async fn the_pc_is_told_the_watching_goes_on_while_the_model_has_not_answered() {
  let model = Model::default();
  model.answers.lock().unwrap().push_back(None);

  let (_watched, mut carrier, _home) = watching(&model, timing()).await;

  carrier.heard.send(Ok(frame(1))).unwrap();

  for _ in 0..3 {
    assert_eq!(said(&mut carrier).await, json!({ "live": "seen", "frame": 1 }));
  }

  carrier.heard.send(Ok(frame(2))).unwrap();
  until("the second picture acknowledged", || {
    carrier.said.try_recv().is_ok_and(|line| line.contains("\"frame\":2"))
  })
  .await;

  // One look at a time: the second picture waits for the first's answer.
  assert_eq!(model.asked(), 1);
}

#[tokio::test]
async fn a_failed_look_is_made_again_and_three_running_end_the_watching_with_why() {
  let model = Model::default();

  for _ in 0..3 {
    model.lay("");
  }

  let (watched, carrier, _home) = watching(&model, timing()).await;

  carrier.heard.send(Ok(frame(1))).unwrap();
  until("the watching ended", || watched.ended().is_some()).await;

  assert!(watched.ended().unwrap().contains("failed 3 times running"));
  assert_eq!(model.asked(), 3);
}

#[tokio::test]
async fn the_pcs_own_word_of_an_end_ends_the_watching_with_it() {
  let model = Model::default();
  let (watched, carrier, _home) = watching(&model, timing()).await;

  carrier
    .heard
    .send(Ok(r#"{"ok":false,"code":"locked","message":"the screen is locked"}"#.to_owned()))
    .unwrap();
  until("the watching ended", || watched.ended().is_some()).await;

  assert_eq!(watched.ended().as_deref(), Some("the screen is locked"));
  assert!(!watched.pictured());
}

#[tokio::test]
async fn an_answer_the_length_limit_cuts_is_taken_without_its_unfinished_line() {
  let model = Model::default();
  model.lay_cut("a long list\nof rows\nand a ha");

  let (watched, carrier, _home) = watching(&model, timing()).await;

  carrier.heard.send(Ok(frame(1))).unwrap();
  until("the news", || watched.untold().is_some()).await;

  let text = watched.take("desk").0.unwrap();

  assert!(text.ends_with("Now: a long list; of rows"), "{text}");
  assert!(watched.ended().is_none());
}

#[tokio::test]
async fn a_pc_changing_its_engine_is_opened_again_and_watched_on() {
  let model = Model::default();
  let (watched, carriers, _home) = opening(&model, timing(), 2).await;

  carriers[0]
    .heard
    .send(Ok(r#"{"ok":false,"code":"engine-outdated"}"#.to_owned()))
    .unwrap();
  carriers[1].heard.send(Ok(frame(1))).unwrap();
  until("a look on the new call", || model.asked() == 1).await;

  assert!(watched.ended().is_none());
}

#[tokio::test]
async fn the_ready_check_times_the_looks_at_twenty_screens_of_each_scene_and_fails_a_model_too_slow_on_either()
 {
  let model = Model::default();
  let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
  let base = format!("http://{}", listener.local_addr().unwrap());
  let routes = model.routes();

  tokio::spawn(async move { axum::serve(listener, routes).await.unwrap() });

  let home = tempfile::tempdir().unwrap();

  Model::settings(home.path(), &base);

  // The stand-in's key file is named from the folder the settings stand in.
  let settings = home.path().join("env/pc-live.toml");
  let (lines, verdict) = node_server::cli::watch_ready(&settings, "4").await.unwrap();

  assert_eq!(verdict, Ok(()), "{lines:?}");
  let looks = |scene: &str| -> usize {
    let head = format!("{scene}, looks: ");

    assert!(lines.contains(&format!("{scene}, requests beside it on its node: 3")), "{lines:?}");
    lines.iter().find_map(|line| line.strip_prefix(&head)?.parse().ok()).unwrap()
  };
  let (changing, moving) = (looks("changing screen"), looks("moving screen"));

  // A moving screen is looked at once more where a look left what kept moving for later.
  assert_eq!(changing, 20, "{lines:?}");
  assert!((21..=40).contains(&moving), "{lines:?}");
  assert_eq!(model.asked(), changing + moving);

  assert!(node_server::cli::watch_ready(&settings, "../4").await.is_err());

  let took = |total| Figures {
    total_ms: Some(total),
    ..Figures::default()
  };
  let (fast, slow) = (took(TOTAL_MS_MOST), took(TOTAL_MS_MOST + 1));

  assert!(ready::verdict(&[("one", fast), ("other", slow)]).is_err());
  assert!(ready::verdict(&[("one", slow), ("other", fast)]).is_err());
}

/// A grey desk with each of `boxes` filled in the grey given with it.
fn desk(boxes: &[([i32; 4], u8)]) -> RgbImage {
  let mut screen = RgbImage::from_pixel(640, 360, Rgb([120; 3]));

  for &(sides, grey) in boxes {
    filled(&mut screen, sides, Rgb([grey; 3]));
  }

  screen
}

const BOX: [i32; 4] = [480, 240, 544, 304];

/// Sends the picture and waits until the watching has said it saw it.
async fn pictured_by(carrier: &mut Carrier, number: u64, screen: &RgbImage) {
  carrier.heard.send(Ok(line(number, screen))).unwrap();

  while said(carrier).await["frame"] != number {}
}

/// The words of the last message of the request numbered `number` from 0, and how many messages it holds and
/// pictures that last one.
fn request(model: &Model, number: usize) -> (Vec<String>, usize, usize) {
  let asked = model.asked.lock().unwrap();
  let messages = asked[number].1["messages"].as_array().unwrap();
  let content = messages.last().unwrap()["content"].as_array().unwrap();
  let words = content.iter().filter_map(|part| part["text"].as_str().map(str::to_owned)).collect();
  let pictures = content.iter().filter(|part| part["type"] == "image_url").count();

  (words, messages.len(), pictures)
}

/// A watching that has had its first answer about `desk(&[])`.
async fn settled(model: &Model, timing: Timing) -> (std::sync::Arc<Watched>, Carrier, tempfile::TempDir) {
  model.lay("a desk");

  let (watched, mut carrier, home) = watching(model, timing).await;

  pictured_by(&mut carrier, 1, &desk(&[])).await;
  until("the first answer", || watched.untold().is_some()).await;

  (watched, carrier, home)
}

fn dimmed() -> RgbImage {
  RgbImage::from_pixel(640, 360, Rgb([108; 3]))
}

#[tokio::test]
async fn light_alone_is_not_asked_about_and_a_changed_part_is_asked_with_nothing_said_before() {
  let model = Model::default();
  let (_watched, mut carrier, _home) = settled(&model, timing()).await;

  pictured_by(&mut carrier, 2, &dimmed()).await;
  // A later word from the watching shows it has been over the picture.
  said(&mut carrier).await;

  let mut boxed = dimmed();
  filled(&mut boxed, BOX, Rgb([250; 3]));
  pictured_by(&mut carrier, 3, &boxed).await;
  until("the change asked about", || model.asked() == 2).await;

  let (words, messages, pictures) = request(&model, 1);

  assert_eq!((messages, pictures), (2, 3), "{words:?}");
  assert!(words[0].starts_with("The screen as it stood: a desk\n"), "{words:?}");
  assert_eq!(words.iter().filter(|words| words.starts_with("At x ")).count(), 1, "{words:?}");
}

#[tokio::test]
async fn a_light_that_stays_changed_is_asked_about_once_its_wait_is_over() {
  let model = Model::default();
  let (_watched, mut carrier, _home) = settled(
    &model,
    Timing {
      light: Duration::ZERO,
      ..timing()
    },
  )
  .await;

  pictured_by(&mut carrier, 2, &dimmed()).await;
  until("the light asked about", || model.asked() == 2).await;

  let (words, messages, pictures) = request(&model, 1);

  assert_eq!((messages, pictures), (2, 2), "{words:?}");
  assert!(words[0].contains("small, before"), "{words:?}");
}

#[tokio::test]
async fn a_change_whose_look_failed_is_asked_about_again() {
  let model = Model::default();
  model.lay("a desk");
  model.lay("");

  let (watched, mut carrier, _home) = watching(&model, timing()).await;

  pictured_by(&mut carrier, 1, &desk(&[])).await;
  until("the first answer", || watched.untold().is_some()).await;
  pictured_by(&mut carrier, 2, &desk(&[(BOX, 250)])).await;
  until("the change asked about again", || model.asked() == 3).await;

  let asked = model.asked.lock().unwrap();

  assert_eq!(asked[1].1, asked[2].1);
}

#[tokio::test]
async fn where_something_still_changed_it_is_asked_about_first_and_what_keeps_moving_after_it() {
  let model = Model::default();
  let (watched, mut carrier, _home) = settled(&model, timing()).await;
  let moving = [32, 32, 96, 96];
  let held = watched.pause();

  for (number, grey) in (2..).zip([20, 200, 80, 250, 40]) {
    pictured_by(&mut carrier, number, &desk(&[(moving, grey)])).await;
  }

  pictured_by(&mut carrier, 7, &desk(&[(moving, 200), (BOX, 250)])).await;
  drop(held);
  until("both changes asked about", || model.asked() == 3).await;

  // Where each place a request shows starts, in thousandths from the left.
  let lefts = |number| -> Vec<u32> {
    let (words, ..) = request(&model, number);

    words
      .iter()
      .filter_map(|words| words.strip_prefix("At x ")?.split('-').next()?.parse().ok())
      .collect()
  };

  // The box stands in the right half, what moves in the left.
  assert!(matches!(lefts(1)[..], [left] if left > 500), "{:?}", lefts(1));
  assert!(matches!(lefts(2)[..], [left] if left < 500), "{:?}", lefts(2));
}
