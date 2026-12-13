//! The key the hosted tools call under. A hosted tool runs inside a session of the tool host, a process of the
//! agency unit, so it stands as `service:agency`: its key is the data root's `env/identity/agency.token`. Where
//! the file stands not, a call carries the token the deployment names, which the callees still take.

use std::path::Path;

/// The namespace of the unit whose key the hosted tools present.
pub const NAMESPACE: &str = "agency";

/// The key the data root holds for the unit, none where the file stands not or is empty.
pub fn unit_key(data_root: &Path) -> Option<String> {
  bmo_chain::identity_key(data_root, NAMESPACE).ok()
}
