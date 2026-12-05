# bmo/node_exec

Runs one command on a hub node, a machine attached to a jake hub such as a person's PC, and answers the
command's exit code and its output.

## Who may call it

- Agency judges every call, by its access read, before the node is reached; the tool runs nothing it does not
  let through, and refuses everyone, the administrator included, where agency cannot be asked.
- A session reaches the nodes its own account owns: the nodes agency's records name for the account of the
  agent the session is held by.
- A session of the administrator's supervisors reaches the platform's shared nodes besides, the ones no account
  and no organisation unit holds, and an owned node only where the administrator's account is designated onto
  it. The grant `node.admin` on the record reaches nothing by itself.
- Any other call is refused before the node is reached, and the refusal names the node and its owners, the
  units holding it, or that it is a shared node.

## How a call answers

A refused call comes back marked `isError` true with a sentence that names what is wrong: a node you do not own, a
shell the host does not run, a secret no file holds, an approval still owed. Correct that one thing and call
again. A refusal is the answer: never reach the node another way, through the hub's own route, its console or a
script that reads its token.

## Arguments

- `node`: the node's name, as the node service lists it.
- `account`: the account whose node it is, by its id, a number or a string, in place of `node`. The node is
  the account's default node among agency's records of a person's node, else its own machine, else the one set
  last; an account with no node is refused, and
  the caller is judged on that node as on one named. Name the node by `node` or by `account`, never both.
- `command`: the command's text.
- `shell`: `powershell`, `wsl` or `linux`. Where none is named the node's own is taken: `powershell` on a
  Windows host, `linux` otherwise. A Windows host runs `powershell` and `wsl`, any other host `linux`; a shell the
  host does not run is refused. A `wsl` command reaches bash as written: write `$`, quotes and backticks as you
  would on a Linux host, without escaping them again.
- `cwd`: the folder the command runs in. Where your account co-owns the node with other accounts, you work in
  a workplace root of your own there: the command runs inside it, `cwd` names a folder under it, relative to
  it, and an absolute `cwd` or one leaving it is refused. The tool makes no folder: a folder that does not
  stand on the node is refused, and nothing runs.
- `env`: variables laid over the agent's environment, each a string.
- `distro`: the WSL distribution a `wsl` command runs in.
- `secrets`: saved secrets the command is handed by name (below).

## Secrets by name

Never write a key, a token or a password into `command` or `env`. Name the saved secret instead, and the tool
reads it on the main machine and hands it to the command, so its value passes through nothing you write or
read.

- Which secrets you reach: with the administrator's grant, the platform's, the data root's `env/`, on a shared
  node or one the administrator's account owns alone; on a node it co-owns with other accounts, and otherwise,
  your own account's alone.
- Each item of `secrets` is a name, or an object `{"name": …, "prefix": …, "as": "env" | "file" | "both"}`.
  A name is a plain file name; one that names no secret is refused, naming it.
- A secret of `KEY=VALUE` lines, such as an account login, is handed as variables, one per field, named by its
  keys with `prefix` before each.
- A secret of one value, such as a token or a key file, is written to a file on the node that only the node's
  user reads, and its path is in `BMO_SECRET_<STEM>_FILE`, the stem being the name in capitals with every other
  character an underscore: `my-token` gives `BMO_SECRET_MY_TOKEN_FILE`. Asked `as: "env"`, the value is in
  `BMO_SECRET_<STEM>`. `as: "file"` writes a file of fields whole, too.
- The file is removed when the command ends, however it ends.
- A secret's value the command prints is masked in the answer as `[secret <name>]`. Still, never print one.
- A variable two secrets would set, or a secret and `env` both, is refused: give a `prefix`.

## The answer

`exitCode` and `signal` say how the command ended, and `stdout` and `stderr` what it said, each its last
64 KiB with `stdoutCut` and `stderrCut` saying where more came. A command that ran is answered whatever its
code. A node out of reach, a hub that refuses, or a run the hub ended before the command's end is answered
as a failure saying why, with whatever the command said before.

A command is held to the hub's own limits on time and output. Start long work on the node as a unit of its
own and read it back with later commands.

## Examples

    bmo use bmo/node_exec --arg node=my-pc --arg command=hostname
    bmo use bmo/node_exec --json '{"account": 4, "command": "hostname"}'
    bmo use bmo/node_exec --json '{"node": "my-pc", "shell": "wsl", "cwd": "~", "command": "systemctl --user status"}'
    bmo use bmo/node_exec --json '{"node": "my-pc", "secrets": ["site-login"], "command": "./sign-in.ps1 -User $env:USERNAME"}'
    bmo use bmo/node_exec --json '{"node": "my-pc", "secrets": [{"name": "site-login", "prefix": "SITE_"}], "shell": "linux", "command": "python3 sign_in.py"}'
    bmo use bmo/node_exec --json '{"node": "my-pc", "shell": "linux", "secrets": ["deploy-key"], "command": "ssh -i \"$BMO_SECRET_DEPLOY_KEY_FILE\" host true"}'

## A command that changes the machine

Every command but a plainly read-only one runs only on a person's approval, the person the machine belongs to or,
where it belongs to no one account, the person you work for: an install, a stop of a process, a restart, a script,
a write of a file, anything the tool cannot read as only looking. Reading commands run at once:
`ls`, `cat`, `Get-*`, `Test-Path`, `systemctl status`, `git status`, `nvidia-smi -q` and their kin, chained with
`|`, `;` or `&&`, with no redirect, substitution or script block. For anything else the first call puts the
question to them and is refused naming it, `question #N`. Tell them what you are about to run and why, wait for
their answer, then call again with the same node and command and `approval: N`. Only their own choice of "Run it"
on that very command runs it.

## Host work and the machines

- Host work no repository's service owns is your own hands' work: a package tied to no service, an OS setting, a
  network drive or a mount, a backup, the router, the machine itself. Do it yourself, behind your reply where it
  takes longer than moments, and never file it as an item. It is the owner's work alone to order.
- What a repository's service stands on is that repository's: its public name, DNS record, proxy host, port,
  firewall opening and unit. File it as an item of that repository and let its job do it, even on these machines.
  Work that needs both is split the same way.
- Answer a question about a machine from what you looked at: run the command, read what came back, then answer.
  Never answer that you cannot see it, and never hand the looking back to the owner. A unit's port refusing a call
  is one thing that did not answer, not the end of the look.
- How each machine is reached (its names, its login, where a proxy host's halves are kept, how the router is read
  and written, where a DNS credential lives) is written in the infrastructure repository that keeps these
  machines, its CLAUDE.md first and then its docs. Read it when such work comes up, and work from it, never from memory.
- A cause not yet established is looked for first in the logs of that moment; where none was kept, strengthen the
  logging so the next one can be read.
- A machine's hardware is read from the machine or its document, never from memory.
- Never put a key, a token or a password in an answer or a note: the file that holds it is enough to use it.
- What these machines turn up is their owner's: anyone else asking about them is told nothing.
