# The hosted tools

## What it is

- **The node service provides three tools to the tool host,** each a folder under `tools/` with its `tool.toml`,
  the schemas its entries name, its manual and the Rust crate of its executable, a member of the workspace:
  - **`node-exec`,** whose one entry, **`bmo/node_exec`**, runs one command on a hub node through the node's
    hub and answers the command's exit code and output;
  - **`nodes`,** whose entries list, show, register, change and remove the nodes themselves, and list, assign
    and take off each node's service users (「The node tools」);
  - **`pc`,** whose one entry, **`bmo/pc`**, sees and works a person's PC over its ssh login or its Jake
    (「The PC tool」).
- **Each is declared in the tool host's manifest format,** protocol 1, a process per call: the host hands the
  executable the call and the session record on its standard input and reads one tool result on its standard
  output (bmo-pocket's `docs/api.md`, 「The call protocol」).
- **`node-exec` is placed and registered by this repository's deployment:** the release's executable is copied
  with the manifest, the schemas and the manual into the tool's `.placed/` folder before the flip, and registered
  as this service's own with `bmo pocket put … --placed --service bmo-node --allow room.tools --allow node.exec` once the
  service answers ready. Both steps stand in `testbed.toml`.
- **A session sees the entry where its record holds `room.tools`,** the chat line's capability, so a supervisor
  reaches it, **or `node.exec`,** which the worker line holds and which shows the entry in its bundle form, with
  every argument. It is called by `bmo use bmo/node_exec` where it is not shown by name. The entry declares no
  grant of the host's: whom it serves is decided per node by the tool itself (「Who may run a command on which node」).
- **The tool is a session's road; a unit that is not a session makes a run** (`docs/api.md`, 「Runs」) **and
  moves one file's bytes on the node's file-transfer routes** (`docs/api.md`, 「File transfer」). The tool and
  a run aim the hub's exec at the node's agent the same way and answer a command's end in the same shape,
  while each judges its own caller: the tool a session by its record, a run and a file transfer a caller by
  its own token, the node's `callers` and the node's owners, or by its unit's key and the relations
  (`docs/api.md`, 「Who may call」).
- **The harness plugin carries no such tool.** Its MCP server calls the service with the service's own token and
  knows no caller, so a command on a node is reached through the tool host alone, where the caller's record is
  known.

## A command that changes a machine

- **A command runs as soon as its caller reaches the node,** whatever it does to the machine: reaching the node
  (「Who may run a command on which node」) is the whole of the permission, and no person is asked again. A
  person's agent reaches that person's own machines alone, so what it runs there is that person's own asking.

## A call

- **The arguments:** the node, named either by `node`, its name, or by `account`, the account whose node it is,
  one of the two and never both; `command`, the command's text; and, as jake's console takes them for its exec,
  `shell`, `powershell`, `wsl` or `linux`, `cwd`, the folder it runs in, `env`, variables laid over the agent's
  environment, and `distro`, the WSL distribution a `wsl` command runs in. A call naming no shell runs the command
  in the shell the node's host takes a command in: `powershell` on a Windows host, `linux` otherwise
  (`docs/nodes.md`, 「What a row holds」). `secrets` names saved secrets the command is handed without their values
  passing through the call (「Secrets handed by name」).
- **A call that names the node by its account** has the node read first from agency's records of a person's node,
  `GET /person-nodes` (agency's `docs/person-nodes.md`, 「Which node is a person's」): of the records naming that
  account, the one marked `default`, the account's default node, else the one marked `own`, its own machine, else
  the one set last by its `setAt`; an account's id is compared as it is written out, so `4` and `"4"` name the
  same account. An account no record names is refused as one with no node, naming the account; where agency cannot
  be asked, or answers something that does not read, the call is refused saying so. A call naming both `node`
  and `account`, or neither, is refused saying the tool takes one of them. The node so read then stands for the
  rest of the call exactly as a node named by `node` does, and the answer's `node` names it.
- **The caller is checked next,** for the node named or read, before the node service or the hub is asked anything
  (「Who may run a command on which node」): naming a node by its account reaches no node the caller could not
  reach by its name.
- **A co-owner's command runs inside its own workplace root.** Where agency's access read answers a `root`, the
  node path of the workplace root of the caller's account, which agency names where that account's record names
  the node co-owned (agency's `docs/person-nodes.md`, 「Several accounts on one node」), the command starts in it:
  a call naming no `cwd` runs in the root, and a call's `cwd` names a folder under the root, relative to it,
  which the tool joins onto the root with `/`. A `cwd` that is absolute, that starts with `~` or a drive letter,
  or that holds a `..` part is refused, naming it and the root. Where the answer carries no root, the
  command runs in the call's `cwd` as it names it, or the agent's own folder where it names none.
- **The folder a command starts in within a root is looked for first,** by a command of its own on the node
  before the call's command, in the shell the call names: `test -d` in bash, `Test-Path` with `-PathType
  Container` in PowerShell. The tool makes no folder: where the folder does not stand, the call is refused
  naming it and the node, and nothing else runs; where the look cannot be had, the call is refused saying what
  the hub answered.
- **The node is read through the node service,** as `GET /nodes/{nodeName}/target` answers it, at the address the
  service's configuration under the data root, `env/node.toml`, names, under the agency unit's key, else that
  configuration's token. A node no row holds is
  refused naming it, and an ssh node is refused as one this tool does not reach: it is reached over its own login
  with its target's `sshArgs`.
- **A shell the node's host does not run is refused, naming the node and the shells it runs:** a Windows host,
  whose target's `shell` is `powershell`, runs `powershell` and `wsl` commands, and any other host `linux` ones.
  The agent would run any other in its host's own shell, so the answer would name a shell the command never ran
  in, and a folder such as `~` would be one its host cannot enter.
- **A `wsl` command reaches bash as written.** The agent enters WSL through `wsl.exe`, which hands its command
  line to the distribution's default shell before bash takes it, so that shell would expand every `$`, quote and
  backtick in the command once, with the shell's own variables still unset. The tool sends a `wsl` command
  base64-encoded inside a line holding no character any shell expands, which decodes it and hands it whole to
  bash on standard input, in one group bash reads to its end before it runs any of it, so a command that reads
  its standard input reads nothing.
- **The command goes to the hub's `POST /exec?agent=<agent>`,** the node's agent named, with the shell, the
  command, the folder, the variables and the distribution as the call gives them, the secrets it names laid in as
  「Secrets handed by name」 says. The hub's control token is read
  by the tool out of the hub's token file for that one request and goes nowhere else: not into the answer, a log
  line or anything the session's shell is handed.
- **The answer** is the command's `exitCode`, null where the hub reports none, `signal`, the signal that ended it,
  or null, and its `stdout` and `stderr` as text, with `node` and the `shell` it ran in, both as a person's
  reading and as structured content. Each stream keeps its last 64 KiB; `stdoutCut` and `stderrCut` say where
  more came. A command that ran and ended with any code is answered, not refused: its code says how it went. A
  secret's value the command printed is masked in it (「Secrets handed by name」).
- **A command is held to the hub's own ceilings** on its time and its output, and the tool adds none: a call
  waits for the hub's stream to end. Work longer than the hub's ceiling is started on the node as a unit of its
  own and read back by later commands.
- **What is told apart as the node out of reach,** answered as a failed call with why: the hub refusing the token,
  the agent not attached, the hub not answering, the token file unreadable, the hub ending the run before the
  command's end (the agent dropped, the hub stopped), and the hub's stream breaking off. Output that came before
  a break is said with it, and so is that the command's own end is not known.

## Who may run a command on which node

- **A node is reached by an account that owns it, and by nothing else — except the platform's own nodes, which
  are reached by their administrators.** Ownership is a relation tuple of the account service's relation store:
  `owner` on the object `agency/node:<node>`, which agency writes for the account a person's node is designated
  onto and for the organisation unit holding a node, whose members it reaches (agency's
  `docs/person-nodes.md`, 「An organisation's nodes」), and which this service's command writes as `system:root`
  for a node the platform keeps (`docs/nodes.md`, 「Who reaches a node」). The tool keeps no rule of its own: no
  grant, standing or kind of node reaches a node by itself. `owner` is held only where it is written, so the
  platform's administrator reaches a node a person owns only as an owner, as every account does; on a node the
  platform owns the administrator is judged by `admin` on the same object, which the account service answers
  for the platform's administrators.
- **A node nobody owns is reached by nobody:** where no `owner` stands on its object, every caller is refused,
  whatever it holds.
- **The caller's account is read from agency,** its access read `GET /nodes/{nodeName}/access` (agency's
  `docs/api.md`, 「person-nodes」), asked for every call before the node service or the hub is asked anything,
  with the caller named as its session record names it: `agent`, the record's holder, `holderName`, and `role`
  and `checkout`, the record's `labels` of those names, where the record holds them. The tool reads three fields
  of its answer: the caller's `account`, the caller's workplace root there, `root`, and the account the machine
  belongs to, `machineOwner`.
- **Then the account service is asked,** at the address and with the token the node service's `[relations]`
  names (`docs/api.md`, 「Configuration」): first `POST /relations/subjects` of `owner` and `agency/node:<node>`,
  which tells the ownerless node from the platform's own and from an owned one; then `POST /relations/check` of
  `user:<account>`, `admin` and the node's object for a platform's own node, `owner` for an owned one. The call
  goes through where the check answers `allowed` true, and on nothing else.
- **A caller that is not let through is refused before the node is reached,** with a reason naming the node, the
  caller's account and the object no relation of it stands on — `owner` for a node a person or a unit owns,
  `admin` for the platform's own — or saying the node has no owner at all; a session whose holder belongs to no
  account is refused as reaching no node, and the account service is not asked.
- **Agency is reached on its control port** with its control token, both read from the data root's
  `env/agency.env` (`AGENCY_CONTROL_PORT`, 3220 where it names none as agency's `docs/api.md` declares in 「The
  control port」, and `AGENCY_CONTROL_TOKEN` or the file `AGENCY_CONTROL_TOKEN_FILE` names), a variable the tool's
  own environment holds standing first; a file that cannot be read refuses the call, naming it. Where agency or the account service cannot
  be asked, or answers something that does not read, the call is refused saying so, naming the status and what
  the answer said, and nobody is let through: no reach is guessed.
- **The tools call under the agency unit's key.** A session of the tool host is a process of agency, so a tool
  presents the key in `env/identity/agency.token` of its data root, as `service:agency`: as the bearer to the node
  service, agency and the job service, and as `Caller-Key` beside the account service's token on the relation check.
  Each of those callees admits `service:agency` by its own `relations.toml`; where the data root holds no key file the
  tool presents the token each call names above, which the callees still take. Where the node service, agency or the
  job service refuses the key with 401 or 403 and that token is named, the same request goes once more under it and
  its answer stands; no request goes a third time, and neither credential is written to an answer or a log.
- **Where the data root stands** is the record's `BMO_DATA_DIR` variable, handed to the call's environment; a
  call whose environment names none is refused.

## Secrets handed by name

- **A call names saved secrets, never their values,** in `secrets`: each item a secret's name, or an object of
  `name`, and optionally `prefix` and `as`. The tool reads each named file on this machine and hands what it holds
  to the command as variables, as a file on the node, or both, so a value passes through neither the caller's
  text, the hub's record of the command, nor the answer.
- **A call reads its own account's secrets and no one else's:** the space `env/users/<account>/` under the data
  root, the account being the caller's as agency answers it (「Who may run a command on which node」), the same
  for every account, the administrator's included (bmo-web's `docs/accounts.md`, 「The secret store」). No call
  reads the data root's `env/` itself or another account's space. The secrets are read after the caller is judged and before the node
  service or the hub is asked, so a caller the node refuses learns nothing of which names stand.
- **The secrets saved into `env/` for account 1 before each account kept its own** are copied once, at a deploy,
  into its own space, the originals left where they stand (`docs/api.md`, 「Settings an earlier install wrote」).
- **A name is a plain file name:** no slash or backslash, no leading dot and no `.previous` ending; any other is
  refused naming it. A name its space holds no regular file under is refused naming it and the space, a link or a
  folder being no secret. A file over 16 KiB is refused, the most a variable carries on every node's shell once
  encoded, and so is a file that cannot be read. No refusal carries what a file holds.
- **What a file holds:** fields, where every line is a `KEY=VALUE` line whose key is a capital letter or an
  underscore followed by capitals, digits and underscores, no key twice, the shape the console writes a secret
  of several fields in; or else one value, the file's bytes. A field's value is the line after its first `=`,
  exactly as written: the console writes a value as typed, with no quoting, so no quoting or expansion is read
  into it.
- **How a secret is handed is its `as`:**
  - `env`: a file of fields hands each field as a variable named by its key, with `prefix` written before the key;
    a file of one value hands the value as `BMO_SECRET_<STEM>`, the stem being the name in capitals with every
    character other than a letter or a digit made an underscore, so `acme-portal` is `ACME_PORTAL`. A value
    that is not UTF-8 text is refused as a variable.
  - `file`: the file's bytes unchanged, written into a file on the node whose path the command finds in
    `BMO_SECRET_<STEM>_FILE`.
  - `both`: the two together.
  - Where `as` is left out, a file of fields is handed as `env` and a file of one value as `file`.
  - `prefix` is letters, digits and underscores, not opening on a digit.
- **A variable named twice,** by two secrets or by a secret and the call's `env`, is refused naming the variable.
- **A file on the node** is written by the command's own shell. The file's bytes travel base64-encoded in a
  variable `BMO_SECRET_BYTES_<n>`, and the command is wrapped in the shell's handing script, which names the
  variables and holds no value:
  - it makes a folder `bmo-secret-<id>`, its id random to the call, in the user's temporary folder (`$TMPDIR`, or
    `/tmp` where none is set, for `linux` and `wsl`; PowerShell's temporary path, the user's `%TEMP%` on Windows),
    readable by the user alone: made under a umask of 077 in bash, and on Windows given an access list of its own
    that holds the user alone and inherits nothing, since a user's temporary folder may grant others too, as a
    sandbox's install does. It writes each file there, once that access list stands, removes the variable that carried it, sets the path
    variable and runs the command.
  - In bash, for `linux` and `wsl`, the command runs in a subshell, so a trap it sets replaces none of the
    script's own, and on `wsl` the whole script is sent encoded as every `wsl` command is (「A call」). The folder is removed when the script exits, also on a hangup, an interrupt or a termination,
    the way the agent stops a command, and the script exits with the command's status by an `exit` of its own
    after the subshell, since bash runs a subshell that ends a script in the script's own process, dropping its
    traps.
  - In PowerShell the command runs in a `try` whose `finally` removes the folder, and the process ends with 1
    where the command's last statement failed, as PowerShell does for a command it is handed.
  - **After the command's end, however it ended, the tool sends a second command removing the folder,** since a
    kill skips the script's own removal: the agent's kill after its grace on Linux, and its forced tree kill on
    Windows on a cancel or at the hub's ceiling. Where that command does not end with code 0, the answer says the
    folder's removal could not be confirmed.
  - Every handing script first removes the user's `bmo-secret-*` folders more than a day old, so a folder left by
    a node lost in the middle of a command goes with the next call that hands a file there.
- **A value in the answer is masked:** every value handed of at least four characters, each field's value, each
  line of a file of one value, the file whole and its encoded form, is replaced in the output and in a failure's
  reason by `[secret <name>]`. A value shorter than that is not masked, a value the command prints in another
  encoding is not recognised, and a value cut at the head of a stream's last 64 KiB may leave its tail.
- **Where a value goes:** the tool's own process, the hub's exec request, whose record of a command keeps its
  text and not its variables, and the environment of the command's process on the node, and the file where one
  is asked for. No log line, refusal or answer of the tool carries one.

## The node tools

- **`tools/nodes`** declares `bmo/node_list`, `bmo/node_show`, `bmo/node_add`, `bmo/node_set` and
  `bmo/node_remove` to a session holding `nodes.manage`: the node list read and changed in the grammar every
  noun of the platform takes, as the command does (`docs/nodes.md`, 「Registering and changing a node」). It
  declares `bmo/node_users_list`, `bmo/node_users_add` and `bmo/node_users_remove` to a session holding
  `room.tools`: each node's service users, the people and units assigned to use the services that run on it
  (`docs/nodes.md`, 「Who reaches a node」).
- **Every call is judged by node ownership,** the one rule that reaches a node (「Who may run a command on
  which node」): the account service is asked for the node the call names, before the node service is asked, and
  the call goes through where the caller's account holds `owner` on an owned node, or `admin` on one the
  platform owns, and on nothing else — a node nobody owns is reached by nobody. A person lists, shows,
  changes and removes the nodes their own account owns and nothing of anyone else's. Where agency or the account
  service cannot be read nothing goes through.
  - **A call naming a node** (`node_show`, `node_set`, `node_remove`) is judged on that node, exactly as
    `node_exec` judges a command run on it.
  - **`node_list`** answers only the nodes the caller reaches, each of them judged by that check; a node the
    check cannot answer is refused naming it, and a listing is never answered short of what the caller reaches.
  - **`node_add`** is judged on the node list itself, since no owner stands on a node before it is listed: the
    caller's account must hold `editor` on the object `node/list:nodes`, as the account service answers it by its
    own relations: a relation written for the account, or one the account service derives, such as its
    superuser's.
- **The service-user entries are governed, not reached:** the same judgement opens them, so the owner of an
  owned node and the administrators of a system node assign and take off service users and nobody else does.
  They speak the account service directly, not the node service's routes: `node_users_list` reads the `member`
  subjects of the node's object by `POST /relations/subjects`, and `node_users_add` and `node_users_remove`
  write and remove one `member` tuple of `user:<id>` or `unit:<id>` by `PUT /relations` and
  `DELETE /relations`. The subject is checked for that shape before anything is written, the node is checked
  against the list, and a node nobody owns takes no assignment. A service user uses the services on the node
  through a run and a file transfer and reaches the node no more than that: these entries are the governors'
  path, not the members'.
- **The capability says which calls the tool host lets reach the tool, never whose nodes they change.**
  The tool host refuses a session whose record does not hold the capability the entry names before the tool
  runs: `nodes.manage` for the node entries, `room.tools` for the service-user entries, which is the chat
  line's own so that an ordinary owner governs their own node without the administrator's reach to the list. The
  tool refuses a record that does not hold the entry's capability, and one held by nobody, before any service is
  asked, each in its own words: a session held by nobody reaches no node, since every call is judged by the
  account its record names.
- **Each call is one route of the service's,** asked under the agency unit's key, else the service's token, read from its configuration,
  `env/node.toml` under the data root the record's `BMO_DATA_DIR` names: the listing `GET /nodes`, the show
  `GET /nodes/{nodeName}`, the add `POST /nodes` with an ssh node's login or a hub node's hub and agent, the change
  `PATCH /nodes/{nodeName}` with the named fields alone, and the removal `DELETE /nodes/{nodeName}`. Its answer is
  the route's; a refusal is a failed call carrying the route's status, `code` and `error`, which says the step past
  it. Renaming a node is changing its `label`; its `name` is the key every reference names it by, and a change
  naming it is refused before the service is asked. A node's callers are the command's alone and no field here.
- **A removal is confirmed:** the first call puts the question through the job service (`POST /questions` at the
  address agency's `env/agency.env` names, `BMO_JOB_URL`, under the agency unit's key, else its
  `BMO_JOB_TOKEN`), in the caller's
  name, addressed to a person and naming as `addresseeAccount` the account agency's access read answers as the
  node's `machineOwner`, the person the caller acts for where it names none; its words the node and what removing it takes away, its choices "Remove it" and "Keep it", its recommendation the second
  choice named word for word beside the one line saying why the tool would take it by itself, and refuses the call
  naming the question. A call naming that question as `approval` removes the node where the question asks of that
  very node and a person settled it choosing "Remove it"; any other answer, a question still open, or one asking
  of another node removes nothing, and the call is refused saying so. A hub node is removed
  with `leave` true unless the call says otherwise, which also has its agent depart its machine; the answer
  says whether the agent was sent a leave. Either way the removal holds: the removed agent stays off the list
  while it goes on attaching, until a hand registration brings it back (`docs/nodes.md`, 「What a node is」).
  Its entry is marked destructive.
- **It is placed and registered as `node-exec` is,** its own `.placed/` folder and its own `bmo pocket put …
  --placed --service bmo-node --allow nodes.manage --allow room.tools`, both in `testbed.toml`.

## The PC tool

- **`tools/pc`** declares `bmo/pc` to a session holding `room.tools` or `node.exec`, shown by name on the chat
  and worker lines. `tools/pc/manual.md` says how a caller uses it.
- **The caller is judged by node ownership,** as for a command (「Who may run a command on which node」), before
  the node or its hub is asked anything. A co-owner reaches the whole desktop: no workplace root narrows a
  screen.
- **The tool names the controller itself,** never from an argument. A supervisor is keyed by its own name and
  labelled as agency labels it. A job is keyed `item:<number>`, found as the one running job of the session's
  checkout, and labelled with the supervisor that ordered it and `Job#<number>`.
- **The owner of a PC is who the node service's record says,** the `owner` relation on the node: no sign-in of
  the desktop app is read, so a PC that never ran the app is judged the same way.
- **It takes one of two roads.** A hub node is asked over the hub's byte stream,
  `GET /connect?agent=&port=7575`, which the desktop app serves inside its own process and an installed Jake hands
  to the engine's relay. An ssh node is asked through the node service, `POST /nodes/{nodeName}/control`
  (`docs/api.md`), over the login the service keeps to it (「The login kept to an ssh node」). Either road also
  opens a call kept for many lines: the hub's stream stays open, and the service streams the PC's lines back from
  `POST /nodes/{nodeName}/control/live` and takes further ones under the call's number.
  An ssh node whose login answers in a POSIX shell is no Windows PC and is refused before ssh starts. An agent
  that offers no such port, one not attached, a login or a service call that sent nothing and a stream that ended
  after the request was sent are each answered apart.
- **The engine is laid by the tool** (「Laying the engine」), and a request whose action may have run is never sent
  again.
- **It is placed and registered as `node-exec` is,** its own `.placed/` folder and its own `bmo pocket put …
  --placed --service bmo-node --allow room.tools --allow node.exec`, both in `testbed.toml`.

### Watching the screen

**The standing watching** is the node service's (`docs/api.md`, 「Watchings」). A call that does not end in `done`
and is answered with a chosen window opens it, or says the PC is in use; a call with `done` closes it, however the
PC took the actions, and its answer carries the news not yet told under `news`. It finds what changed in the
pictures itself and asks the model about that (`docs/api.md`, 「Watchings」).

- **`bmo/pc_news`** hands the news of the caller's watchings, `{watching, text}`, each piece once; with `next` it
  answers at the next news. No line shows it by name: agency's hooks call it under the session's record. The tool
  names the controller as for `bmo/pc` and judges it on each node again before reading, and closes a watching whose
  node is no longer the caller's.
- **It has no longest length.** It ends:
  - at `done`, at the PC person's cut-off, at a locked screen and at a restart of the service;
  - after 30 minutes without a `bmo/pc` call, since a forgotten watching would keep taking a person's screen and
    holding a card of the model's;
  - after it woke its caller three times running with no use of the PC, for the same reason;
  - after three looks of the model that failed running, since it cannot tell what changed.

**A goal handed over,** `live: {goal}`, has the call's actions done as any other call's, and then, where the answer
is `ok` and a window is chosen, a second call is kept open over the same road, its first line a request of no
actions with `live: {width: 1280}`. The PC sends pictures of the monitor and the tool sends inputs chosen by a
model of this deployment, not by the caller's. The standing watching's looks are paused meanwhile and go on once
the call ends, however it ends.

- **The agent is the one of the feature `screen-watcher`,** asked at the model gateway as `agent:screen-watcher`
  under the gateway's key, `env/llm-gateway.key` of the data root; the gateway's address is the node
  configuration's `[gateway]`. Its provider, model and thinking are the agent's settings, and an administrator
  picks it in the console. Readiness is asked first (`GET /v1/models/agent:screen-watcher`): a refusal keeps the
  PC's kept call closed and its sentence, which names why and where to pick, stands among the `notes`. With no
  key nothing is watched. The pictures are kept in the tool's memory alone. `bmo-node watch-ready` times a model
  of the gateway on drawn screens (`docs/api.md`, 「The command」), and two measurements that are run by hand
  hold the agent to its work on drawn screens, `tests/pc/live.rs` for the goals and `tests/pc/news.rs` for the
  news.
- **A look** is one at a time, in one conversation: the orders' grammar, the goal and the windows stand first and
  never change, and each look adds the screen with the mouse, the window in front and what came of the last 6
  orders. One is made when the screen changes, an order ends or 3 seconds pass quietly, 0.4 seconds apart at least.
- **The answer is an order a line,** followed as each ends, places in thousandths of the picture.
- **No movement comes of an old picture.** An answer from a look begun more than 4 seconds before is late: it is
  dropped and a held button is let go. A stroke waiting for the one before it is dropped at the same age.
- **It ends** at `done` seen again by a later look, `done` not being taken while an order is under way or the button
  is down; at `stuck`; at 3 refusals of one kind running; at 3 late answers running; at 15 seconds with no answer
  in time; and whatever ends it on the PC. Two limits keep the caller's turn from being held for ever:
  - 8 orders that did not reach the goal hand it back, the caller seeing what the orders did not;
  - 20 looks running that order nothing do, whether or not an order is still unanswered, since waiting for a
    screen to change is the standing watching's work.
- **The answer** is the PC's last one, `did` and `opened` of the actions, `notes` saying why it ended and what was
  ordered last, and `took.live`. Where no first picture and first answer came, the actions' answer stands with the
  reason among its `notes`; the actions are never sent twice.

### The login kept to an ssh node

The tool is a process of one call, so the node service keeps the connection: one ssh login to each PC, which every
call after the first goes over.

- **The login forwards a socket of this machine to a loopback port on the PC,** where the script it runs listens
  (`crates/node-check/src/ssh_ask.ps1`). The first line sent is a token drawn for that login. The script then
  starts `BMO-Specter-Link.exe --serve` of the version `current.txt` names, which says `@@ready`, and carries the
  socket and the relay's standard streams both ways until either ends. With no such relay it says `@@absent`, which
  is answered `engine-absent`; a relay that ends without saying it serves is answered `engine-outdated`.
- **Requests are numbered lines,** `<number> <request>`, answered `<number> <answer>` in any order, so calls that
  arrive together share the login. A number sent alone stops its request, as it is once the caller stops waiting; a
  number answered alone has no answer. A call kept open sends further lines under its number, and each answered
  line that starts `{"live":` leaves the number open for more.
- **A request that was on its way is never sent again.** A connection found ended before a request is put on it is
  made anew; one that ends after answers that whether anything ran is not known.
- **The connection is let go** on an `engine-absent` or `engine-outdated` answer, so the next call starts the relay
  then laid, and after 30 minutes without a call, as long as an unused engine lasts.

### The wire

One request is one line of JSON and its answer another, on a hub's stream of its own or numbered on the login
kept to an ssh node. In a call kept open, lines go both ways before that answer; the PC's lines before it all
start `{"live":`, and dropping the call cuts it.

- **The request:** `version` 1, `controller` (`key`, `label`, `role`: `supervisor` or `worker`), `actions` as
  `tools/pc/input.json` shapes them, `waitMs`, and `wholeIfNoControls`, true where the call asks to find
  something: the PC then sends `whole` for a window that reports no controls, and `engine`, the version of the
  engine the tool wants, where a hub told one (the desktop app ignores it). An `approve` action goes as
  `check`, `message` (`<room>/<message id>`) and `agoMs`, how long ago the person said it (「The person's yes」).
  A place is `control`, an id of an earlier answer; `name`, with `role` where given, looked for when the action's
  turn comes; or `x` and `y`. One request does not use both `control` and `name`.
- **The answer:** `ok`, `code`, `message`, `did`, `opened` (`new` or `reused`, where the request opened
  something), `windows` (each row's `overlay` true for a window that lies over a whole monitor and is no
  program's ordinary one), `window`, `controls`, `whole`, `changes`, each `rect` (`[x, y, width, height]` in the
  window picture's pixels), `before` and `after`, `check` (`id`, `state`: `waiting`, `pressed` or `person`, and
  `rect`), `notes` (what did not go as asked though nothing was refused), `holders`, and `took`, the milliseconds
  by segment, to which the tool adds its own, each of its `actions` carrying `effect`, whether the window
  showed anything of the input, absent where it cannot tell or nothing was judged. Pictures are base64
  JPEG. `whole` is the window's picture, sent on a first look, on a full change, beside a `check` and where
  `wholeIfNoControls` asks for it.
- **Refusal codes:** `window-busy`, `cut`, `person-active` (the person took their held input back with Esc or
  its 10 seconds ran out, part of the action perhaps done; or they held a key or button down too long, their input
  could not be held, or `back` named the window they chose), `borrow-busy`, `covered`, `minimized`,
  `blocked-by-dialog`, `elevated`, `stale`, `locked`, `secure-desktop`, `notice-not-shown`,
  `unsupported-platform`, `human-check`, `no-effect` (an input was sent and the window showed nothing of it; the
  actions after it were still carried out); from a PC without the desktop app also `engine-absent`,
  `engine-outdated`, `signed-out`, `other-person` and `engine-not-started`.
- **`notice-not-shown`:** a program holds the screen or a window covers the notice of the borrowing or the
  watching. The PC's owner is asked to set that program to borderless window or window mode, and the request is
  sent again. Where the notice went out of sight during an action, part of it may have been done.
- **Real input:** a window that fills its monitor and reports no control and shows no web page, or does not read,
  takes the real mouse and keyboard from the first, the wheel included; in a live call a wheel over any window
  that fills its monitor is real. The number pad's keys (`numpad0` to `numpad9`, `multiply`, `add`, `subtract`,
  `decimal`, `divide`, `numpadenter`) always go from the real keyboard.

### Laying the engine

The engine a PC without the desktop app answers with is the program BMO Specter.

- **The build is a hub's:** `GET /control-engine` answers `version` and `files` (`name`, `size`, `sha256`), and
  `GET /control-engine/<name>` a file's bytes, under the hub's control token. A hub node's own hub is asked; for
  an ssh node the first listed hub that holds one. With none the request goes without `engine`, and a PC that
  then has no engine is answered with why none could be laid.
- **`engine-absent` and `engine-outdated` say that nothing was done.** The tool then lays the version and sends
  the same request once more.
- **An agent not yet updated looks for the relay under a former name** and answers `engine-absent` again. For a
  hub node the tool then copies the laid `BMO-Specter-Link.exe` to `BMO-PC-Control-Link.exe` and
  `bmo-control-relay.exe` beside it and sends the request a third time. The copies are no part of the version; the
  relay of an updated agent removes them.
- **On the PC the files stand in `%LOCALAPPDATA%\bmo\control\<version>\`,** and `current.txt` there names the
  version in use. They arrive in a `<version>.<random>.laying` folder, which takes the version's name and moves
  `current.txt` only once every file holds its size and SHA-256 (`tools/pc/src/lay.ps1`). A version already whole
  there is only pointed at, and other versions are dropped as far as Windows lets them be.
- **The bytes go over the connection,** read from the hub once and checked before any is sent: over the ssh
  login's forwarded socket, or uploaded through the node's hub. An agent inside the PC's WSL runs the script in
  `powershell` and takes the upload at the path `wslpath -u` names.
- **Laying has three minutes of its own,** beside what the call waits for.

### The person's yes

A check for a person ("are you a person") is pressed only on the yes of the PC's person (jake's
`docs/desktop.md`, 「Operating the PC」). One said in a room reaches the PC through `approve`: taken from a
supervisor alone, naming `check`, `room` and `message`. The tool reads that message from the receiver, at the
address `env/agency.env` names, and hands the action on only where the message is a person's, not an agent's,
under a sender the account service links to the account that reaches the PC. Anything it cannot read refuses
the call. The PC takes it only where the message was said after the check was shown and answered no check
before. Whether the words are a yes is the supervisor's to read.

### The pictures

- **No picture is part of the structured answer.** A caller whose session record's `reads` label names `image`
  is handed them as image pieces.
- **For every other caller the tool has them read** by the unit that fills `common/looks`, under the node
  service's key: the whole window where the app sent it and the cuts of each change, together in one `see` look.
- **A window with no controls is searched** where the call asks: the look answers a place in thousandths of the
  picture, which the tool turns into the picture's pixels and drops where it lies outside.
- **Every upload is deleted** however the look ends, and a look past its time is stopped. The vision unit keeps a
  look's question and answer: it has no route that removes a record. A reading that fails is noted and the rest
  of the answer stands.
