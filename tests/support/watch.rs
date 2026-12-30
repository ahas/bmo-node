//! A stand-in of the watching model, which answers by the answers laid for it, and the lines a watched PC sends.

use std::collections::VecDeque;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::extract::State;
use axum::http::{HeaderMap, header};
use axum::response::IntoResponse;
use axum::routing::post;
use axum::{Json, Router};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use image::codecs::jpeg::JpegEncoder;
use image::{Rgb, RgbImage};
use serde_json::{Value, json};

use super::ssh::PATIENCE;

/// What the stand-in was asked and what it answers: `same` once the answers laid run out. A laid `None` is never
/// answered.
#[derive(Clone, Default)]
pub struct Model {
  pub answers: Arc<Mutex<VecDeque<Option<String>>>>,
  /// The answers the length limit cut off.
  cut: Arc<Mutex<Vec<String>>>,
  /// The headers and body of each request.
  pub asked: Arc<Mutex<Vec<(HeaderMap, Value)>>>,
}

impl Model {
  pub fn lay(&self, answer: &str) {
    self.answers.lock().unwrap().push_back(Some(answer.to_owned()));
  }

  pub fn lay_cut(&self, answer: &str) {
    self.cut.lock().unwrap().push(answer.to_owned());
    self.lay(answer);
  }

  pub fn asked(&self) -> usize {
    self.asked.lock().unwrap().len()
  }

  pub fn routes(&self) -> Router {
    Router::new().route("/v1/chat/completions", post(completions)).with_state(self.clone())
  }

  /// The settings that have the model at `base` watch for the data root `home`, with the key of account 4.
  pub fn settings(home: &Path, base: &str) {
    let env = home.join("env");

    std::fs::create_dir_all(env.join("llm-gateway-calls")).unwrap();
    std::fs::write(
      env.join("pc-live.toml"),
      format!(
        "address = \"{base}/v1\"\nmodel = \"watch\"\nkey_file = \"llm-gateway-calls/{{account}}.key\"\n"
      ),
    )
    .unwrap();
    std::fs::write(env.join("llm-gateway-calls/4.key"), "key-of-4\n").unwrap();
  }
}

async fn completions(
  State(model): State<Model>,
  headers: HeaderMap,
  Json(body): Json<Value>,
) -> impl IntoResponse {
  model.asked.lock().unwrap().push((headers, body));

  let laid = model.answers.lock().unwrap().pop_front();
  let words = match laid {
    Some(Some(words)) => words,
    Some(None) => std::future::pending().await,
    None => "same".to_owned(),
  };
  let finish = if model.cut.lock().unwrap().contains(&words) { "length" } else { "stop" };
  let piece = json!({ "choices": [{ "delta": { "content": words }, "finish_reason": finish }] });
  let usage = json!({ "choices": [], "usage": { "prompt_tokens_details": { "cached_tokens": 900 } } });

  (
    [
      (header::CONTENT_TYPE.as_str(), "text/event-stream"),
      ("x-bmo-waited-ms", "12"),
      ("x-bmo-beside", "3"),
    ],
    format!("data: {piece}\n\ndata: {usage}\n\ndata: [DONE]\n\n"),
  )
}

/// The line a watched PC sends for the picture numbered `n`, the whole of `screen`.
pub fn line(n: u64, screen: &RgbImage) -> String {
  let mut bytes = Vec::new();

  JpegEncoder::new(&mut bytes).encode_image(screen).unwrap();

  // A PC writes `live` first, which is all the road reads of a line.
  format!(
    "{{\"live\":\"frame\",\"n\":{n},\"size\":[{},{}],\"whole\":\"{}\"}}",
    screen.width(),
    screen.height(),
    STANDARD.encode(bytes)
  )
}

/// The picture numbered `n` of a small watched screen, its blocks greyed differently for each number.
pub fn frame(n: u64) -> String {
  let screen = RgbImage::from_fn(64, 64, |x, y| {
    let block = n * 977 + u64::from(y / 8 * 8 + x / 8);
    let grey = (block.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 56) as u8;

    Rgb([grey; 3])
  });

  line(n, &screen)
}

/// Waits, within the tests' patience, until `holds`.
pub async fn until(what: &str, mut holds: impl FnMut() -> bool) {
  tokio::time::timeout(PATIENCE, async {
    while !holds() {
      tokio::time::sleep(Duration::from_millis(5)).await;
    }
  })
  .await
  .unwrap_or_else(|_| panic!("waited for {what}"));
}
