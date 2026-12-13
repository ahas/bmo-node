# Nodes

The machines reachable from here, listed in one place. Every other unit reads the list through this
service's API (`docs/api.md`); nothing else keeps a list of its own.

## What a node is

- **A node is one machine a person can reach from here, and every node is the same kind of thing.**
  What differs is its connection type, `kind`, a property of the node and nothing more:
  - **`ssh`**: a machine logged into over SSH, with an address, a port, an account and the place of the
    key the login offers;
  - **`hub`**: a machine running an agent of a jake hub, an outside program, reached through the hub the
    agent is attached to. One hub node is one agent.
- **This machine is a node too where its own card carries a service:** an ssh node on its own loopback,
  so a service's installer reaches its card the way it reaches any other machine's.
- **A hub is not a node.** It is the backend a hub node is reached through, a control address and the
  file its token is kept in, and it is never listed, counted or monitored as a machine.
- **The list and the hubs are two tables of node's store,** `nodes` and `hubs` (`docs/store.md`).
- **An agent joins the list by attaching to a hub.** Every pass asks each hub which agents are attached,
  and an agent no hub node stands for yet is added as one, last in the list, named after the agent and
  labelled with the agent's own name. A person may register an attached agent first under a name of their
  own choosing (「Registering and changing a node」), and the pass then finds the agent standing. A hub node
  whose agent its hub says has departed leaves the list on the next pass, since the machine is gone rather
  than down. One whose agent merely dropped stays as `disconnected` until it attaches again or a person
  removes it.
- **A hub node a person removed keeps its agent out of the list.** The removal records the name of the agent it
  stood for beside its hub, and while that record stands no pass adds the agent again, however often it
  attaches; the first pass that finds it attaching says so once. The record lifts only when the agent is
  registered again by hand (「Registering and changing a node」), which is the one way the node comes back.
- **A hub node follows its agent across a rename.** The hub names each attached agent's machine by its
  fingerprint, and the node keeps the last one it was told: an agent a node stands for by its name keeps that
  node whatever fingerprint it brings, as a build that reads the machine anew makes it bring another, and
  the node's `machine` becomes the new one. An agent no hub node stands for, attached to a
  hub on which a node whose agent is not attached now holds the same fingerprint and which is of the same
  kind as that node's agent, is that node's agent under a new name: the node takes the new agent name and
  keeps its own name, its label, its ownership, its role and its callers, so nothing that names the node
  loses it. A label that was still the old agent's name becomes the new one's.
- **A follow never crosses accounts.** An agent whose name says it is a person's (「A node's ownership」)
  follows only a node personal to that same account: a machine paired for another person, or a person's
  pairing on a machine of the platform, joins the list as a node of its own, so no account's runs and file
  transfers reach an agent another account's pairing stands up. An agent whose name says no account follows
  as above. A personal node found standing for an agent whose name says another account is put back on the
  agent its own name says, where that name is its account's, as the service starts, and the other agent then
  joins as a node of its own at the next pass.
- **The follow tells one machine's two agents apart.** A machine can run two agents of one hub at a time —
  an installed agent and a desktop app's built-in agent — and both name it with the same fingerprint. The
  hub reports each agent's version, and a built-in agent's starts with `desktop-`; the node keeps which of
  the two its agent is. A node follows only an agent of the kind it already stands for, so a built-in agent
  never takes the row of an installed agent that has only dropped off, nor an installed agent the row of a
  built-in one: the other agent of a machine joins the list as a node of its own.

## What a row holds

- `name`: the node's key, lowercase letters, digits and hyphens, at most 32 characters. Every reference
  names a node by it: an agent's home node, an account's node record, a role, a setting of another service.
  It never changes, so renaming a node is changing its label. A hub node added by a pass is named after its
  agent's name with every other character made a hyphen, with `-2`, `-3` added where the name is already
  taken or another node is shown by it; one registered by hand takes the name it is given.
- `label`: the name a person reads, a screen and a listing show, one line of at most 48 characters. No two
  nodes read alike: a label another node is shown by or that is another node's name, and a name another
  node is shown by, is refused `label-taken`, case aside, naming that node. A pass that adds a node whose
  agent's name reads alike with another node's label labels it by its own name instead. The label is for a
  person's eyes and never a reference: nothing finds a node by it.
- `kind`: `ssh` or `hub`.
- For an ssh node: `host`, `port` (22 when not given), `user`, `key_path`, the private key the login
  offers, and `shell`, the language the login answers a command in: `posix` when not given, or
  `powershell` for a Windows machine whose OpenSSH logs into Windows PowerShell (`docs/hardware.md`, 「A
  Windows machine」). A node with no key path offers whatever the account's own SSH configuration
  offers.
- For a hub node: `agent`, the agent's name exactly as the hub knows it, `hub_url`, the hub it is
  reached through, `machine`, the fingerprint of the machine the hub last said the agent runs on, or none
  where it said none, and `agent_kind`, whether the agent it stands for is a desktop app's built-in agent
  (`desktop`) or an installed one (`installed`), read off the version the hub reports on every pass; a hub
  reporting no version for an agent gives `installed` (「What a node is」). The token file is the hub's.
  Its `shell` is the language its agent's host runs a command in, read off the shells the hub says the
  agent offers (its capabilities `exec:<shell>`) on every pass:
  `powershell` for an agent that offers PowerShell and no Linux shell — a Windows host —, `posix` otherwise.
- A hub: `id`, its key, `url`, its control address, `token_file`, the environment file whose
  `JAKE_CONTROL_TOKEN` line holds the control token, and `label`, what a person reads, or none.
- **A credential is never in either table.** A row names where a key or a token is kept, never the key or
  the token; the token is read out of its file for the one request that needs it and goes nowhere else:
  not into a row, a log line, an event or an answer.
- `ownership`: `shared` or `personal`, and `account`, the account a personal node belongs to, or none
  (「A node's ownership」).
- `role`: the services the node is reserved for, joined by `+`, or none (「A node's role」).
- `callers`: the callers the node lets make a run or a file transfer on it, joined by `+`, or none
  (「A node's callers」).
- `position`: the order the list is shown in. A new node goes last.
- The last check: `state`, `detail` (one line saying what the check met), `checked_at`, and
  `connected_at`, the last moment the node was found connected, kept when a later check fails.

## A node's ownership

- **Every node is either shared or personal.** A `shared` node is a machine of the platform, run for everyone;
  a `personal` node is one person's own PC, and names the `account` it belongs to where that is known.
- **A personal node stays in the list and is reached as any node is:** it is checked, its target is handed
  out, and runs, file transfers and the hosted tool reach it as before. A personal node that is merely off is
  not told as a failure (「The states」).
- **Monitoring follows ownership, one way for every account.** The hardware monitor reads every shared
  node and every personal node whose row names the account it belongs to, and never a personal machine whose
  owner it does not know (`docs/hardware.md`, 「Which machines」); each node answers whether it is
  `monitored`. Whose machine a node is and who may reach it are still two readings: the account is what a
  screen shows, and reach is the node's owners, read afresh each time (「Who reaches a node」).
- **A hub node takes its ownership from its agent's name when it joins the list.** A person's machine is named
  by the invitation or the pairing that binds it to their account as `u<user>`, the account's id as a decimal
  number, or `u<user>-<tail>`; an agent whose name has that shape is `personal`, its account the number. Every
  other hub node, and every ssh node, is `shared`. The stores made before ownership existed are given the same
  reading of their hub nodes once.
- **The account is what a screen shows and filters by,** never who may reach the node: a run, a file
  transfer and every call of the hosted tools read the node's owners afresh each time (「Who reaches a node」,
  `docs/tools.md`, 「Who may run a command on which node」).
- **A PC several accounts were declared to share** (a binding the account service keeps as shared) is still a
  person's PC, and so `personal` here: `shared` means a machine of the platform, not one shared by people.
- **A person changes it with the command or a route:** `bmo-node node set <name> --ownership
  shared|personal [--account <id>|none]`, or `PATCH /nodes/{nodeName}` (`docs/api.md`). A node made `shared`
  loses its account, and a shared node takes none.

## A node's role

- **A node reserved for services carries those services alone.** Its `role` names the service, or several
  joined by `+`; a node with none is shared by whatever the services' own placements put there.
- **Each service names itself,** a word of lowercase letters, digits and hyphens, and nothing here keeps a
  list of them or reads any one of them: what a role means for a placement is the caller's.
- **The role is written by whatever places services on nodes,** through the registry's change, and read by
  every installer and placement that must refuse a node reserved for another service.

## A node's callers

- **A node lets a caller with a token of its own make a run or a file transfer on it only where its own `callers`
  name that caller** (`docs/api.md`, 「Runs」 and 「File transfer」). A node naming none takes no such run and moves
  no such file. A unit calling under its key is judged by relations instead (`docs/api.md`, 「Who may call」).
- **A caller is a name the configuration gives a token of its own** (`docs/api.md`, 「Configuration」),
  lowercase letters, digits and hyphens: a unit of the deployment that is not a session, such as a service
  driving a program on a person's PC. Nothing here keeps a list of them or reads any one of them.
- **A person's machine joins with the callers the configuration lets onto personal nodes.** A hub node that
  joins the list as `personal` (「A node's ownership」), which is a machine an invitation or a pairing bound to a
  person's account, is written with every caller whose table in the configuration says `personal_nodes`, so a
  service that drives a program on a person's own PC reaches each newly bound machine with no hand at work.
  The callers are written once, as the node joins: a node already listed keeps what it names, and a machine
  that rejoins after it departed joins again with the callers the configuration names then. Every other node
  joins naming none.
- **A caller that declares itself is offered to the personal nodes listed already.** A caller's own declaration
  in the callers' folder (`docs/api.md`, 「Configuration」) that says `personal_nodes` is added, at the first start
  that reads it, to every personal node the list holds, beside what each names; the store marks it offered, so it
  is added once and a node its owner takes it off keeps that. A caller only the configuration's own table names is
  never offered this way.
- **Past that, the owner writes it, with the command alone:** `bmo-node node set <name> --callers
  <caller>[+<caller>…]` sets the whole list, and `--callers none` clears it. No route writes it, so a caller
  holding the service's token cannot let itself onto a node; every route and event shows it.
- **A node's callers do not pass a run or a file transfer on their own:** the node must also be the person's
  own node it is made for (「Who reaches a node」).

## Who reaches a node

- **Reach is judged by organisation, user and ownership alone.** A node is reached by an account that owns
  it: an `owner` relation of `user:<account>` on the object `agency/node:<node>` in the account service's
  relation store, written for the account itself or for an organisation unit the account stands in. The service
  keeps no rule of its own; no grant, standing or kind of node reaches a node by itself, and the platform's
  administrator is judged as every account is.
- **A node the platform owns is reached by its administrators.** Where the account service answers `system:root`
  as the node's owner — written by `node system add` alone (「Registering and changing a node」) — the node is
  reached by an account the account service holds an `admin` on the same object, which it answers for the
  platform's administrators alone. No administrator holds an `owner` written for themselves: `owner` stays the
  recorded owners' relation, and on a node a person or a unit owns an administrator is judged as every account
  is and reaches nothing they do not own.
- **A node nobody owns is reached by nobody.** No `owner` stands on its object and the platform does not own
  it: no run, no file transfer, no command on it and no node tool call goes through, whoever asks.
- **A run and a file transfer are made for one person,** named by the account they are for, and pass where that
  account owns the node or stands among its service users, or, on a node the platform owns, is an administrator. Any other account is refused, naming the account,
  the node and the object no owner or member relation stands on.
- **A node's service users are the accounts and units assigned to use the services that run on it:** `member`
  tuples of `user:<id>` or `unit:<id>` on the node's object. `member` stands alone — it reaches no node by
  itself, carries nothing beside a run and a file transfer, and no owner holds it — so an assigned person uses
  the services and does not reach the node or read its permissions.
- **Who governs them: the node's owner, or its administrators where the platform owns it.** On a node a person
  or a unit owns, its owners assign service users and take them off, and no one else; on a system node the
  platform's administrators do. A node nobody owns takes none. The paths are the command and the hosted entries
  an owner's own session reaches (`docs/tools.md`, 「The node tools」).
- **A service that works on a node for a person asks first, and refuses without an answer.** Before it builds,
  feeds, asks or runs anything on a node for one person, a service asks the account service whether that person
  holds `owner` or `member` on `agency/node:<node>`; where it answers no, or does not answer, the service
  refuses. A unit that works through the node service's run and file-transfer routes is judged there by the
  same relations and asks no second time.
- **Whose node it is, is asked and not kept here.** The service reads the node's owners with `POST
  /relations/subjects` first and refuses a node with none, then posts `POST /relations/checks` of `owner` and
  `member` to the account service its configuration's `[relations]` names (`docs/api.md`, 「Calls the node
  service makes」) for each run and each file transfer, and holds nothing of what it answers.
- **The owners are written by agency:** for the account a person's node is designated onto, and for the unit
  holding an organisation's node (agency's `docs/person-nodes.md`). A person's PC is their node once agency's
  record binds their account to it, set by the service that binds an account to its machine, or by the owner
  with `bmo node person add <account> <node>`, and an account's default node among them is chosen with
  `bmo node person set <account> <node> --default true`.
- **The platform's own owner and the service users are written by this service:** `node system add|remove` and
  `node users add|remove` through the command, and the hosted service-user entries (`docs/tools.md`, 「The node
  tools」), each posting `PUT /relations` or `DELETE /relations`. A removal of the node takes the tuples this
  service wrote with it, refused whole where the account service cannot be reached; the owners agency wrote are
  agency's and stay, and the pass that drops a departed agent's node writes nothing.
- **Adding a node to the list** through the hosted tools is judged on the list itself, `editor` on the object
  `node/list:nodes`, since no owner stands on a node before it is listed (`docs/tools.md`, 「The node tools」).
- **A unit calling under a key is judged on the node's own object,** `node/node:<name>`, for the person the call is
  made for (`docs/api.md`, 「Who may call」); the service writes each node's owner there. That person is then judged
  as every caller's account is (「Who reaches a node」).
- **Where no account service is configured,** no node is anyone's and no run and no file transfer is let
  through.

## How a node's state is known

- **A check is made in one place, the `node-check` crate:** the service's pass, its check route and the
  command's check call it as a library, and each writes what it answers to the node's row.
  - Its binary takes its input as JSON on its standard input and answers JSON: `node-check hubs` asks
    every hub it is handed which agents are attached; `node-check nodes` checks every row it is handed,
    reading a hub node off the hub answers handed with it.
  - How OpenSSH is started for a node and how its end is read are the policy's `ssh.toml`, so the check,
    the hardware monitor and the target the service hands out log in the same way.
- **When a check runs:**
  - the service starts a pass when it starts and once a minute after, each checking every node at once,
    and writes each check to the node's row as it lands, so a slow check holds back no other node's;
  - a pass does not wait on the one before: a node or a hub whose check from an earlier pass is still out
    is left to that check, so one node is never checked twice at once and a later check never lands
    under an earlier one;
  - `POST /node-checks` and `bmo-node node check` make the same check at once.
  - Whatever moves the list is published as the node's own event, `node.created`, `node.changed` or
    `node.deleted` (`docs/api.md`, 「Events」); a check that moves nothing but its times publishes nothing.
- **An ssh node is checked by one login that runs nothing.** OpenSSH starts in batch mode, asking nobody
  for anything, with the node's key alone where it names one, a host key accepted the first time and held
  to after, and a keep-alive every fifteen seconds that ends a login whose machine stopped answering it
  three times running. The login is waited on until it ends; a connection that cannot be made ends when
  the network says so. What it met decides the state:
  - it logged in: `connected`;
  - the machine answered and refused the login: `auth`;
  - the host key is not the one held for that address: `hostkey`;
  - nothing answered, the connection was refused or broken, or the name did not resolve: `unreachable`;
  - anything else: `error`, with OpenSSH's own last line as the detail.
  - A key the row names that is not there is `error` without a login.
- **A hub node is checked by asking its hub,** once per hub for every node on it: `GET /status` on the
  control address with the token, whose `agents` list names every agent attached and whose `departed`
  list every agent uninstalled. The request waits for the hub's answer, and the connection's keep-alive
  tells a hub gone.
  - the node's agent is in the list: `connected`;
  - the hub names the agent departed: `disconnected`, said as uninstalled, until the next whole pass
    removes the node;
  - the agent is in neither list: `disconnected`;
  - the hub refuses the token: `auth`, for every node on it;
  - the hub does not answer, or the token file cannot be read: `unreachable` or `error`, for every node
    on it.
- **A whole pass adds the agents it finds — past those a removal record holds out — and removes the
  departed** before the rows are checked. A check of one node asks only what that node needs.
- A node never checked is `unknown`. A node removed while its check was out is not written back.

## The states

`connected`, `disconnected`, `auth`, `hostkey`, `unreachable`, `error` and `unknown`. The policy's
`node-states.toml` gives each its tone at a glance: `good` for `connected`, `unknown` for `unknown`, and
`bad` for every other. A personal node's PC is switched off as a matter of course, so its `disconnected` and
`unreachable` are `unknown` instead, as the policy's `personal_tone` gives them; its `auth`, `hostkey` and
`error` stay `bad`. Every state names both tones, `tone` and `personal_tone`. The service hands the state and its tone; a caller words them.

## A node's link

- **A node's `up` says whether it is reachable now,** from the node's own checks: true where its last
  check found it `connected` and was made within the link window, three minutes, which covers two passes.
  The window only says how fresh the reading is; it ends no check. A node never checked, or last checked
  longer ago, is not up.
- A tunnel another unit holds open to a node is that unit's own and is read on its side.

## This machine

- **Whether a node is this machine is decided here:** an ssh node whose host is a loopback address,
  `localhost`, this machine's host name or one of its own interface addresses. A hub node never is, since
  its hub's address says nothing of where its agent runs.
- A loopback address is taken at its word, so a node reached through a tunnel ending on this machine's
  loopback is registered by an address of its own instead.
- **A caller's run and file transfer on this machine are made here,** where its node's login is the user the
  service runs as, so a program the platform keeps on a person's node runs on this machine
  with no hub agent there and no network between (`docs/api.md`, 「Runs」 and 「File transfer」). Its callers
  and its owners are judged as any node's.

## Registering and changing a node

The command is `bmo-node --config <file> node`, served through `bmo` as `bmo node …`, and the registry
routes do the same (`docs/api.md`). Every noun of the command takes the same verbs, `list`, `show`, `add`,
`set` and `remove`, so what is learnt on one is used on the other.

- `node list` lists the nodes with their state and when each was last connected, a personal node marked
  so with its account, and the hubs after them; `node` alone does the same.
- `node show <name>` prints one node as the list prints it.
- `node add <name> --ssh <user@host> [--port <n>] [--key <path>] [--shell posix|powershell] [--label
  <label>] [--role <service>]` registers an ssh node, `shared` until it is set otherwise.
- `node add <name> --hub <control url> --agent <agent> [--label <label>] [--role <service>]` registers an
  agent attached to a listed hub as a hub node under the name given, its ownership and its callers read
  off the agent's name as a pass reads them (「A node's ownership」, 「A node's callers」), and its label the
  one given, else its name. The hub is asked first: an agent it does not list as attached is refused, saying
  to start the agent or to check its name, and a hub that cannot be asked is refused with what it met. An
  agent a node stands for already is refused naming that node, since it is renamed by its label. A hub that
  is not listed is refused, saying to list it with `node hub add`. A pass adds every attached agent no node
  stands for by itself, so registering by hand is for choosing the node's name — and for bringing back the node
  of an agent a person removed, which nothing else lifts (「What a node is」).
- `node set <name>` with any of `--label`, `--role`, `--callers`, `--ownership`, `--account`, `--ssh`,
  `--port`, `--key`, `--shell` changes those fields; `--key none` clears the key path, `--role none` the
  role, `--callers none` the callers and `--account none` the account. Renaming a node is `node set <name>
  --label <label>`: its name, which every reference names it by, stays. A hub node takes `--label`,
  `--role`, `--callers`, `--ownership` and `--account` alone. An account is the account's id as a decimal
  number, and is refused on a node left or made `shared` (「A node's ownership」). A changed address, port,
  login account, key or shell clears the last check, since it was a check of something else. `--callers` is
  this command's alone (「A node's callers」).
- `node remove <name> --confirm <name>` removes a node. Removing cannot be undone and leaves every reference
  to the node, an agent's home and an account's record among them, naming nothing, so it is a confirmed step:
  without `--confirm` repeating the node's name it is refused, saying what the removal takes away and how to
  confirm it. **The removal of a hub node holds whether or not its agent is still attached:** it records the
  agent's name beside its hub, and the pass lists no node for a recorded agent again until one is registered
  by hand (「What a node is」). `--leave` sends the agent a leave through its hub first — the hub's
  `POST /leave`, which has the agent uninstall itself and depart — and removes the node once the hub took it;
  a hub that refuses, as it does for an agent not attached, or cannot be reached, leaves the node listed and
  says why. Without a leave the node is removed alone and its agent goes on running on its machine, attached
  to its hub and unlisted. An ssh node takes no leave. `DELETE /nodes/{nodeName}` does the same through the
  service, with `leave=true` to send the leave first.
- `node system add <name>` writes the platform's own owner on a node — `system:root` as `owner` on the node's
  object at the account service — and `node system remove <name>` takes it back. A node a person or a unit
  already owns is refused naming its owners: only a node nobody owns becomes the platform's own, and only the
  platform's own is taken back. Taking it back takes the node's service users with it, so whoever its owner
  turns out to be assigns their own. Both, and the `node users` verbs, need the configuration's `[relations]`
  account service (「Who reaches a node」).
- `node users list <name>` prints the node's service users; `node users add <name> <user:<id>|unit:<id>>`
  assigns one and `node users remove <name> <user:<id>|unit:<id>>` takes one off. A subject is an account's id
  or an organisation unit's, and a node nobody owns takes none. An owner governs the service users of their own
  node through the hosted entries an owner session reaches, without the command (`docs/tools.md`, 「The node
  tools」); the command is the path on the machine the service stands on.
- `node hub list` lists the hubs; `node hub add <control url> --token-file <path> [--label <label>]` lists a
  hub; `node hub remove <control url> --confirm <control url>` removes it with every hub node reached
  through it, confirmed as a node's removal is.
- `node check [<name>]` checks every node, or one, now.
- `node target <name>` prints the one node's target as JSON, as `GET /nodes/{nodeName}/target` answers it,
  for a tool outside the service that reaches a node by its registered name: its connection type with the
  address, port, account, key path, shell, OpenSSH options and login arguments of an ssh node, or the agent,
  hub and token file of a hub node, and its role. A credential is never in it; a node missing a field its
  type needs is refused.
- A name already taken, a name the rule refuses, a label taken (「What a row holds」), a port outside 1 to
  65535, a field of the other connection type or a hub already listed is refused, and nothing is written.
  Every refusal says the step past it: the verb that lists what is there, the verb that does what was meant,
  or who may do it.
- A change made through a route publishes its event at once. The command writes the store itself, so it
  works whether or not the service runs, and anyone who can run it on the machine the service stands on may;
  the service's next pass, which holds the list to the one it last published, publishes it.
- A session reaches the same verbs through the hosted tool's node entries, which judge each call by node
  ownership (`docs/tools.md`, 「The node tools」).
- The list prints each node's state by its code and each moment in UTC.

## Reaching a node

- **The service reaches a node in four ways and no others:** the check's own login or hub status
  (「How a node's state is known」); the hardware monitor's road, which runs a script on the node and
  hands its output on as it comes (`docs/hardware.md`, 「Which machines」), over which the Windows sensor
  setup runs too; a run, the hub's exec aimed at the node's agent for a caller; and a file transfer, the
  hub's upload or download aimed at the same agent for the same caller (below).
- **A service kept on a node is built, fed and asked over the node's own login by the unit that keeps it,**
  with the node's target from `GET /nodes/{nodeName}/target` (`docs/api.md`), whose `sshArgs` open its
  batch login. Where such a unit moves one whole file's bytes to or from the node, it does so on the node
  service's file-transfer routes, which relay the hub's own transfer under exactly the judgement a run
  already gets and keep nothing of the file themselves (`docs/api.md`, 「File transfer」).
- **A unit that is not a session runs a command on a hub node through a run alone** (`docs/api.md`, 「Runs」)
  **and moves a file's bytes through a file transfer alone** (`docs/api.md`, 「File transfer」): as itself,
  with a token of its own on a node whose `callers` name it (「A node's callers」), or with its unit's key as the
  relations judge it, for a person who owns the node or stands among its service users (「Who reaches a node」). The
  hub's control token is read by the service for that one request and handed to no caller.
- **An agent runs a command on a hub node through the hosted tool `bmo/node_exec` alone** (`docs/tools.md`): the
  hub's exec aimed at the node's agent, with the hub's control token read by the tool and handed to no session,
  and only for a caller whose account owns the node. A hub's own exec checks
  no owner, since any holder of its control token runs a command on any agent attached to it, so the tool is the
  one road an agent is given to a hub node.
- **A node that cannot be reached is told apart from a script that failed:** a login that never happens, a
  hub that refuses or an agent that is gone is the node out of reach; a script that ran is its exit code.
