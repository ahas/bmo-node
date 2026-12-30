//! A watched screen (docs/api.md, 「Watchings」): the conversation the model is asked in, the news kept of its
//! answers, and the loop between a stand-in PC and a stand-in model.

use std::time::Duration;

use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;
use watching::conversation::{Conversation, PICTURES, turn};
use watching::news::{News, Taken};
use watching::ready::{self, TOTAL_MS_MOST};
use watching::screen::{Figures, Timing, Watched};
use watching::watcher::Watcher;

use node_check::talk::{Carrier, Talk};

use crate::support::watch::{Model, frame, until};

fn pictured(message: &Value) -> Option<&str> {
  message["content"][0]["image_url"]["url"]
    .as_str()?
    .strip_prefix("data:image/jpeg;base64,")
}

#[test]
fn each_request_keeps_what_the_last_one_sent_until_the_conversation_starts_over_from_its_last_picture() {
  let mut conversation = Conversation::new("told");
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
}

fn timing() -> Timing {
  Timing {
    seen: Duration::from_millis(20),
    look: Duration::from_secs(10),
    pause: Duration::from_millis(10),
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
async fn the_ready_check_times_twenty_looks_at_each_scene_and_fails_a_model_too_slow_on_either() {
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
  assert_eq!(model.asked(), 40);

  for scene in ["changing screen", "moving screen"] {
    assert!(lines.contains(&format!("{scene}, looks: 20")), "{lines:?}");
    assert!(lines.contains(&format!("{scene}, requests beside it on its node: 3")), "{lines:?}");
  }

  assert!(node_server::cli::watch_ready(&settings, "../4").await.is_err());

  let took = |total| Figures {
    total_ms: Some(total),
    ..Figures::default()
  };
  let (fast, slow) = (took(TOTAL_MS_MOST), took(TOTAL_MS_MOST + 1));

  assert!(ready::verdict(&[("one", fast), ("other", slow)]).is_err());
  assert!(ready::verdict(&[("one", slow), ("other", fast)]).is_err());
}
