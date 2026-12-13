---
name: bmo-node
description: How the bmo-node tools list the machines the node service knows, say how each is reached, check whether it answers, read its load and past hardware figures, and run a command on a hub node with bmo/node_exec.
---

# bmo-node

The node service lists the machines reachable from here, checks once a minute whether each answers, and
reads every machine's hardware live, keeping a month of it. Its MCP server, `bmo-node`, has one tool for
each read below. A command on a hub node goes through the hosted tool `bmo/node_exec`.

## Finding a node

1. `node_nodes`: every node in the list's order. Each has `name`, `kind` (`ssh`, or `hub` for a person's PC
   attached through a jake hub), `address`, `ownership` (`shared`, or `personal` with its `account`),
   `monitored`, `role` and the last check's `state`. `up` is true when the last check found it connected
   within the last three minutes. A node whose `role` names services is reserved for them: leave it alone
   unless your work is one of them.
2. `node_node` with `{ "nodeName": "<name>" }` reads one node.
3. `node_check` with `{ "body": { "nodeNames": ["<name>"] } }` checks a node now instead of reading the last
   check. Pass an empty `nodeNames` to check every node.

## Running a command on a node

- An ssh node (`kind` `ssh`): call `node_target` with `{ "nodeName": "<name>" }` and log in with its
  `sshArgs` ahead of the command:

  ```
  ssh <sshArgs...> <command>
  ```

  `sshOptions` are the same options for `sftp` or `scp`, each after `-o`. `shell` is `posix`, or
  `powershell` for a Windows login.
- A hub node (`kind` `hub`): run the command with `bmo/node_exec` and in no other way. Read its arguments
  with `bmo use bmo/node_exec --describe`, then call it:

  ```
  bmo use bmo/node_exec --json '{"node": "<name>", "command": "<command>"}'
  ```

  Never read a hub's token, never call a hub's routes yourself, and never log in to a hub node by SSH. When
  `bmo/node_exec` refuses, never go around it. On another person's node the refusal is final. On the owner's own
  node, and for the administrator on the platform's own, it is a fault to mend: a worker asks its supervisor,
  and the supervisor mends the cause as the tool's manual says (「How a call answers」) and makes the same call
  again.

A target never holds a credential, only where one is kept. Never read a credential into the conversation.

## Before heavy work

`node_machine` with `{ "machineName": "<name>" }`: `local` for the service's own machine, a node's name for
a node.

- `hardware`: the latest reading, one group per part (`cpu`, `memory`, `gpus`, `storage`, `board`).
- `failure`: why the machine could not be read.
- `tracking`: false when the machine is not read at all.
- `standing` (for `local` only): the memory and CPU pressure, the load against the thread count, the free
  disk, and `alerts`, a memory pressure or a full disk now.

Decide from these figures whether to start the work; the service holds nothing back.

`node_machines` gives every machine at once, as last read, without reading any again. Only this machine
and the monitored nodes are machines.

## Past figures

`node_readings` with `{ "machineName": "<name>", "spanMs": 60000, "after": <epoch ms> }` pages past figures,
oldest first, each stretch a band of `min`, `max` and `mean`. A `spanMs` under a minute reads the last
fifteen minutes; whole minutes reach two days back; whole half hours, a month. While `more` is true, pass
the last item's `at` as `after` for the next page.

`node_memory` with `{ "machineName": "<name>", "after": <epoch ms> }` says who held the memory:
`MemAvailable`, `Shmem` and swap used, the largest processes with `rssMb`, `shmemMb` and `swapMb`, and the
largest units. It keeps a sample every five seconds for fifteen minutes and each minute's worst for seven
days. Read `units` as well as `processes`: shared memory no process maps is charged only to its unit.

## Refusals

A tool error's text is JSON with `status`, `code` and `error`, the service's English sentence. Match on
`code`:

| Code | What to do |
|---|---|
| `not-found` | No node or machine of that name. Read `node_nodes` again and use a listed name. |
| `incomplete` | The node's row lacks a field its connection type needs. It cannot be reached until the owner fixes the row; say so. |
| `bad-field` | A field names nothing listed or is out of range. Fix the field the sentence names and call again. |
| `bad-request` | The arguments are not the tool's shape. Fix what the sentence names and call again. |
| `unauthorized` | The server's token is wrong. Report the sentence; do not retry. |
| no `code` | The service could not be reached. Report the sentence; do not retry in a loop. |

`bmo/node_exec` lists its own refusals in its manual.
