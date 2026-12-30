//! The bodies of the watchings of PCs (docs/api.md, 「Watchings」). The news holds what stands on a person's screen,
//! so no type that carries it is printed.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Whether a controller of a PC is a supervisor or a job.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ControllerRole {
  Supervisor,
  Worker,
}

/// Who works a PC, as the PC is told of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WatchingController {
  pub key: String,
  pub label: String,
  pub role: ControllerRole,
}

/// A watching to open, or the standing one to go on with, said at each use of the PC.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct WatchingAsk {
  pub controller: WatchingController,
  /// The account the PC is worked for, under whose key the model is asked.
  pub account: String,
  /// The version of the control engine wanted on the PC, where a hub told one.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub engine: Option<String>,
}

/// Whether the screen is watched now.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct WatchingState {
  pub watching: bool,
  /// Why it is not, where watching is set up and could not begin.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub why: Option<String>,
}

/// The medians of what the looks of a watching cost, in milliseconds but for `beside` and `cachedTokens`; a part
/// never told is absent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct WatchingFigures {
  /// How many looks had a whole answer.
  pub looks: u64,
  /// How long a look waited in the model gateway's line.
  pub waited_ms: Option<u64>,
  /// How many requests its model node ran beside it.
  pub beside: Option<u64>,
  /// From asking to the first words of the answer.
  pub first_ms: Option<u64>,
  /// From the first words of the answer to the whole of it.
  pub answer_ms: Option<u64>,
  /// From asking to the whole answer.
  pub total_ms: Option<u64>,
  /// The prompt's tokens the model server had read already.
  pub cached_tokens: Option<u64>,
  /// From the picture that showed a change to the news of it being handed over.
  pub change_to_news_ms: Option<u64>,
}

/// News of a watched screen, each piece handed over once.
#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub struct WatchingNews {
  /// Whether the watching goes on.
  pub watching: bool,
  /// What is new, none where nothing is.
  pub text: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub figures: Option<WatchingFigures>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct WatchingNewsQuery {
  /// Answer once news has waited long enough or the watching ends, not at once.
  #[serde(default)]
  pub next: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct WatchingsQuery {
  /// The controller's key.
  pub controller: String,
}

/// One node a controller has a watching on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WatchingOn {
  pub node: String,
}

/// The watchings of one controller.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Watchings {
  pub items: Vec<WatchingOn>,
}
