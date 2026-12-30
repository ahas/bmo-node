//! The words this service's lines open on stand in the pieces it declares for the agents' prompts.

const TAGS: &str = include_str!("../deploy/guidance/chat-tags.md");

#[test]
fn the_lost_node_s_notice_is_told() {
  assert!(TAGS.contains("[node]"), "[node] is not told");
}
