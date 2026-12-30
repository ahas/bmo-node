//! `bmo-node`: the node service and its command (docs/api.md, 「The command」).

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use bmo_node_client::NodeClient;
use clap::{Parser, Subcommand};
use node_check::Machine;
use node_server::cli::{NodesArgs, WATCH_KEY_FILE, WATCH_MODEL, nodes, watch_ready};
use node_server::config::{Config, GatewayConfig};
use node_server::stop::{self, Drained, told_to_stop};
use node_server::windows_setup::hardware_setup;
use node_server::{Service, start};
use store::Store;

#[derive(Parser)]
#[command(
  name = "bmo-node",
  version = bmo_node_plugin::VERSION,
  about = "The node service: the node list, the node checks, the hardware monitor and this machine's standing"
)]
struct Cli {
  /// The configuration file; every step but `nouns`, `mcp` and `watch-ready` needs one. It may stand before or after the
  /// step's words, since `bmo` hands a noun's words on after the noun.
  #[arg(long, global = true)]
  config: Option<PathBuf>,
  #[command(subcommand)]
  step: Step,
}

#[derive(Subcommand)]
enum Step {
  /// Prints the nouns this command carries for `bmo`, one a line, each marked after a tab.
  Nouns,
  /// Runs the migrations, then the routes, the check pass, the recorder and the machine watch.
  Serve,
  /// Asks the service the configuration names whether it is ready; ends 0 where it is.
  Health,
  /// Takes the named callers with a token of their own out of the configuration and the callers' folder.
  DropCallers {
    #[arg(required = true)]
    names: Vec<String>,
  },
  /// Brings the configuration an earlier install wrote to what this release reads, and copies the secrets
  /// saved under env/ for account 1 into its own folder once (docs/api.md, 「Settings an earlier install wrote」).
  SettleSettings {
    /// Prints the names the copy would take, changing nothing and asking nothing.
    #[arg(long)]
    dry_run: bool,
  },
  /// Lists and changes the nodes against the store (docs/nodes.md, 「Registering and changing a node」).
  Node(Box<NodesArgs>),
  /// Asks a model of the gateway about drawn screens and prints what the looks cost, ending 1 where their median
  /// is too long to switch watching on (docs/api.md, 「The command」).
  WatchReady {
    /// The model asked at the gateway.
    #[arg(long, value_name = "name", default_value = WATCH_MODEL)]
    model: String,
    /// The file holding the key it is asked under; the gateway's own key of the data root where none is given.
    #[arg(long, value_name = "file")]
    key_file: Option<PathBuf>,
  },
  /// Puts the Windows sensor library and its driver in place on the nodes named, or on every node.
  HardwareSetup {
    /// The nodes to set up; every node where none is named.
    nodes: Vec<String>,
  },
  /// Serves the harness plugin's tools over MCP on standard input and output, calling the service.
  Mcp {
    /// The service's base address; the configuration's listen address where none is given.
    #[arg(long, value_name = "url")]
    url: Option<String>,
    /// The service's bearer token; the configuration's where none is given.
    #[arg(long, env = "BMO_NODE_TOKEN", hide_env_values = true)]
    token: Option<String>,
  },
}

#[tokio::main]
async fn main() -> ExitCode {
  let cli = Cli::parse();
  let config = match cli.config.as_deref().map(Config::read).transpose() {
    Ok(config) => config,
    Err(why) => {
      eprintln!("bmo-node: {why}");
      return ExitCode::from(2);
    }
  };

  match cli.step {
    Step::Nouns => {
      node_server::cli::NOUNS.iter().for_each(|noun| println!("{noun}"));

      return ExitCode::SUCCESS;
    }
    Step::Mcp { url, token } => return mcp(config.as_ref(), url, token).await,
    Step::WatchReady {
      ref model,
      ref key_file,
    } => return ready(config.as_ref(), model, key_file.as_deref()).await,
    _ => {}
  }

  let Some(config) = config else {
    eprintln!("bmo-node: this step needs --config <file>");
    return ExitCode::from(2);
  };

  let ended = match cli.step {
    Step::Serve => serve(config).await,
    Step::Health => health(config).await,
    Step::SettleSettings { dry_run } => {
      let Some(path) = cli.config.as_deref() else {
        unreachable!("the configuration is read above");
      };
      return settled(path, &config, dry_run).await;
    }
    Step::DropCallers { names } => {
      let Some(path) = cli.config.as_deref() else {
        unreachable!("the configuration is read above");
      };
      node_server::settle::drop_callers(path, &names)
        .map(|lines| lines.iter().for_each(|line| println!("{line}")))
    }
    Step::Node(args) => {
      let relations = config.relations();

      return command(&config, |store| async move {
        nodes(&store, &Machine::local(), relations.as_ref(), *args)
          .await
          .map(|lines| (lines, 0))
      })
      .await;
    }
    Step::HardwareSetup { nodes } => {
      return command(&config, |store| async move { hardware_setup(&store, &nodes).await }).await;
    }
    Step::Nouns => unreachable!("the nouns are printed above"),
    Step::Mcp { .. } => unreachable!("the MCP server is served above"),
    Step::WatchReady { .. } => unreachable!("the watching is checked above"),
  };

  match ended {
    Ok(()) => ExitCode::SUCCESS,
    Err(why) => {
      eprintln!("bmo-node: {why}");
      ExitCode::FAILURE
    }
  }
}

/// The figures of the watching model printed, and the exit 1 where watching is not switched on with them. The
/// gateway is the configuration's and the data root its own, else `BMO_DATA_DIR`'s.
async fn ready(config: Option<&Config>, model: &str, key_file: Option<&Path>) -> ExitCode {
  let address =
    config.map_or_else(|| GatewayConfig::default().address, |config| config.gateway.address.clone());
  let data_root = || {
    config
      .map(Config::data_root)
      .or_else(|| std::env::var_os("BMO_DATA_DIR").map(PathBuf::from))
  };
  let Some(key_file) = key_file
    .map(Path::to_path_buf)
    .or_else(|| data_root().map(|root| root.join(WATCH_KEY_FILE)))
  else {
    eprintln!("bmo-node: name the key with --key-file, or the data root with --config or BMO_DATA_DIR");
    return ExitCode::from(2);
  };
  let checked = watch_ready(&address, model, key_file).await.and_then(|(lines, verdict)| {
    lines.iter().for_each(|line| println!("{line}"));
    verdict
  });

  match checked {
    Ok(()) => ExitCode::SUCCESS,
    Err(why) => {
      eprintln!("bmo-node: {why}");
      ExitCode::FAILURE
    }
  }
}

/// The settle's lines printed, or the names it would copy where it is a dry run; the exit 1 where it failed.
async fn settled(path: &Path, config: &Config, dry_run: bool) -> ExitCode {
  let lines = if dry_run && node_server::settle::migrated(config) {
    Ok(vec![
      "bmo-node: the saved secrets' migration ran already, so nothing would be copied".to_owned(),
    ])
  } else if dry_run {
    node_server::settle::saved_names(config).map(|names| {
      names.map_or_else(
        || vec!["bmo-node: no testbed environment stands, so nothing would be copied".to_owned()],
        |names| {
          names
            .iter()
            .map(|name| format!("bmo-node: would copy the saved secret {name}"))
            .collect()
        },
      )
    })
  } else {
    node_server::settle::settle(path, &reqwest::Client::new()).await
  };

  match lines {
    Ok(lines) => {
      lines.iter().for_each(|line| println!("{line}"));
      ExitCode::SUCCESS
    }
    Err(why) => {
      eprintln!("bmo-node: {why}");
      ExitCode::FAILURE
    }
  }
}

/// One command over the store the configuration names: its lines printed, a refusal said on the standard
/// error, and the exit 1 where it was refused or any part of it failed.
async fn command<Run, Ran>(config: &Config, run: Run) -> ExitCode
where
  Run: FnOnce(Store) -> Ran,
  Ran: Future<Output = Result<(Vec<String>, usize), String>>,
{
  let opened = Store::open_in(&config.data_root())
    .map_err(|why| why.to_string())
    .and_then(|store| Ok(store.with_personal_callers(config.personal_callers()?)));
  let store = match opened {
    Ok(store) => store,
    Err(why) => {
      eprintln!("bmo-node: {why}");
      return ExitCode::FAILURE;
    }
  };

  match run(store).await {
    Ok((lines, failed)) => {
      for line in lines {
        println!("{line}");
      }

      if failed > 0 { ExitCode::FAILURE } else { ExitCode::SUCCESS }
    }
    Err(why) => {
      eprintln!("{why}");
      ExitCode::FAILURE
    }
  }
}

async fn serve(config: Config) -> Result<(), String> {
  let data_root = config.data_root();
  let callers = config.callers()?;
  let store = Arc::new(
    Store::open_in(&data_root)
      .map_err(|why| why.to_string())?
      .with_personal_callers(config.personal_callers()?),
  );

  // A caller newly declaring itself for personal nodes is added to every personal node listed already
  // (docs/nodes.md, 「A node's callers」), said once for each node.
  for (node, caller) in store
    .offer_declared_callers(&config.declared_personal())
    .map_err(|why| why.to_string())?
  {
    println!("bmo-node: the caller {caller} declared itself for personal nodes and is added to {node}");
  }

  // A personal node that stood for another account's agent goes back to its own (docs/nodes.md, 「What a node
  // is」), said once for each.
  for (node, stood_for, own) in store.put_back_others().map_err(|why| why.to_string())? {
    println!(
      "bmo-node: the node {node} stood for {stood_for}, another account's agent, and is put back on {own}"
    );
  }
  let service = Arc::new(
    Service::new(store, config.token.clone(), data_root, config.machine_label.clone())?
      .with_scope_variable(config.scope_variable.clone())
      .with_gateway(&config.gateway.address)
      // The bundle stands in the release the binary's `bin/` is part of.
      .with_console(std::env::current_exe().ok().and_then(|exe| Some(exe.canonicalize().ok()?.parent()?.parent()?.join("client/dist"))))
      .with_callers(callers, config.relations()),
  );
  let listener = tokio::net::TcpListener::bind(&config.listen)
    .await
    .map_err(|why| format!("could not listen on {}: {why}", config.listen))?;

  match listener.local_addr() {
    Ok(at) => println!("bmo-node: listening on {at}"),
    Err(_) => println!("bmo-node: listening on {}", config.listen),
  }

  let stop = told_to_stop().map_err(|why| format!("could not take the stop signals: {why}"))?;
  let _loops = start(service.clone())?;

  if let (Some(keys), Ok(listening)) = (service.keys.clone(), listener.local_addr()) {
    tokio::spawn(async move {
      if let Err(why) = keys.attach(listening).await {
        eprintln!("bmo-node: the attachment was not stated: {why}");
      }
    });
  }

  let drain = config.drain();

  match stop::serve(listener, service, stop, drain).await.map_err(|why| why.to_string())? {
    Drained::Finished => println!("bmo-node: stopped, every call finished"),
    Drained::Cut => {
      println!("bmo-node: stopped, the calls still under way cut after {} ms", drain.as_millis())
    }
  }

  Ok(())
}

async fn health(config: Config) -> Result<(), String> {
  // The health verb asks the address the service documents: that address itself carries it, not
  // the socket beside its port (bmo-app-sdk's `docs/transport.md`).
  let client = NodeClient::with_http(&config.local_address(), &config.token, reqwest::Client::new())?;
  let health = client.health().await.map_err(|why| why.to_string())?;

  if health.ready { Ok(()) } else { Err("the service is not ready".into()) }
}

/// The harness plugin's MCP server on standard input and output, calling the service at the address and
/// with the token given, or those the configuration names.
async fn mcp(config: Option<&Config>, url: Option<String>, token: Option<String>) -> ExitCode {
  let Some(url) = url.or_else(|| config.map(Config::local_address)) else {
    eprintln!("bmo-node: mcp needs --url <url> or --config <file>");
    return ExitCode::from(2);
  };
  let Some(token) = token.or_else(|| config.map(|config| config.token.clone())) else {
    eprintln!("bmo-node: mcp needs --token, BMO_NODE_TOKEN or --config <file>");
    return ExitCode::from(2);
  };
  let client = match NodeClient::new(&url, token) {
    Ok(client) => client,
    Err(why) => {
      eprintln!("bmo-node: {why}");
      return ExitCode::from(2);
    }
  };
  match bmo_app_mcp::serve(bmo_node_plugin::server(client)).await {
    Ok(()) => ExitCode::SUCCESS,
    Err(why) => {
      eprintln!("bmo-node: {why}");
      ExitCode::FAILURE
    }
  }
}
