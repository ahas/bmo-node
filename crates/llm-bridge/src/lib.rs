//! The tunnel door (docs/llm-bridge.md). A node's network lets only HTTPS out, so a tunnel's SSH reaches
//! this machine inside a WebSocket that the proxy hands here; the door takes one only when its bearer is a
//! key the door's list names or a unit's key the account service's relations admit, and pipes it to this
//! machine's own SSH. The list and the keys are read for each connection and never kept, logged or answered with.

pub mod door;
pub mod judge;
pub mod keys;
