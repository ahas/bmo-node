# The hosted tool

## What it is

- **The node service provides two tools to the tool host,** each a folder under `tools/` with its `tool.toml`,
  the schemas its entries name, its manual and the Rust crate of its executable, a member of the workspace:
  - **`node-exec`,** whose one entry, **`bmo/node_exec`**, runs one command on a hub node through the node's
    jake hub and answers the command's exit code and output;
  - **`nodes`,** whose entries list, show, register, change and remove the nodes themselves (「The node
    tools」).
- **It is declared in the tool host's manifest format,** protocol 1, a process per call: the host hands the
  executable the call and the session record on its standard input and reads one tool result on its standard
  output (bmo-pocket's `docs/api.md`, 「The call protocol」).
- **It is placed and registered by this repository's deployment:** the release's executable is copied with the
  manifest, the schemas and the manual into the tool's `.placed/` folder before the flip, and registered as this
  service's own with `bmo pocket put … --placed --service bmo-node --allow room.tools` once the service answers
  ready. Both steps stand in `testbed.toml`.
- **A session sees the entry where its record holds `room.tools`,** the chat line's capability, so a supervisor
  reaches it, by `bmo use bmo/node_exec` where it is not shown by name. The entry declares no grant of the host's:
  whom it serves is decided per node by the tool itself (「Who may run a command on which node」).
- **The tool is a session's road; a unit that is not a session makes a run** (`docs/api.md`, 「Runs」) **and
  moves one file's bytes on the node's file-transfer routes** (`docs/api.md`, 「File transfer」). The tool and
  a run aim the hub's exec at the node's agent the same way and answer a command's end in the same shape,
  while each judges its own caller: the tool a session by its record, a run and a file transfer a caller by
  its own token, the node's `callers` and the node's owners.
- **The harness plugin carries no such tool.** Its MCP server calls the service with the service's own token and
  knows no caller, so a command on a node is reached through the tool host alone, where the caller's record is
  known.

## A command that changes a machine

- **Every command but a plainly read-only one runs only once the person the machine belongs to approved it,**
  on a person's PC and an operations machine alike: an install, a stop of a process or a service, a restart or a shutdown, a script, a
  write of a file, and anything else the tool cannot read as only looking. The tool runs PowerShell, cmd and bash
  alike, and no library reads one line the same way in all of them, so it reads cautiously for itself and holds
  what it cannot read as plainly read-only:
  - a line holding a character that opens a redirect, a substitution, a script block, a call or a background run
    in one of those shells (`>`, `<`, a backtick, a parenthesis, a brace, a lone `&`) is held whole, whatever its
    quoting;
  - the rest is split into commands at `|`, `;`, `&&`, `||` and line ends, and every one of them must be a
    reading form: a program that only reads whatever it is given (`ls`, `cat`, `head`, `tail`, `grep`, `ps`,
    `df`, `uname`, `tasklist` and their kin), one that only reads short of a named option that writes or runs
    (`find` short of `-delete` or `-exec`, `sort` short of `-o`, `journalctl` short of a vacuum or a rotation,
    `ip` short of `add`, `del` or `set`, `rg` short of `--pre`), one whose verb is a reading one
    (`systemctl status`, `git log`, `docker ps`), one whose every option is a reading one (`wsl -l -v`,
    `nvidia-smi -q`, `hostname` and `env` bare), or a PowerShell reading verb (`Get-`, `Test-`, `Select-`,
    `Format-`, `ConvertTo-`) and the cmdlets that only filter or print what was read.
- **The list of reading forms is an allow list:** a command off it is held, never let through, and a reading
  command it lacks is added to it.
- **Who answers is the person the machine belongs to.** The question goes in the caller's name, addressed to a
  person, and names as `addresseeAccount` the account agency's access read answers as the node's
  `machineOwner` (「Who may run a command on which node」), so a caller designated onto another account's
  machine has that machine's owner answer, never its own chain. Where the read names no such account (a shared
  node, or one owned together with no owner marked), the question names none and goes to the person the
  caller acts for.
- **The first call asks.** It puts the question through the job service (`POST /questions` at the
  address and with the token agency's `env/agency.env` names, `BMO_JOB_URL` and `BMO_JOB_TOKEN`), asked in the
  caller's name, its words the node and the command, its choices "Run it" and "Do not run it", its recommendation
  one of the two named word for word beside the one line saying why the tool would take it by itself; and it
  refuses the call naming the question. Where the caller is a job working at its item — its record's labels name a
  run on the worker line standing at a checkout — the command is a step of the work the owner, the person the work
  is for, let run, so the recommendation is to run it; for every other caller, changing a machine is nobody's
  approved work yet, so the recommendation is to run nothing.
- **A call naming that question as `approval` runs the command** where the question asks of that very node and
  command and stands answered by a person's settling reply choosing "Run it" — or, for a step of a job's own item,
  by the recommendation to run it settling the question as the asked person's time ran out, that settle standing on
  the owner's word that let the item run. A question still open, one settled by a supervisor, one settled on a
  recommendation to run nothing, one settled so for a caller that works at no item, one answered otherwise, and one
  asking of another command each approve nothing, and the call is refused saying so.
- **Where the job service cannot be asked,** the command is refused saying why: it never runs unasked.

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
  administrator's call and an owner's run in the call's `cwd` as it names it, or the agent's own folder where it
  names none.
- **The folder a command starts in within a root is looked for first,** by a command of its own on the node
  before the call's command, in the shell the call names: `test -d` in bash, `Test-Path` with `-PathType
  Container` in PowerShell. The tool makes no folder: where the folder does not stand, the call is refused
  naming it and the node, and nothing else runs; where the look cannot be had, the call is refused saying what
  the hub answered.
- **The node is read through the node service,** as `GET /nodes/{nodeName}/target` answers it, at the address and
  with the token of the service's configuration under the data root, `env/node.toml`. A node no row holds is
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

- **One rule reaches a node for every caller, the owner included:** a caller reaches the nodes its account
  owns, and the administrator's supervisors the platform's shared nodes besides. Nothing else reaches a node,
  the super-administrator included: a node another company or person owns is never reached by default (agency's
  `docs/person-nodes.md`, 「Shared nodes and owned nodes」 and 「Who reaches a node」). Agency, the issuer of the
  session records, judges it; each hosted tool asks for every call, whether it runs a command on a node or
  changes the node list (「The node tools」), and does nothing agency does not let through.
- **The judgement is agency's access read,** `GET /nodes/{nodeName}/access` (agency's `docs/api.md`,
  「person-nodes」), asked for every call before the node service or the hub is asked anything, with the caller
  named as its session record names it: `agent`, the record's holder, `holderName`, and `role` and `checkout`,
  the record's `labels` of those names, where the record holds them. Its answer names the node's `owners`,
  whether it is `shared`, the `units` holding it, the caller's `account`, whether the caller holds the
  administrator's grant, `administrator`, whether it reaches the node, `reaches`, the caller's workplace root
  there, `root`, and the account the machine belongs to, `machineOwner`.
- **A call is let through where `reaches` is true, and on nothing else.** Agency answers `reaches` true where the
  caller's account is among the node's owners, and where the caller holds the administrator's grant and the node
  is shared or that account is among its owners. **The grant stands on an account.** Every supervisor is filed
  under an account or an organisation unit, and agency answers `administrator` true only of a supervisor of the
  administrator's own account, whose account the answer's `account` names. How it is let through decides whose
  secrets it reads (「Secrets handed by name」):
  - **as the administrator,** where `administrator` is true and the node is shared or the caller's account is its
    one owner, so no other account's programs run there;
  - **as the owner of that account,** where `administrator` is true and the node is owned by it together with
    other accounts, whose programs run on it as the same user; where the answer names no account on such a node,
    or names one that is not among the owners, the call is refused saying so;
  - **as the owner,** the account the answer names, where `administrator` is false.
- **The administrator's grant on the record reaches nothing by itself.** The record's `grants` may hold
  `node.admin`; the tool does not read it, and a caller holding it is judged by the access read as every other
  caller is. An owned node takes the administrator only where the administrator's account is designated onto it.
- **A caller the read does not let through is refused before the node is reached,** with a reason naming the
  node's owners, or the units holding it where no account is designated onto it, or that it is a shared node,
  which only the administrator's grant reaches; naming the caller's account or that it belongs to none, and
  whether it holds the grant; and, for an owned node, that the administrator holds nothing on it unless its
  account is designated onto it.
- **Agency is reached on its control port** with its control token, both read from the data root's
  `env/agency.env` (`AGENCY_CONTROL_PORT`, and `AGENCY_CONTROL_TOKEN` or the file `AGENCY_CONTROL_TOKEN_FILE`
  names), a variable the tool's own environment holds standing first. Where agency cannot be asked, or answers
  something that does not read as the access read's answer, the call is refused saying so, naming the status and
  what agency's answer said, and nobody is let through, the administrator included: no reach is guessed.
- **Where the data root stands** is the record's `BMO_DATA_DIR` variable, handed to the call's environment; a
  call whose environment names none is refused.

## Secrets handed by name

- **A call names saved secrets, never their values,** in `secrets`: each item a secret's name, or an object of
  `name`, and optionally `prefix` and `as`. The tool reads each named file on this machine and hands what it holds
  to the command as variables, as a file on the node, or both, so a value passes through neither the caller's
  text, the hub's record of the command, nor the answer.
- **Whose secrets a call reads follows how its caller was let through** (「Who may run a command on which
  node」): the administrator reads the platform's space, the data root's `env/`, which reaches only a shared node
  or a node the administrator's account owns alone, and a caller let through as the node's owner, the
  administrator on a node its account co-owns with others among them, reads its own account's space,
  `env/users/<account>/`, and never the platform's (bmo-web's
  `docs/accounts.md`, 「The secret store」). The secrets are read after the caller is judged and before the node
  service or the hub is asked, so a caller the node refuses learns nothing of which names stand.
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
  noun of the platform takes, as the command does (`docs/nodes.md`, 「Registering and changing a node」).
- **Every call is judged by node ownership,** the one rule that reaches a node (「Who may run a command on
  which node」), the owner included: agency's access read is asked for the node the call names, before the node
  service is asked, and the call goes through where it answers `reaches` true and on nothing else. A person
  lists, shows, changes and removes the nodes their own account owns and nothing of anyone else's; the
  administrator's grant reaches the platform's shared nodes besides, and no owned node whose account is not
  designated onto it. Where agency cannot be read nothing goes through, the grant included.
  - **A call naming a node** (`node_show`, `node_set`, `node_remove`) is judged on that node, exactly as
    `node_exec` judges a command run on it.
  - **`node_list`** answers only the nodes the caller reaches, each of them judged by that read; a node the
    read cannot answer is refused naming it, and a listing is never answered short of what the caller reaches.
  - **`node_add`** is judged on the name the new node would take. No record names a name the list does not
    keep, so agency answers it as a node nobody owns and only a caller holding the administrator's grant is let
    through: registering a new machine stays the platform's act.
- **The capability says which calls the tool host lets reach the tool, never whose nodes they change.**
  `nodes.manage` is one of the capabilities that operate the platform, which agency writes into the record of a
  supervisor of no account or of the administrator's account alone (agency's `docs/person-nodes.md`, 「Who
  reaches a node」), so the tool host refuses a session without it before the tool runs. The tool refuses a
  record that does not hold it, and one held by nobody, before the service is asked, each in its own words: a
  session held by nobody reaches no node, since every call is judged by the account its record names.
- **Each call is one route of the service's,** asked with the service's token read from its configuration,
  `env/node.toml` under the data root the record's `BMO_DATA_DIR` names: the listing `GET /nodes`, the show
  `GET /nodes/{nodeName}`, the add `POST /nodes` with an ssh node's login or a hub node's hub and agent, the change
  `PATCH /nodes/{nodeName}` with the named fields alone, and the removal `DELETE /nodes/{nodeName}`. Its answer is
  the route's; a refusal is a failed call carrying the route's status, `code` and `error`, which says the step past
  it. Renaming a node is changing its `label`; its `name` is the key every reference names it by, and a change
  naming it is refused before the service is asked. A node's callers are the command's alone and no field here.
- **A removal is confirmed,** as a command that changes a machine is (「A command that changes a
  machine」): the first call puts the question through the job service, in the caller's name, put to the account the machine belongs to as
  that command's is, its words
  the node and what removing it takes away, its choices "Remove it" and "Keep it", its recommendation the second
  choice named word for word beside the one line saying why the tool would take it by itself, and refuses the call
  naming the question. A call naming that question as `approval` removes the node where the question asks of that
  very node and a person settled it choosing "Remove it"; any other answer, a question still open, or one asking
  of another node removes nothing, and the call is refused saying so. A hub node is removed
  with `leave` true unless the call says otherwise, which also has its agent depart its machine; the answer
  says whether the agent was sent a leave. Either way the removal holds: the removed agent stays off the list
  while it goes on attaching, until a hand registration brings it back (`docs/nodes.md`, 「What a node is」).
  Its entry is marked destructive.
- **It is placed and registered as `node-exec` is,** its own `.placed/` folder and its own `bmo pocket put …
  --placed --service bmo-node --allow nodes.manage`, both in `testbed.toml`.

