//! The tunnel door, run by `bmo-llm-bridge.service` (docs/llm-bridge.md).

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use clap::Parser;
use llm_bridge::door::{DOOR_LISTEN, Door, SSH_TARGET, router};
use tokio::net::TcpListener;

#[derive(Parser)]
#[command(
  name = "llm-bridge",
  about = format!(
    "Takes the SSH a node's tunnel carries inside HTTPS and joins it to this machine's SSH ({SSH_TARGET}).\n\
     Listens on {DOOR_LISTEN}, and takes a connection only when its bearer is a service key named in the \
     door's list (env/tunnel-door.keys) or a unit's key the account service's relations admit."
  )
)]
struct Cli {
  /// The data root the door's list and the node service's configuration stand under.
  #[arg(long, env = "BMO_DATA_DIR")]
  data_root: Option<PathBuf>,
  /// Where the door listens.
  #[arg(long, env = "LLM_BRIDGE_LISTEN", default_value = DOOR_LISTEN)]
  listen: String,
  /// What a taken WebSocket is piped to.
  #[arg(long, env = "LLM_BRIDGE_TARGET", default_value = SSH_TARGET)]
  target: String,
}

/// The data root where neither `--data-root` nor `BMO_DATA_DIR` names one: `~/.local/share/bmo/data`
/// (docs/llm-bridge.md, 「Its settings」), or why it cannot be had.
fn own_data_root() -> Result<PathBuf, String> {
  std::env::var_os("HOME")
    .filter(|home| !home.is_empty())
    .map(|home| PathBuf::from(home).join(".local/share/bmo/data"))
    .ok_or_else(|| {
      "no data root: neither BMO_DATA_DIR nor HOME is set, and --data-root names none".to_owned()
    })
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
  let cli = Cli::parse();
  let data_root = match cli.data_root.map_or_else(own_data_root, Ok) {
    Ok(data_root) => data_root,
    Err(why) => {
      eprintln!("llm-bridge: {why}");
      return ExitCode::FAILURE;
    }
  };
  let door = Arc::new(Door {
    list: data_root.join("env").join("tunnel-door.keys"),
    config: data_root.join("env").join("node.toml"),
    data_root,
    target: cli.target,
  });
  let listener = match TcpListener::bind(&cli.listen).await {
    Ok(listener) => listener,
    Err(fault) => {
      eprintln!("llm-bridge: could not listen on {}: {fault}", cli.listen);
      return ExitCode::FAILURE;
    }
  };
  match listener.local_addr() {
    Ok(at) => println!("llm-bridge: listening on {at}"),
    Err(_) => println!("llm-bridge: listening on {}", cli.listen),
  }
  match axum::serve(listener, router(door)).await {
    Ok(()) => ExitCode::SUCCESS,
    Err(fault) => {
      eprintln!("llm-bridge: {fault}");
      ExitCode::FAILURE
    }
  }
}
