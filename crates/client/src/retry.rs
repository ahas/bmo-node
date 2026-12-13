//! A request sent under the key and, where the callee refuses the key, once more under the old token. The callee
//! may still be a release that knows no key, so a 401 or 403 to the key is not yet the answer: the same request is
//! sent again with the old token as its bearer, and that answer stands. No request is sent a third time, and where
//! no old token is named, or the request's body cannot be replayed, the first answer stands.

use std::sync::atomic::{AtomicBool, Ordering};

use reqwest::header::{AUTHORIZATION, HeaderValue};
use reqwest::{RequestBuilder, Response, StatusCode};

/// `request`, which carries the key as its bearer, sent; and once more under `old` where the callee answers 401 or
/// 403 and `old` is a token. `said` holds whether the retry was told of already in this process, so the line
/// `callee` makes goes out once and holds neither credential.
pub async fn send(
  request: RequestBuilder,
  old: Option<&str>,
  said: &AtomicBool,
  callee: &str,
) -> reqwest::Result<Response> {
  let (http, first) = request.build_split();
  let first = first?;
  let again = old.filter(|old| !old.is_empty()).and_then(|old| {
    let mut again = first.try_clone()?;
    let mut bearer = HeaderValue::try_from(format!("Bearer {old}")).ok()?;

    bearer.set_sensitive(true);
    again.headers_mut().insert(AUTHORIZATION, bearer);

    Some(again)
  });
  let answer = http.execute(first).await?;

  match again {
    Some(again) if matches!(answer.status(), StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) => {
      if !said.swap(true, Ordering::Relaxed) {
        eprintln!("{callee} refused the key; the call is made once more under the old token");
      }

      http.execute(again).await
    }
    _ => Ok(answer),
  }
}
