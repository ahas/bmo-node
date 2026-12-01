# The node tools

`bmo/node_list`, `bmo/node_show`, `bmo/node_add`, `bmo/node_set` and `bmo/node_remove` read and change the node
list: the machines the platform reaches, each an ssh node or a hub node, an agent attached to a jake hub.

## Who may call them

Only the owner's supervisors. A session of anyone else is refused before the node service is asked; ask the owner
or your supervisor to make the change. A person's own node records, which nodes an account stands on and which is
its default, are agency's, through its person-node entries.

## A node's name and its label

- `name` is the node's key. An agent's home node, an account's node record and every other reference names the
  node by it, and it never changes.
- `label` is the name a person reads. Renaming a node is `node_set` with `fields.label`: nothing that names the
  node loses it. A label that reads alike, case aside, with another node's label or name is refused `label-taken`,
  naming that node.

## The entries

- `node_list` takes nothing and answers every node, one line each, with `items` beside it.
- `node_show` takes `name` and answers that node.
- `node_add` takes `name`, and `label` and `role` where wanted, with either an ssh node's `host` and `user`
  (`port`, `keyPath`, `shell` besides) or a hub node's `hubAddress` and `agentName`. A hub node is registered only
  for an agent attached to that hub now; an agent a node stands for already is refused naming that node, which
  you rename instead. A pass adds every attached agent no node stands for by itself, so registering by hand is
  for choosing the node's name. It is also the only way back for an agent whose node was removed: the removal
  keeps the agent out of the list, however often it attaches.
- `node_set` takes `name` and `fields`, the fields that change; null clears `role`, `account` and `keyPath`. A hub
  node takes `label`, `role`, `ownership` and `account` alone. `name` and `callers` are never fields: the name never
  changes, and the callers are the owner's command's alone.
- `node_remove` takes `name`, and `approval` on the second call. Removing a node cannot be undone, so the first
  call asks the owner and is refused naming the question; once he chose "Remove it", call again with the same name
  and `approval` set to the question's number. A hub node's agent is sent a leave first unless `leave` is
  false, which has it depart its machine. Either way the removal holds: the node stays off the list while its
  agent keeps attaching, and only registering the agent again brings it back.

## How a call answers

A refused call comes back marked `isError` true with the node service's status, code and sentence, which says
what is wrong and the step past it. Correct that one thing and call again.
