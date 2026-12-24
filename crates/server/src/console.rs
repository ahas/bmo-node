//! The console face the daemon serves (`docs/api.md`, 「The console face」), through bmo-chat's `bmo-console-face`:
//! the manifest of the bundle that holds the machines' panels, over the bundle build's folder, answered to the
//! service's token or the key of the console the account service answers for; and what a call a console makes for
//! a screen may reach.

use std::path::Path;
use std::sync::Arc;

use async_trait::async_trait;
use axum::http::{HeaderMap, Method};
use bmo_console_face::{BundleFolder, Call, Console, ConsoleCredential, ConsoleFace, ConsoleFaceError};

use crate::keys::{Keys, NAMESPACE};

/// The manifest fields this unit decides, as bmo-ui's console plugin contract names them.
const DECLARATION: &str = include_str!("console.json");

/// The header a console says the signed-in login's role in, on every call it relays for a screen.
const OWNER_ROLE: &str = "owner-role";

struct KeyedConsole(Keys);

#[async_trait]
impl Console for KeyedConsole {
  async fn admits(&self, key: &str, _call: &Call<'_>) -> bool {
    let verdict = self.0.judge(key, "editor", &format!("{NAMESPACE}/console:root"), None).await;
    verdict.is_ok_and(|verdict| verdict.holds)
  }
}

/// The face over the bundle built in `folder`, or why it cannot be served.
pub fn face(folder: &Path, token: &str, keys: Option<&Keys>) -> Result<ConsoleFace, ConsoleFaceError> {
  let bundle = BundleFolder::new(folder, "bundle.js", "words.json").with_stylesheet("bundle.css");
  let mut credential = ConsoleCredential::new(token);
  if let Some(keys) = keys {
    credential = credential.with_console(Arc::new(KeyedConsole(keys.clone())));
  }

  ConsoleFace::new(DECLARATION, &bundle, credential)
}

/// The role a console makes this call in, for a signed-in login; none for a call that is no screen's.
pub fn screen_role(headers: &HeaderMap) -> Option<bool> {
  headers.get(OWNER_ROLE).map(|role| role == "administrator")
}

/// Whether a screen of this role may make the call at this method and route: the panels' reads, a machine's
/// change, and for the administrator alone a node's change and removal. No screen runs a command, moves a file,
/// reads a login or touches a hub.
pub fn screen_route(method: &Method, route: &str, administrator: bool) -> bool {
  let reads = method == Method::GET || method == Method::HEAD;

  match route {
    "/nodes" | "/viewer" | "/machines" | "/machines/{machineName}/readings" => reads,
    "/machines/{machineName}" => reads || method == Method::PATCH,
    "/nodes/{nodeName}" => administrator && (method == Method::PATCH || method == Method::DELETE),
    _ => false,
  }
}
