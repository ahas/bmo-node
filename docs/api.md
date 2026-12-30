# The node service's boundary

This document states the API of the node service: every route and event it
answers, the clients and the harness plugin it publishes, its configuration and its command. A change to
anything here changes this document in the same commit.

The service is an upstream unit (bmo-chat's `docs/conventions.md`, 「Upstream and downstream」): a harness
can take it as its first entry point through its MCP server, with no other unit running. Routes are
grouped by the resource they act on. The service's own token names no caller: any caller holding it calls
any route but a run or a file transfer, and whether a launch may start on a machine is the caller's own
policy, read from the fields below. A run and a file transfer are the routes a caller calls as itself, with a
token of its own the deployment's configuration names (「Runs」, 「File transfer」,
「Configuration」). A unit may present its own key in place of either token, and the account service's relations
say what it may call (「Who may call」); the service's code names no caller.

## Wire format

The service answers in the common wire format of bmo (bmo-chat's `docs/conventions.md`, 「The common
wire format」 and 「API design」): camelCase keys, times as one integer of epoch milliseconds, every failure
and refusal a non-2xx status with a body of `code` and `error`, and lists as a page of `items` and `more`.
What the service adds to it:

- **Every route needs `Authorization: Bearer <token>`,** `GET /health` among them: the configured token on
  every route but a run or a file transfer, and a caller's own token on those two routes and on no other. A unit may
  present its key instead (「Who may call」).
- **A field written with a question mark** may be null or left out of an answer, and may be left out of a
  request.
- **A figure is a number in the unit its name says** (`celsius`, `watts`, `mhz`, `usedGb`, `megabytes`,
  `usePct`), and a span is in milliseconds (`spanMs`).
- **A node is keyed by its name:** lowercase letters, digits and hyphens, at most 32. A hub is keyed by its
  id, a signed 64-bit integer.
- **A machine** is named as the hardware monitor knows it: `local` for this machine, a node's own name for
  a monitored node, a shared one or a personal one whose row names the account it belongs to. A personal
  node naming no account is no machine: every machine route answers it `not-found` (`docs/hardware.md`,
  「Which machines」).
- **A page** is `{"items": [...], "more": boolean}`; `more` says whether anything stands past the last item,
  and the next page is asked with that item's key or time as `after`.

| Status | Code | When |
|---|---|---|
| 400 | `bad-request` | the body or the query is not the shape the route takes, or a file transfer names a path the node will not take; the error names what is wrong |
| 401 | `unauthorized` | the token or the key is missing or wrong |
| 403 | `forbidden` | the token or the key is known but the caller may not do this: a caller's token on a route but a run or a file transfer, the service's own token on either of those two, a run or a file transfer the node does not let the caller make, or a key whose unit does not hold what the route asks or that no unit owns (「Who may call」); the error names why |
| 404 | `no-route` | no route answers this method and path |
| 404 | `not-found` | nothing stands at the key the path names: no node, hub or machine of that name or id; or, on a file transfer, no file at the path it names on the node |
| 409 | `conflict` | the key is taken: a node of that name, a node for that agent, or a hub at that address, is already listed |
| 409 | `label-taken` | a node's label, or a new node's name, reads alike, case aside, with another node's label or name; the error names that node and says to choose another label |
| 410 | `gone` | an event stream resumed from before the window the service keeps |
| 422 | `name-rule` | a node's name is not lowercase letters, digits and hyphens of at most 32 characters |
| 422 | `bad-field` | a field is out of range, of the other connection type, or names nothing listed; the error names it |
| 422 | `incomplete` | the node's row lacks a field its connection type needs |
| 422 | `not-a-hub-node` | a run or a file transfer names an ssh node, which is reached over its own login |
| 500 | `failed` | the service failed; the error is the failure as a sentence |
| 502 | `upstream-failed` | what the call needed did not answer: a node's hub or its agent, or the account service's relation check or check of a key; the error names which and why |

## The clients and the harness plugin

The service publishes its own clients and its harness plugin, and a caller uses them rather than writing
its own.

- **`docs/openapi.json`** is the contract in OpenAPI 3.1: every route below with its parameters, its body,
  its answer and the codes it can answer, every body a JSON Schema, the events under `x-events`, the
  harness plugin under `x-harness` and its tools under `x-tools`. A body is described as its sender writes
  it, so a field the sender may leave out is not required, and a nullable field is required and may be
  null. It is generated from the service's own types, and a test fails where the committed document
  differs from what the code generates; `cargo run -p bmo-node-plugin --example openapi >
  docs/openapi.json` writes it again.
- **`bmo-node-client`** (`crates/client`), the Rust crate, holds every body of this document as a type and
  calls every route and reads the event stream.
- **`bmo-node-client`** (`packages/node-client`), the TypeScript package, is generated from the same
  document: its types by `openapi-typescript`, its calls by `openapi-fetch`. `bun run generate` writes the
  types again, and `bun run check` fails where they differ from the document.
- **The harness plugin, `bmo-node`** (`crates/plugin`): the MCP server `bmo-node mcp` starts on standard
  input and output (「The command」), and the `bmo-node` skill beside it that tells a harness how to use it
  and how to run a command on a hub node with `bmo/node_exec`. Each tool is one call of one route through the Rust client:

  | Tool | Route |
  |---|---|
  | `node_nodes` | `GET /nodes` |
  | `node_node` | `GET /nodes/{nodeName}` |
  | `node_target` | `GET /nodes/{nodeName}/target` |
  | `node_check` | `POST /node-checks` |
  | `node_machines` | `GET /machines` |
  | `node_machine` | `GET /machines/{machineName}` |
  | `node_readings` | `GET /machines/{machineName}/readings` |
  | `node_memory` | `GET /machines/{machineName}/memory` |

  A harness asks `node_target` how to reach a node before it logs in, and `node_machine` how loaded a
  machine is before it starts heavy work there. A tool's input is the route's path and query parameters by
  name, and `body` for a route that takes one; a refusal comes back as a tool error whose text is the
  status, `code` and `error`.
- **The hosted tool, `node-exec`** (`tools/node-exec`, `docs/tools.md`): the tool host's entry `bmo/node_exec`,
  which runs one command on a hub node through its hub for a caller whose account owns the node, as the
  account service's relations answer it, handing it the caller's saved secrets by name where the call names them, and answers
  its exit code and output. It is not among the plugin's tools, which know
  no caller, and neither is a run (「Runs」) or a file transfer (「File transfer」), each of which a caller
  makes as itself with a token of its own or its unit's key.
- **The node tools, `nodes`** (`tools/nodes`, `docs/tools.md`, 「The node tools」): the tool host's entries
  `bmo/node_list`, `bmo/node_show`, `bmo/node_add`, `bmo/node_set` and `bmo/node_remove`, which list, show,
  register, change and remove nodes through the routes above. Every call is judged by node ownership the way
  a run is (`docs/tools.md`, 「Who may run a command on which node」): the listing answers the nodes the caller
  reaches, each call naming a node is judged on that node, and registering a new machine stands only for an
  account holding `editor` on the node list, `node/list:nodes`. A removal runs only once the person the machine belongs to approved
  it.
- This document is the canonical statement: where the document, the code and the clients disagree, the
  code is repaired and both clients generated again.

## Nodes

| Method and path | Sends | Answers |
|---|---|---|
| `GET /nodes` | query `after?`, the name of the last node read, and `limit?` | a page of nodes in the list's order; an `after` naming no listed node is `bad-request` |
| `POST /nodes` | `name`, `label?`, `role?`, and either an ssh node's `host`, `user`, `port?`, `keyPath?` and `shell?`, or a hub node's `hubAddress` and `agentName` | 201 and the new node, last in the list: an ssh node `shared`; a hub node registered by hand for an agent attached to that hub (below) |
| `GET /nodes/{nodeName}` | | the node |
| `PATCH /nodes/{nodeName}` | any of `label`, `role`, `ownership`, `account`, `host`, `user`, `port`, `keyPath`, `shell`; null clears `keyPath`, `role` and `account` | the node; a changed address, port, login account, key or shell clears the last check; a node made `shared` loses its account; the answer carries `runningWork`, `run-to-end`: a run already on the node finishes on the login it went out on, and the change holds from the next run |
| `DELETE /nodes/{nodeName}` | query `leave?`, `true` to send a hub node's agent a leave first | 204; a leave the hub refuses or cannot be sent is `conflict` with the hub's reason, and nothing is removed. A removed hub node records its agent beside its hub, and the record holds the agent out of the list until it is registered again (`docs/nodes.md`, 「What a node is」). The route takes the service token or a unit's key; the command and the hosted tool confirm a removal before they ask it (`docs/nodes.md`, 「Registering and changing a node」; `docs/tools.md`, 「The node tools」) |
| `GET /nodes/{nodeName}/target` | | how to reach the node (below) |
| `POST /nodes/{nodeName}/control` | `request`, one line with no line break, and `waitMs` | the line the control engine of an ssh node's PC answered as `answer`, or `unanswered`, `unreached` where nothing was sent and `ended` where whether it was carried out is not known, with `why`; an ssh node whose login answers in PowerShell alone, over the login kept to it (`docs/tools.md`, 「The PC tool」), any other `bad-field` |
| `POST /nodes/{nodeName}/control/live` | `line`, the first line of a call kept open, one line with no line break | the PC's lines streamed as `application/x-ndjson` through the first that does not start `{"live":`, the call's number in the `x-control-talk` header; closing the connection cuts the call; the same nodes as above; `upstream-failed` where nothing was sent |
| `POST /nodes/{nodeName}/control/live/{talk}` | `line`, one line with no line break | 204 once the line is on its way into that call; `not-found` where no call of this node is open under the number |
| `POST /nodes/{nodeName}/runs` | `account`, `command`, `shell?`, `cwd?`, `env?`, `distro?` | one command run on the node for the caller, answered with its end (「Runs」) |
| `POST /nodes/{nodeName}/file` | query `account`, `path`, `total`, `checksum`; the body the file's raw bytes | the file written on the node through its hub (「File transfer」) |
| `GET /nodes/{nodeName}/file` | query `account`, `path` | the file's raw bytes, streamed from the node through its hub (「File transfer」) |

A node holds no credential, only where one is kept:

| Field | What it is |
|---|---|
| `name`, `label` | the node's name, its key, which never changes and which every reference names it by, and its label, the name a person reads, which renaming the node changes (`docs/nodes.md`, 「What a row holds」) |
| `kind` | `ssh` or `hub` (`docs/nodes.md`, 「What a node is」) |
| `hubId?`, `agentName?`, `machine?` | a hub node's hub, the name the hub knows the node's agent by, and the fingerprint of the machine the hub last said the agent runs on, by which the node follows its agent across a rename (`docs/nodes.md`, 「What a node is」) |
| `address` | where it is reached: `user@host`, `:port` after it where the port is not 22 and ` (PowerShell)` where the login answers in PowerShell; `agent @ hub address` for a hub node |
| `credential?` | where the credential is kept: an ssh node's key path, or the token file of a hub node's hub |
| `ownership` | `shared`, a machine of the platform, or `personal`, a person's own PC (`docs/nodes.md`, 「A node's ownership」) |
| `account?` | the account a personal node belongs to, its id as a decimal number written out; none on a shared node |
| `monitored` | whether the hardware monitor reads the node, which its own ownership and account answer: a shared node, or a personal node whose row names the account it belongs to (`docs/hardware.md`, 「Which machines」) |
| `role?` | the services the node is reserved for, joined by `+` (`docs/nodes.md`, 「A node's role」) |
| `callers` | the callers with a token of their own the node lets make a run or a file transfer on it, by name, none where it lets none (`docs/nodes.md`, 「A node's callers」) |
| `state` | the last check's state: `connected`, `disconnected`, `auth`, `hostkey`, `unreachable`, `error` or `unknown` (`docs/nodes.md`, 「The states」) |
| `tone` | `good`, `bad` or `unknown`, as the policy's node states give it; `unknown` for a personal node that is `disconnected` or `unreachable` (`docs/nodes.md`, 「The states」) |
| `detail?`, `checkedAt?`, `connectedAt?` | the last check's line, when it was made, and when the node was last found connected |
| `up` | the last check found the node connected and was made within the link window (`docs/nodes.md`, 「A node's link」) |
| `thisMachine` | an ssh node whose host names this machine (`docs/nodes.md`, 「This machine」) |

A caller words each state and tone itself; the service hands the codes.

**The target** is the one form a node is reached by, whatever reaches it: `nodeName`, `kind` and `role?`,
then

- for an ssh node: `host`, `port`, `user`, `keyPath?` and `shell` (`posix` or `powershell`), with
  `sshOptions`, the OpenSSH options of a batch login, each given after `-o`, the options a key brings among
  them where the node names a key, the same for `ssh`, `sftp` and `scp` alike; and `sshArgs`, the same
  login laid out for `ssh` ahead of the command: each option after `-o`, `-i` and the key with its home
  expanded where the node names one, `-p` and the port, and `user@host` last. `keyPath` is as the row holds
  it, a leading `~/` meaning the home of the account that reads it; where `HOME` is unset, a key through the
  home is refused, naming the path;
- for a hub node: `hubId`, `hubAddress`, `hubTokenFile`, the file the hub's control token is kept in,
  `agentName`, and `shell`, the language its agent's host takes a command in as the row holds it, read off the
  shells its hub says the agent offers (`docs/nodes.md`, 「What a row holds」), `posix` until a pass has read
  it; `hubVariables`, the names of the variables the hub's settings file keeps what reaches it under (`key`,
  `credential`, `port`, `streamPorts`), never their values, absent for an ssh node; `sshOptions` and `sshArgs`
  are empty.

The target names where the credential is kept and never the credential. A node whose row lacks a field its
connection type needs is refused `incomplete`.

A hub node is added when its agent attaches to a listed hub (`docs/nodes.md`), or registered first under a
name of a person's choosing with `hubAddress` and `agentName`: the hub's control address as it is listed, and
the agent's name as the hub knows it. The hub is asked before anything is written. A hub not listed is
`bad-field`, saying to list it first; an agent the hub does not list as attached is `bad-field`, saying to
start it or check its name; a hub that cannot be asked is `upstream-failed` with what it met; an agent a node
stands for already is `conflict` naming that node, which is renamed by its label; and ssh fields beside them,
or one of the two without the other, are `bad-field`. A hand registration is also the one road back for an
agent a person removed: it lifts the hub's record of the removal, which a passing agent cannot (`docs/nodes.md`, 「What a node is」). A label another node reads alike with is `label-taken`
on the add and the change alike, naming that node. A hub node takes `label`, `role`, `ownership` and `account` alone. An `account` that is not
a decimal number, or one given to a node left or made `shared`, is `bad-field`. A node's `callers` are written by the command
alone, or by the configuration as a personal node joins, never by a route, so no caller lets itself onto a node
(`docs/nodes.md`, 「A node's callers」).

### Runs

A run is one command a caller runs on a hub node through the node's hub, or here on the node that is this
machine, for a person whose own node it is or who stands among its service users, answered with the command's
end. It is a computation that keeps nothing: the service records no run.

- **The caller is named by its own token,** one of the callers the configuration lists (「Configuration」), or by
  its unit's key (「Who may call」). The service's own token names no caller and is refused here `forbidden`. A
  bearer that is neither token is read as a key: one no unit owns is `forbidden`, and where no account service is
  configured it is `unauthorized`.
- **The body:** `account`, the person the caller acts for, as the account's id written out; `command`, the
  command's text; and, as the hosted tool takes them, `shell?`, `powershell`, `wsl` or `linux`, the shell the
  node's host takes a command in where none is named; `cwd?`, the folder it runs in; `env?`, variables laid over
  the agent's environment; and `distro?`, the WSL distribution a `wsl` command runs in.
- **What is checked, in this order,** before the hub is asked anything:
  1. a node no row holds is `not-found`; a name no node bears is read as the agent a hub node stands for, the name
     a person's machine is bound by at its hub, and reaches the one hub node standing for an agent of that name;
  2. a node whose `callers` do not name a token's caller is `forbidden`, the error naming the node and the
     caller; a key is instead judged here for `account`, by what 「Who may call」 states, and its node's
     `callers` are not read;
  3. an ssh node is `not-a-hub-node`: it is reached over its own login with its target's `sshArgs`. The one
     ssh node a run goes to is the node that is this machine (`docs/nodes.md`, 「This machine」) whose login
     `user` is the user the service runs as, which is reached here (below);
  4. the account service is asked first whom the node's `owner` is, in a `POST /relations/subjects`, and a node
     nobody owns is `forbidden` as one that has no owner, whoever asks; then in one `POST /relations/checks`
     whether `account` owns the node or stands among its service users, or, on a node the platform owns, is an
     administrator (`docs/nodes.md`, 「Who reaches a node」), and a node it neither owns nor serves is `forbidden`, the error naming the account, the node and
     the object no relation stands on: `owner` or `member` on an owned node, `member` or `admin` on a node the
     platform owns.
     An account service that is not configured lets no run through and is `forbidden` saying so; one that does
     not answer, or answers something that does not read, is `upstream-failed`, the error naming the status and
     what the answer said, and never that the node is no one's.
- **A run on the node that is this machine is made here,** as the service's own user, with no hub between: the
  command in that user's login shell (`bash -lc`), its `cwd` and `env` laid over the service's environment,
  its whole tree in a process group of its own, and the last 64 KiB of each stream kept, as a hub's Linux
  agent makes a run. It takes the Linux shell alone: a run naming `powershell` or `wsl` there is
  `upstream-failed` saying so. A run still going after ten minutes has its tree ended, the terminate signal
  first and the kill five seconds after, and is answered with the signal that ended it.
- **The answer** is 200 and the run as the hosted tool answers it (`docs/tools.md`, 「A call」): `node`, the
  `shell` it ran in, `exitCode`, null where the hub reports none, `signal`, the signal that ended it, or null,
  and `stdout` and `stderr` as text, each its last 64 KiB, with `stdoutCut` and `stderrCut` saying where more
  came. A command that ran and ended with any code is answered, not refused.
- **A node out of reach is `upstream-failed`,** told apart as the tool tells it: the hub refusing the token, the
  agent not attached, the hub not answering, the token file unreadable, the hub ending the run before the
  command's end and its stream breaking off. Output that came before a break is said in the error with it.
- **A run is held to the hub's own ceilings** on its time and its output, and the service adds none: the call
  waits for the hub's stream to end. A caller whose work runs longer starts it on the node as a unit of its own
  and reads it back with later runs.

### File transfer

A file transfer moves one file's bytes to or from a hub node through the node's hub, or here on the node that is
this machine, for a person whose own node it is or who stands among its service users. Through a hub it is the
hub's own transfer relayed: the service holds no file, no part of one, and no record of a transfer.

- **The caller is named by its own token or its unit's key,** as on a run, with the same refusals.
- **The query:** `account`, the person whose node it must be, as the account's id written out; `path`, the
  whole file's path on the node; and, on an upload, `total`, the body's byte count, and `checksum`, its sha256
  in lowercase hex.
- **The body of an upload** is the file's raw bytes as `application/octet-stream`, read as they arrive and
  handed straight on, so a file of any size goes through without standing in the service.
- **What is checked, in this order,** before the hub is asked anything, being the list a run checks and the
  same refusals (「Runs」):
  1. a node no row holds is `not-found`; a name no node bears is read as the agent a hub node stands for, the name
     a person's machine is bound by at its hub, and reaches the one hub node standing for an agent of that name;
  2. a node whose `callers` do not name a token's caller is `forbidden`, the error naming the node and the
     caller; a key is instead judged here, as on a run;
  3. an ssh node is `not-a-hub-node`: it is reached over its own login with its target's `sshArgs`, but for
     the node that is this machine reached as the service's own user, as on a run;
  4. the account service is asked first whom the node's `owner` is, in a `POST /relations/subjects`, and a node
     nobody owns is `forbidden` as one that has no owner, whoever asks; then in one `POST /relations/checks`
     whether `account` owns the node or stands among its service users, or, on a node the platform owns, is an
     administrator (`docs/nodes.md`, 「Who reaches a node」), and a node it neither owns nor serves is `forbidden`, the error naming the account, the node and
     the object no relation stands on: `owner` or `member` on an owned node, `member` or `admin` on a node the
     platform owns.
     An account service that is not configured lets no transfer through and is `forbidden` saying so; one that
     does not answer, or answers something that does not read, is `upstream-failed`, the error naming the status
     and what the answer said, and never that the node is no one's.
- **The hub is asked its own transfer,** with the control token read out of the node's hub's token file for
  that one request: the hub's `POST /upload` for an upload, and its `POST /download` for a download, each
  aimed at the node's agent. The agent writes an upload at a temporary path and moves it into place only once
  the bytes it assembled match the declared `total` and `checksum`, and it ends a download only once it has
  sent them whole; the service adds no check of its own and keeps nothing of either.
- **On the node that is this machine the transfer is made here,** as the service's own user, on a whole path
  alone: an upload is written at a temporary path beside its own and moved into place only once its bytes match
  the declared `total` and `checksum`, and a download is read whole and answered with its length. The refusals
  are the same as through a hub: a path that is not whole, a folder that is not there, or a place the user may
  not write or read is `bad-request`; nothing at the path is `not-found`; bytes that did not verify are
  `upstream-failed`.
- **An upload's answer** is 200 and `node`, `path`, `total` and `checksum`, once the hub's agent has
  acknowledged the verified write, or the write here was verified and put in place.
- **A download's answer** is 200 `application/octet-stream` with `Content-Length` the file's byte count and
  its bytes streamed, the answer ending when the hub says the file is whole.
- **What the hub or its agent refuses before any byte is written or read is answered as a refusal,** the error
  saying what was met: a path the node will not take (a folder that is not there, or a place it may not write
  or read) is `bad-request` naming the node and the path; nothing standing at the path a download named is
  `not-found` naming the node and the path; the hub refusing the token, the agent not attached, the hub not
  answering, the token file unreadable, bytes that did not verify and a transfer the hub gave up are
  `upstream-failed` naming which and why.
- **A transfer that breaks after its first byte cannot change its answer.** The caller sees the body end
  short of the length it declared, and the service holds nothing of what came.

## Watchings

A watching keeps the screen of a node's PC coming to the service, asks the screen watching agent what changed and
hands each piece of news over once. It is held in the service's memory, one for each controller on each node.

| Route | Takes | Answers |
|---|---|---|
| `POST /nodes/{nodeName}/watchings` | `controller` (`key`, `label`, `role`: `supervisor` or `worker`), and `engine?` | `watching`, and `why` where the watching is set up and could not begin. It begins a watching or goes on with the standing one, and is said at each use of the PC |
| `GET /nodes/{nodeName}/watchings/{controller}/news` | query `next?` | `watching`, `text`, null where nothing is new, and `figures?`. With `next` it answers once news has waited ten seconds to be taken, or the watching has ended |
| `POST /nodes/{nodeName}/watchings/{controller}/pause` | | a stream held open: while it is read, nothing is asked of the model. Closing it lets the looks go on; it ends with the watching. `not-found` where none goes on |
| `DELETE /nodes/{nodeName}/watchings/{controller}` | | the watching ended, and the news it left untold |
| `GET /watchings` | query `controller` | `items`, the `node` of each watching of that controller |

- **The PC is reached over the node's own road:** the hub's stream for a hub node, the login kept to it for an ssh
  node whose login answers in PowerShell. The first line is a request of no actions with
  `live: {width: 1280, picturesOnly: true}` and no `seconds`, so a PC too old to send pictures alone refuses it and
  lends its mouse to nobody. Each picture is acknowledged as it comes and every three seconds after. A PC whose
  control engine is being replaced is opened again, three times running at most.
- **The agent** is the one of the feature `screen-watcher`, asked at the model gateway as `agent:screen-watcher`
  under the gateway's key (`docs/tools.md`, 「Watching the screen」), one request at a time and only where the screen
  has changed. Its readiness is asked before a watching is opened, not while one stands. With no key, or the
  feature switched off, nothing is watched and no `why` is given; another refusal is the `why`. Neither opens a
  call to the PC. Each request carries `x-bmo-watch`.
- **The changes are found before the model is asked,** in cells of 16 pixels, each new picture against the one
  last answered about:
  - a cell has changed where it differs in more than the light on it;
  - a cell that goes back and forth between two looks within 10 seconds blinks, and shows as it was answered about;
  - a cell that keeps turning within 10 seconds moves, and is asked about only where nothing else changed; where
    something else did, a moving cell outside the parts shown waits for a later look;
  - a change of brightness alone is asked about once, 10 seconds or more after the look before.
- **A request shows one of three things,** each after the instruction that stays as it is:
  - the changed parts, two at most, each before and now with its place, beside the whole screen small, with
    nothing said before them;
  - the whole screen, where the parts would be more than a quarter of it. These requests alone go on in one
    conversation, so the model server reads only the new picture; it starts over from the last picture answered
    about after six pictures or a request of another kind;
  - the whole screen small, before and now, where only the light moved, with nothing said before it.
- **The news** is `PC:`, `Last seen:` with the seconds since, `Now:` where how the screen stands is new, and
  `Changes:`, one line each with the time of the picture that showed it, the oldest first. The first answer is how
  the screen stands and no change; the line that starts `now:` and every line after it say how the screen stands;
  change lines in the same words as the answer just before are not told again. At most 40 changes are held untold, the oldest left out. An answer the length limit cuts counts without its
  unfinished line.
- **`figures`** are the medians of the latest looks: `waitedMs` and `beside`, the model gateway's line and the
  requests on the model node beside it, `firstMs`, to the first words of the answer, `answerMs`, from those to the
  whole answer, `totalMs`, `cachedTokens`, the prompt the model server had
  read already, and `changeToNewsMs`, from a changed picture to its news handed over.

No length of time ends a watching. It ends, and its news says why, at:

- `DELETE`, when the PC work is done;
- the PC's person cutting it off, the screen locking, or the PC closing the call;
- a stop of the service, which holds watchings in memory alone;
- 30 minutes with no `POST`: a watching forgotten would go on taking pictures of a person's screen and keep one of
  the model's nodes to itself;
- the third `next` answer with news running with no `POST` between: a caller woken again and again that never
  touches the PC has stopped working it;
- three looks running that fail or come cut off, each given 30 seconds: a watching whose model does not answer
  would tell nothing while the screen is taken;
- the gateway's refusal of a look as the agent rests (`function-off`, `unknown-agent`, `agent-off`, `no-road`,
  `road-closed`), at once: asking again changes nothing.

## Node checks

| Method and path | Sends | Answers |
|---|---|---|
| `POST /node-checks` | `nodeNames?`, the nodes to check; every node where it is empty or left out | 201 and `items`, each node checked now as `GET /nodes/{nodeName}` answers it after its check; asked for every node, one whose check from a pass is still out is left to that check and answered as its row stands (`docs/nodes.md`, 「How a node's state is known」); a name no node holds is `bad-field` |

A check keeps nothing of its own: each node's `state`, `detail` and `checkedAt` carry what it came to.

## Hubs

| Method and path | Sends | Answers |
|---|---|---|
| `GET /hubs` | | a page of every hub, in the order they were listed |
| `POST /hubs` | `address`, `tokenFile`, `label?` | 201 and the hub |
| `DELETE /hubs/{hubId}` | | 204; every hub node reached through it is removed with it |

A hub is `id`, `address`, its control address, `tokenFile`, the file its control token is kept in,
`label?` and `createdAt`.

## Machines

| Method and path | Sends | Answers |
|---|---|---|
| `GET /machines` | | a page of every machine the hardware monitor knows: this machine, then every monitored node in the list's order, each with the recorder's latest reading |
| `GET /machines/{machineName}` | | the machine, with its latest reading |
| `PATCH /machines/{machineName}` | any of `tracking` and `cpuLimit`; null clears `cpuLimit` | the machine; the recorder follows a tracking switch at once, and a limit is above 0 °C and below 127 °C |
| `GET /machines/{machineName}/readings` | query `after?`, `before?`, `limit?`, `spanMs?` | a page of the machine's past readings (below) |
| `GET /machines/{machineName}/memory` | query `after?`, `before?`, `limit?` | a page of the machine's memory samples, who held its memory and when (below) |

A machine:

| Field | What it is |
|---|---|
| `name`, `label` | the machine's name and how it is shown |
| `kind` | `local`, `ssh` or `hub` |
| `tracking` | whether the machine's live tracking is on; a machine not tracked has neither a reading nor a failure |
| `cpuLimit?` | the CPU limit set for the machine, in °C |
| `readAt?` | when the reading or the failure came; null where the machine is not tracked |
| `hardware?` | the reading as the monitor draws it: `host?`, `kernel?`, `os?`, `hostOs?`, `wsl`, `sensorLibrary?`, `uptimeSeconds?`, `load?`, and one group per piece of hardware, `cpu`, `memory`, `gpus`, `storage`, `board` and `services` (`docs/hardware.md`); null where the machine was not read |
| `failure?` | what was met where the machine could not be read |
| `standing?` | this machine as the minute look last read it (below); null for any other machine |

`GET /machines/{machineName}` reads a tracked machine itself where the recorder has nothing fresh of it
(`docs/hardware.md`, 「How often」); `GET /machines` answers what the recorder holds and reads no machine.

A figure that could not be read is null, and a CPU power the account may not read is the code `denied`; a
caller words both.

**The standing** (`docs/machine.md`):

- `reading?`: `at`, `load1`, `threads`, `memTotalGb`, `memAvailableGb`, `swapTotalGb`, `swapFreeGb`,
  `diskFreeGb?`, and `memory?` and `cpu?`, each pressure's `some` and `full?` lines with their `avg10`,
  `avg60` and `avg300` in percent; null where the machine could not be read.
- `alerts`: each pressure that stands now, by `cause`: `memory` with `fullPct`, the memory `full` over the
  last minute, `alertPct`, the alert line, and `minutes` it has stood; `disk` with `freeGb`, the data
  root's disk's free space, and `limitGb`, the line.
- `browsers`: how many browser main processes run.
- `scopes`: what each scope holds, largest first: `scope`, `megabytes` and `browsers`.
- `largest`: the five largest processes: `pid`, `name`, `megabytes` and `scope?`.

**A reading** is one stretch of a machine's recorded figures: `machineName`, `at`, the stretch's start,
`spanMs`, its width, and one group per piece of hardware, each figure a band of its `min`, `max` and `mean`
over the stretch, left out where nothing was recorded:

- `cpu`: `usePct?`, `celsius?`, `watts?` and `mhz?`;
- `memory`: `usedGb?`, `availableGb?`, `shmemGb?` and `swapUsedGb?`;
- `gpus`: per GPU, `index` with `usePct?`, `celsius?`, `watts?`, `mhz?` and `vramUsedGb?`;
- `storage`: per device, `key` with `usedGb?` and `celsius?`;
- `fans`: per fan, `chip` and `label` with `rpm?`.

The readings route answers the stretches of `spanMs` that start after `after` and before `before`, oldest
first, at most `limit` of them; a stretch nothing was recorded in is left out. `spanMs` is 1000 where none
is given. A span under a minute is a whole number of seconds and is read out of the live record, which
reaches fifteen minutes back; a span of a minute or more is a whole number of minutes, read out of the
minutes' rows, which reach two days back, and one of a whole number of half hours out of the half hours'
rows, which reach thirty-one days back (`docs/hardware.md`, 「History」). `after` defaults to the reach and
is held to it; `before` defaults to now. Any other span is `bad-request`.

**A memory sample** is one look at who held a machine's memory (`docs/hardware.md`, 「Who holds the memory」):

| Field | What it is |
|---|---|
| `machineName`, `at` | the machine, and the second the look was taken at |
| `availableGb?`, `shmemGb?`, `swapUsedGb?` | the machine's `MemAvailable`, `Shmem` and swap used at that reading; null where not read |
| `processes` | the largest processes by resident memory and swap together: `pid`, `name`, `unit?`, the unit its control group names, `rssMb`, `shmemMb`, its `RssShmem`, and `swapMb` |
| `units` | the largest service and scope control groups by memory and swap together: `unit`, `currentMb`, `anonMb`, `shmemMb`, `fileMb` and `swapMb` |

The memory route answers the samples taken after `after` and before `before`, oldest first, at most `limit` of them,
500 where none is given: every five seconds over the last fifteen minutes, and before that each minute's sample of the
lowest `MemAvailable`, reaching seven days back. `after` defaults to the reach and is held to it; `before` defaults to
now. A machine read by no such look answers an empty page. The next page is asked with the last item's `at`.

## Events

- **`GET /events`** is the one stream, as server-sent events. Each event's SSE `event` is its kind, its
  `id` the service's event number, a signed 64-bit integer that only grows, and its data `{"id", "kind",
  "at", "data"}`, the inner `data` being the member as a GET answers it, or its key alone for `deleted`.
- **A reader resumes** with `Last-Event-ID` or `after`, the number of the last event it read, and narrows
  with `kinds`, a comma-separated list, and `machineName`, which keeps the `machine.changed` and
  `reading.created` events of that machine alone. A stream opened with neither starts at the moment it is
  opened.
- **The window** is the last 4096 events, held in the service's memory. A resume from before it, or from a
  number an earlier run of the service gave, is answered 410 `gone`, and the reader reads the collections
  again.
- **A reader asking `Accept: application/json`** is answered the same events as a page, by `after` and
  `limit`, for a caller that polls.
- **A comment line every fifteen seconds** keeps the stream open.

| Kind | Data | Published when |
|---|---|---|
| `node.created` | the node | a node is registered, or a hub's agent joins the list |
| `node.changed` | the node | a node's fields or its check's state, tone, detail or link move; a check that moves nothing but its times publishes nothing |
| `node.deleted` | `name` | a node is removed, by a route, with its hub, or as an agent its hub names departed |
| `machine.changed` | the machine | its tracking or CPU limit is changed, or this machine's alerts move (`docs/machine.md`) |
| `reading.created` | a reading, `spanMs` 1000 | the recorder takes a reading of a tracked machine, once a second |

A change made by the command, which writes the store itself, is published by the service's next pass.

## Health

- **`GET /health`** answers `ready`, `reason`, null when ready and otherwise why not, and `version`: ready
  once the store is open and migrated and the loops have started.
- **`bmo-node --config <file> health`** asks the service the configuration names, waits for its answer,
  and ends 0 where it answers ready; a service not listening refuses the connection and ends it at once.
  The deployment waits on it.

## Stopping

The service stops on SIGTERM, which a deployment or systemd sends when its unit is stopped, and on SIGINT
from a terminal. It drains before it ends:

- **It stops accepting at once.** The listening socket closes, so a caller connecting after the signal is
  refused and asks the next run.
- **Every event stream ends,** so no reader holds the stop open. The reader connects to the next run, where
  a resume from this run's numbers is answered 410 `gone` and it reads the collections again (「Events」).
- **A call under way is given the drain to finish,** thirty seconds unless the configuration sets another,
  and answers as it would have, with whatever it wrote kept. A connection with no call under way closes. A
  call still running when the drain is out is cut as the process ends, having written nothing more: its
  caller sees the connection drop and asks the next run.
- **The loops end with the process.** A node check pass, a recorder run or a machine look cut midway writes
  nothing more, and the next run starts each loop's first pass at once.
- **The signal reaches the service alone.** The unit sends SIGTERM to the service's own process and not to
  the logins and probes it started, so a call under way is not cut by its own login ending under it;
  whatever the service started that still runs when it ends is killed with it.

## Configuration

The service's binary, `bmo-node`, reads its configuration from the TOML file its `--config` names, at
start, and holds it for its life. Deployed, the file stands under the data root as `env/node.toml`, and
each release links to it as `node.toml`; the unit does not start where the data root holds none.

| Setting | Key | What it is |
|---|---|---|
| listen address | `listen` | where the service answers, as `host:port` |
| token | `token` | the service's own bearer token, which a caller without a key presents |
| data root | `data_root` | the shared data root; node's own files stand in its `node/` folder (`docs/store.md`) |
| this machine's name | `machine_label` | how this machine is shown, where none is set the system's host name; where neither is had, the service does not start |
| scope variable | `scope_variable` | the environment variable a process's scope is read from (`docs/machine.md`, 「What is read」); where none is set, no process has a scope |
| drain | `drain_ms` | how long a call under way is given to finish once the service is told to stop, in milliseconds (「Stopping」); where none is set, thirty seconds |
| callers | `[callers.<name>]` | one table for each caller with a token of its own, keyed by its name, lowercase letters, digits and hyphens of at most 32: `token_file`, the file holding the caller's bearer token, its surrounding whitespace dropped; and `personal_nodes`, `true` where every personal hub node is written with the caller as it joins the list (`docs/nodes.md`, 「A node's callers」), `false` where not given; where none is set, no caller makes a run or moves a file |
| callers' folder | `callers_dir` | the folder each caller declares itself in, one `<name>.toml` holding the same table as `[callers.<name>]`; where none is set, `env/node-callers` under the data root. A name both the folder and `[callers]` hold is the table's; a declaration that does not read stops the service from starting |
| model gateway | `[gateway]` | where a watching's agent is asked: `address`, the gateway's base address; where none is set, `http://127.0.0.1:18030`. Its key is `env/llm-gateway.key` under the data root |
| account service | `[relations]` | the account service asked whether an account owns a node, for a run or a file transfer (`docs/nodes.md`, 「Who reaches a node」), and what a unit's key holds (「Who may call」): `url`, its base address; and `token_file`, the file holding the bearer token presented there; where none is set, no run and no file transfer is let through and no key is taken. A file that still holds the former `[owners]` table is read and that table never used |

- **`monitored_accounts`, a key a file may still hold,** is read and never used: whether a node is monitored is
  its own row's (`docs/hardware.md`, 「Which machines」), so a file holding it starts the service all the same.
- **The callers' tokens and declarations are read once, at start,** and the service does not start where a file cannot be read,
  holds no token, or holds the service's own token or another caller's. A changed token is taken up by a
  restart.
- **The account service's token is read for each call made on it,** so a token changed where it is
  kept is taken up at once, and it goes nowhere else: not into an answer, an event or a log line.
- A path in either may start `~/`, the home of the account the service runs as; where `HOME` is unset, such a
  path stops the service from starting, naming it.
- **The service's token is the install's token `node.service`,** in `env/node.token` under the data root, written
  as `sk-bmo-` followed by 64 hexadecimal digits so the platform's secret shapes find it by its prefix. The install
  never rewrites a token file that stands and the service compares the whole value, so a token made before in
  another shape keeps working. `bmo install --rotate node.service` makes it anew: it writes the file, carries the
  value into every install-declared settings and line file holding the old one (`env/node.toml`, the web console's
  `NODE_TOKEN`, and each caller's own declared settings), and restarts each live
  repository reading it. A copy a person put anywhere else
  is not reached.
- **A caller's own token is its own install's,** declared and rotated by the caller's repository under the
  caller's token name; the service reads it at start, so a rotated one is taken up by the service's restart.
- **The account service's token is its own server token, `env/web.token`,** which `[relations]` names by path
  alone, so `bmo install --rotate web.server` reaches it where it is kept; it is read afresh for each call.

### Settings an earlier install wrote

The install writes `env/node.toml` only where it does not stand, so an install made before the relations holds no
`[relations]`. Every deployment therefore runs `bmo-node --config node.toml settle-settings` before the flip
(`testbed.toml`, step `settle-settings`), and its failure stops the flip.

- **The relations:** where the file the release's `node.toml` links to names no `[relations]`, the step adds one:
  `url`, the `WEB_ADDRESS` of the account service's `env/web.env`, and `token_file`, the path of its `env/web.token`
  under the data root as the file writes it, never the token. Every other table and key stands as written, an
  `[owners]` table among them, which is read and never used. The changed file is written beside the old one with
  its mode, read back as this release's configuration, and replaces it only once the account service answers a
  relation question with that token. A file that names `[relations]` already is left as it is.
- **Callers that are gone:** `bmo-node --config node.toml drop-callers <name>…` takes each named caller's
  `[callers.<name>]` table and its declaration in the callers' folder away, every other line standing and its
  token file left, which is the caller's own. The deployment runs it before the flip (`testbed.toml`, step
  `retired-callers`).
- **The saved secrets, moved once:** before each account kept its own secrets under `env/users/<account>/`, the
  console saved the platform administrator's into `env/` itself, for account 1. The step copies them once into
  `env/users/1/` and records that it ran in `node/secrets-migration.toml` under the data root: the account, the
  reason, the names copied and the names left because the folder held them already. A deploy that finds the record
  copies nothing, so it is no standing rule; and where account 1 holds no `admin` on `platform:root`, as `POST
  /relations/subjects` answers it, the record is written with nothing copied. A file is copied only where it is a
  plain file directly under `env/` whose name the secret store lists and that is a person's secret, not a service's
  file or a backup: no `.before-`, `.bak`, `.old`, `.off-`, `.on-`, `.previous` or `~` in its name; no `.toml`,
  `.env` or `.sh` ending; neither `node` nor `caller` in it; not named after a repository or a unit of the set, that
  name alone or followed by `.` or `-`; not declared as a `[[token]]`, `[[settings]]` or `[[line]]` file of an
  `install.toml` or `bmo-app.toml`, or an `env_links` target of a `testbed.toml`; and none of this service's own
  files, the tunnel door's `tunnel-door.keys`. The set is what `env/testbed.env` names: `BMO_TESTBED_SET`'s
  `presets.toml` repositories, the checkouts `BMO_TESTBED_SET_WITH` names, and every checkout two folders under the
  set whose deploy tree stands on this machine, one for each tree; a repository goes by its name with and without
  `bmo-`, its folder, its deploy tree's folder and its units. The originals stay. A copy is made mode 600, its
  folder 700. Each name copied is printed, never a value; a machine with no `env/testbed.env` copies nothing.
  `--dry-run` prints the names it would copy and changes nothing.

## The console face

- The service serves a console bundle (bmo-ui's `docs/console-bundles.md`) with three panels: the machines and, for
  the administrator, the node list on the console's `monitor-tab`, and one machine on `monitor-item`.
  `GET /console-manifest` and the files under `/console/`, built from `client/` into `client/dist` of its release,
  are answered to the service's token or the key of a unit holding `editor` on `node/console:root`.
- A call carrying `Owner-Role` is a screen's: it reaches `GET /viewer`, `/nodes`, `/machines` and a machine's
  readings, and `PATCH` of a machine; `PATCH` and `DELETE` of a node for `administrator` alone. Any other is `403`
  `forbidden`. A node is answered it without how it is reached, its role, callers or check detail, and a screen
  changes its `label`, `ownership` and `account` alone. A
  machine is answered it without its `standing`.
- `GET /viewer` answers `{"administrator": bool}`, whether the screen asking is the administrator's.
- The panels read the accounts' names from the console's `GET /api/users`.
- Its attachment states the console section `monitor`, whose write a machine's change asks, and the sentences
  the console shows of the machines, each keyed `machines.` and the console's own key, from the packs under
  `crates/server/lang/attached/`.

## Who may call

- **The service's design is `relations.toml`,** at the repository's root and compiled into the binary: each
  `[[relation]]` is a unit that calls it, the relation it holds and why, or a `# no relation:` comment for an access
  that is not between two units of the platform. Where `[relations]` is configured, the service declares it on the
  account service in the background as it starts, under its key (`env/identity/node.token` of the data root, made by the
  `identity` deploy step), asking again every five seconds while the account service does not answer, and logs
  a refusal once. With no account service configured it declares nothing and takes the tokens alone.
- **A bearer that is no token is a key.** The account service says which unit it belongs to and whether the unit holds
  the relation the route asks, `viewer` for a read and `editor` for any other method, on the object of the route's
  kind: `node/list:nodes` for the nodes, the checks and the hubs, `node/node:<name>` for a node's target, its PC's control, the kept calls among it, and its watchings, whose news
  asks `editor` though it is read with `GET`, since it is what stands on a person's screen and is told once,
  `node/machine:<name>` for a machine, `node/stream:events` and `node/health:root`; `node/door:tunnel` is the
  tunnel door's (`docs/llm-bridge.md`). A key that holds nothing, or
  that no unit owns, is `forbidden`; an account service that does not answer is `upstream-failed`.
- **A run or a file transfer under a key is judged for the person it is made for:** the unit must hold `editor` on
  `node/node:<name>`, and either the person holds it too, which the owner written there does, or the unit holds
  `act_for` on `node/user:<account>`. Who the account is to the node is then asked on `agency/node:<name>`, as of a
  caller with a token. The node's own `callers` list is not read for a key.
- **The owner of every listed node is written by the service** as `owner` on `node/node:<name>`: the account of a
  personal node, `system:root` for a machine of the platform. It is brought up to the list at start and each time
  the list moves, and an owner no longer the node's, or of a node removed while the service runs, is taken away.
  The calls carry the service's key. An owner the account service refuses to write is logged and keeps no other
  node from its own. A node an organisation unit holds has no owner written here; its owners are read on
  `agency/node:<name>` as above.

## Calls the node service makes

The node service names no other unit. It reaches the machines themselves, and the addresses its configuration
gives:

- **an ssh node** through OpenSSH, with the policy's options (`docs/nodes.md`);
- **a hub,** an outside program an agent attaches to, over its HTTP control address with the token read
  from the hub's token file for each request: `GET /status` for the agents attached and departed,
  `POST /exec?agent=<agent>` to run a command on an agent's machine, a run's among them, and
  `POST /upload?agent=<agent>` and `POST /download?agent=<agent>` to move one file's bytes on it, a file
  transfer's among them;
- **the model gateway,** the address `[gateway]` names, for a watching: `GET /v1/models/agent:screen-watcher`
  and `POST /v1/chat/completions` under the gateway's key (「Watchings」);
- **the account service,** for a run or a file transfer: a `POST /relations/subjects` of `owner` on the node's
  object, read first so a node nobody owns is refused, then a `POST /relations/checks` at the base address
  `[relations]` names, with its token and, where the data root holds `env/identity/node.token`, this service's key
  beside it in `Caller-Key`, of `{"checks": [{"subject": "user:<account>", "relation": "owner",
  "object": "agency/node:<node>"}, {…same with "relation": "member"…}]}` (`member` and `admin` on a node the platform owns), answered by a JSON object whose
  `allowed` holds each answer in the order asked (`docs/nodes.md`, 「Who reaches a node」). An account that is
  no decimal id names no user and holds nothing. The command's `node system` and `node users` verbs, and a
  node's removal through the command or `DELETE /nodes/{nodeName}`, speak to it too: `POST /relations/subjects`
  of `owner` or `member` on the node's object, answered by the `subjects` holding it, and `PUT /relations` and
  `DELETE /relations` of one `{subject, relation, object}`, each answered 204; a removal clears the tuples this
  service wrote and leaves agency's owners. The settle step alone also posts `POST /relations/subjects` of
  `{"relation": "admin", "object": "platform:root"}`, answered by the `subjects` holding it, to confirm account
  1 is the platform's administrator before the saved secrets move to it.

The hosted tool is no part of the service and makes calls of its own (`docs/tools.md`): the service's
`GET /nodes/{nodeName}/target`, a hub's `POST /exec?agent=<agent>`, and agency's
`GET /nodes/{nodeName}/access?agent=<holder>&role=<role>&checkout=<checkout>` for the caller's account, its
workplace root and the machine's owner, the account service's `POST /relations/subjects` of `owner` and
`POST /relations/check` of `owner` or `admin` for whether that account reaches the node, and
`GET /person-nodes` for the node a call names by its account. The node tools call the service's `GET /nodes`,
`GET /nodes/{nodeName}`, `POST /nodes`, `PATCH /nodes/{nodeName}` and `DELETE /nodes/{nodeName}` with its
token, the same access read, subjects read and relation check for every node a call names or lists, `editor` on
`node/list:nodes` for a registration,
the account service's `POST /relations/subjects` of `member` and `PUT /relations` and `DELETE /relations` for
the service-user entries,
and the job service's `POST /questions` and `GET /questions/{id}` with its replies for the approval of a
node's removal; a command run on a node asks no question. Both tools call under the agency unit's key, else the
token each callee is configured with (`docs/tools.md`, 「Who may run a command on which node」).

## The command

`bmo-node` followed by:

- `--config <file>`: the configuration every step but `nouns`, `mcp` and `watch-ready` needs. It may stand before or
  after the step's words, since `bmo` hands a noun's words on after the noun.
- `nouns`: prints the nouns the command carries for `bmo` to dispatch, one a line, each marked `home`
  after a tab since both act on the node list the service keeps. It is asked with no configuration and
  no standard input.
- `serve`: runs the migrations, then the routes, the check pass, the recorder and the machine look;
- `health`: asks the service the configuration names whether it is ready;
- `node` with the verbs of `docs/nodes.md`, 「Registering and changing a node」, against the same store;
  `node target <name>` prints the node's target as `GET /nodes/{nodeName}/target` answers it;
- `settle-settings [--dry-run]`: the configuration an earlier install wrote settled, and the administrators'
  saved secrets copied, before a deployment's flip (「Settings an earlier install wrote」);
- `drop-callers <name>…`: callers with a token of their own taken out of the configuration and the callers'
  folder (「Settings an earlier install wrote」);
- `hardware-setup [<node>…]`: the Windows sensor setup (`docs/hardware.md`, 「The Windows side」);
- `watch-ready [--model <name>] [--key-file <file>]`: the check made before watching is switched on, which needs
  no configuration. The model, `agent:screen-watcher` where none is named, is asked at the gateway about two drawn
  scenes of 20 screens each, one that changes at every screen and one whose surroundings keep moving, each screen
  sent once nothing of the one before waits to be asked about, under the key in the file, the gateway's own of the
  data root (`--config`'s, else `BMO_DATA_DIR`'s) where none is named. The medians of each scene's looks are printed
  under its name as the `figures` of 「Watchings」. It ends 1 where the whole look's median of either scene is over
  1,200 ms, or no look was made;
- `mcp`: the harness plugin's MCP server on standard input and output, calling the service at `--url`
  with the token `--token` or the `BMO_NODE_TOKEN` environment variable gives; with `--config <file>` and
  neither, the address and the token that configuration names.

### The nouns `bmo` serves

Each noun runs where the service stands, and against the store the configuration names rather than through
the service's routes. Where a route makes the same change, the table names it.

| Noun | Takes | Route making the same change |
|---|---|---|
| `node` | the verbs `list`, `show`, `add`, `set`, `remove`, `check`, `target`, `system add`, `system remove`, `users list`, `users add`, `users remove` and `hub list`, `hub add`, `hub remove`, with the arguments of `docs/nodes.md`, 「Registering and changing a node」 | `GET /nodes`, `POST /nodes`, `PATCH /nodes/{nodeName}`, `DELETE /nodes/{nodeName}`, `GET /nodes/{nodeName}/target`, `POST /hubs`, `DELETE /hubs/{hubId}` and `POST /node-checks`; the system owner and the service users are written at the account service, not through a route |
| `hardware-setup` | the monitored nodes to set up, or every monitored node; a node the monitor does not read named is refused | none: the Windows sensor setup runs over each node's own road |

Through `bmo`, the same commands are typed as `bmo node …` and `bmo hardware-setup …`.

## Versions

The version is the set's, read off the git tags when a build is made, as bmo-chat's `docs/conventions.md`,
「Versions」 states: the testbed hands it to the build as `BMO_VERSION`, and the health, the MCP server and
`bmo-node --version` answer it. The version fields of the Cargo manifests and the TypeScript client's
`package.json` are placeholders that never move. A version moves only at a release the platform's operator
declares, which tags the commit and makes none; a commit, a deployment or a change to this document moves no
version.
