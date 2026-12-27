//! A machine's own road: a local run hands on each line and says how it ended, and a run stopped is ended
//! at once. A run with a beat hands its script the beats, and ends with its script while they go on.

use std::time::Duration;

use hardware::roads::{Source, StreamEnd, stream};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

#[tokio::test]
async fn a_local_run_hands_on_each_line_and_says_how_it_ended() {
  let (lines, mut read) = mpsc::channel(16);
  let end = stream(
    &Source::Local,
    "printf 'one\\r\\ntwo\\nthree'; echo gone >&2; exit 3",
    lines,
    CancellationToken::new(),
    None,
  )
  .await;
  let mut got = Vec::new();

  while let Ok(line) = read.try_recv() {
    got.push(line);
  }

  assert_eq!(got, ["one", "two", "three"]);
  assert_eq!(
    end,
    StreamEnd {
      ok: false,
      failure: "gone".into()
    }
  );
}

#[tokio::test]
async fn a_run_stopped_is_ended_at_once() {
  let (lines, _read) = mpsc::channel(16);
  let stop = CancellationToken::new();

  stop.cancel();

  let end = stream(&Source::Local, "exec sleep 600", lines, stop, None).await;

  assert!(!end.ok);
}

// `head` stands for a child reading the run's input: it takes a beat, never the script's own text.
#[tokio::test]
async fn a_script_reads_the_beats_and_its_run_ends_with_it_while_they_go_on() {
  let (lines, mut read) = mpsc::channel(16);
  let end = tokio::time::timeout(
    Duration::from_secs(30),
    stream(
      &Source::Local,
      "head -n 1\necho after",
      lines,
      CancellationToken::new(),
      Some(Duration::from_millis(20)),
    ),
  )
  .await
  .expect("the run ends with its script");
  let mut got = Vec::new();

  while let Ok(line) = read.try_recv() {
    got.push(line);
  }

  assert!(end.ok, "{end:?}");
  assert_eq!(got, ["", "after"]);
}
