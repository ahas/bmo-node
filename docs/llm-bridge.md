# The tunnel door

`llm-bridge` is the door a node's tunnel comes in by. A node on a network that lets only HTTPS out cannot
open an SSH connection to the machine its service's callers run on, so the node dials that machine over
HTTPS and its SSH rides inside a WebSocket. The door takes the WebSocket and pipes it to the machine's
own SSH.

```mermaid
flowchart LR
  N[a node's tunnel: ssh inside a WebSocket] --> P[the proxy host for the door's public name]
  P --> D[llm-bridge]
  D --> S[this machine's own SSH]
```

## What it does

- **It listens on one port on every interface** and takes a WebSocket only when its bearer is the key of a
  service named in the door's list, or a unit's key the account service's relations admit; it then pipes the
  connection both ways to SSH on `127.0.0.1:22`. Anything else is refused before a byte reaches SSH.
- **A refusal says nothing more:** a request without an admitted key is answered `401` with `unauthorized`,
  and one with an admitted key that is no WebSocket `426` with `upgrade required`.
- **The key is compared in constant time,** so how long a refusal takes says nothing of how much of a key
  a caller had right.
- **What a tunnel sends before SSH answers** waits on the WebSocket and is carried once the connection to
  SSH stands. Either end closing ends the other.
- **The door's list** is `$BMO_DATA_DIR/env/tunnel-door.keys`: one key file's path to a line, each a
  service's own key, which that service's installer adds. The door reads the list and every key file in it
  for each connection, so a key added or taken out counts from the next connection with no restart, and a
  key file that is missing, empty or not `0600` admits nothing.
- **A key the list does not hold is judged by relations:** `POST /callers/check` asks whether the unit
  behind it holds `editor` on `node/door:tunnel`, which `relations.toml` declares for `service:gate` and
  the node service declares as it starts. A key whose unit does not hold it, and an account service that is not
  named or does not answer, are refused; a listed key asks nothing.
- **The account service** is the one `[relations]` names in the node service's configuration,
  `$BMO_DATA_DIR/env/node.toml`, asked with the token that table names and, where
  `$BMO_DATA_DIR/env/identity/node.token` stands, under the node service's key, all read for each such connection.
- **A key appears nowhere else:** no log line, answer or unit file.

## Its settings

- `LLM_BRIDGE_LISTEN` moves the listen, and `LLM_BRIDGE_TARGET` what it pipes to, for a test standing an
  echo in place of SSH. A port of 0 is one the system chooses, named in the line the door prints as it
  starts listening.
- `BMO_DATA_DIR` names the data root the door's list and the node service's configuration are read under,
  `~/.local/share/bmo/data` where it is unset. Where `HOME` is unset too, the door does not start, naming both.
- Each setting is also a flag of the same name (`--listen`, `--target`, `--data-root`), and the flag
  stands over the variable.

## Where it stands

- **The unit is `bmo-llm-bridge.service`,** this repository's `deploy/bmo-llm-bridge.service`, running the
  release's `bin/llm-bridge`. It is marked `binary`: a deployment restarts it only where the binary
  changed.
- **The way in is the door's own,** set up on the machine the door runs on: a public name whose record
  reaches the proxy, a proxy host for that name with WebSocket upgrade on and long read and send timeouts
  forwarding to the door's port, and the machine's firewall opening that port to the proxy's address
  alone.
- **The far end of each tunnel** is one entry in the machine's account's `authorized_keys` for the node's
  tunnel key, allowing nothing but port forwarding, letting the key listen only on the node's own listen,
  and forcing `nologin` as its command. What answers on the public name is the door, and what the door
  reaches is SSH, which still asks for the node's tunnel key.

## Its check

`tests/llm_bridge` starts the binary on a port the system chooses, reads the port from the line it prints,
and asks it over a TCP echo and a stand-in of the account service; the key comparison is held to constant
time by a test of its own.
