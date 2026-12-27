# bmo/node_exec

Runs one command on a hub node, a machine attached to a hub such as a person's PC, and answers the
command's exit code and its output.

A PC's screen, mouse and keyboard are `bmo/pc`'s, never a script run here.

## Who may call it

- A session reaches the nodes its own account owns, and nothing else: agency names the account of the agent the
  session is held by, and the account service answers whether that account holds `owner` on the node, written
  for the account itself or for an organisation unit it stands in. No grant or standing reaches a node by
  itself, the administrator's included.
- A node the platform owns — `system:root` its owner — is reached by the platform's administrators, whom the
  account service answers holding `admin` on it; no other account reaches it, and no administrator holds an
  `owner` written for themselves. A node nobody owns is reached by nobody.
- Any other call is refused before the node is reached, and the refusal names the node, the account and the
  relation it lacks, or that the node has no owner. Where agency or the account service cannot be asked,
  everyone is refused.

## How a call answers

A refused call comes back marked `isError` true with a sentence that names what is wrong: a node you do not own, a
shell the host does not run, a secret no file holds. Correct that one thing and call again. A refusal is the
answer: never reach the node another way, through the hub's own route, its console or a script that reads its
token.

That bars another road, not mending the cause. On another person's node a refusal is final. On the owner's own
node, one agency's person-node records (`agency/person_node_list`) name the `own` node of the owner's account,
and for the administrator on the platform's own, it is a fault: the supervisor reads why, mends it with the
system's own commands and makes the same call again. Where the mending command refuses, that is final too.

- `holds no owner relation` or `has no owner`, where the records name the node account N's `own`: call
  `agency/person_node_set` for account N and the node with `own` true. Still refused, the relation agency wrote
  is gone from the account service: read the record's marks with `agency/person_node_show`, take it away with
  `agency/person_node_remove` and add it back with `agency/person_node_add` and the same marks. Where the
  records do not name it so, the refusal is final.
- `belongs to no account`: an agent of the owner's lacks its owner account in agency's record of it. Set it there.
- `the account service cannot be asked`, or agency not answering: bring that service back with its own commands.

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

- Which secrets you reach: your own account's alone, on every node, whoever you are.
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

A command runs as soon as you reach the node, whatever it changes: an install, a stop of a process, a restart, a
script, a write of a file. The person you work for asking it is the whole of the permission, so never ask them to
approve it again and never wait for an approval.

## A person's own PC

The owner's own PC is a machine of its own, never the node your own work is done on. Its files, and their OneDrive,
which syncs into a folder on that PC, stand there and nowhere your shell reads. They are reached through this tool
alone, named by `account`, the owner's account id, and only once that PC is linked to the platform as their node.

Asked about a file on their PC or their OneDrive, look before you answer:

    bmo use bmo/node_exec --json '{"account": <owner's account id>, "command": "hostname"}'

Go by what it says.

- **It says the account has no node:** their PC is not linked. Tell them how to link it: in the BMO console, open
  the settings, then the devices page, press the desktop app button, and follow that page's steps to install the BMO
  desktop app on the PC and connect it, naming each as the console shows it in their language, or offer the install
  command below. Where the page says no app can be downloaded yet, offer the install command alone. Once it is
  linked, look again.
- **It fails to reach the node or its hub:** the PC is linked but not connected now. Ask them to turn it on and start
  the BMO desktop app, then look again.
- **It answers:** find and read the file there with reading commands (`Get-ChildItem`, `Get-Content` and their kin),
  and answer from what you read. Never ask them to upload a file you can reach this way.

Asked for the command that installs a Jake node on their PC, call `bmo use bmo/node_install_command` and hand them
its two lines exactly as it answers them: one for Linux or WSL, one for Windows PowerShell. Run on the PC, the line
installs Jake and adds the PC to their own account as a node, with nothing to type, look up or link; each answer is a
fresh line, open for a day until its PC attaches. The tool acts for your session's owner account, so give its lines
only to the person it belongs to. Where it refuses, say why in their language.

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
