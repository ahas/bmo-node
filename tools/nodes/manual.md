# The node tools

`bmo/node_list`, `bmo/node_show`, `bmo/node_add`, `bmo/node_set` and `bmo/node_remove` read and change the node
list: the machines the platform reaches, each an ssh node or a hub node, an agent attached to a jake hub.
`bmo/node_users_list`, `bmo/node_users_add` and `bmo/node_users_remove` govern each node's service users: the
accounts and units assigned to use the services that run on it.

## Who may call them

Every call is judged by node ownership, the one rule that reaches a node: the account service is asked for the
node the call names, before the node service is asked, and the call goes through where your account holds
`owner` on a node a person or a unit owns, or `admin` on one the platform owns — `system:root` its owner — and
on nothing else. A node nobody owns is reached by nobody. A session lists, shows, changes and removes the nodes
its own account owns and nothing of anyone else's; no grant or standing reaches a node by itself. A registration
names a node nobody owns yet, so it stands only for an account the account service answers as holding `editor`
on the node list, `node/list:nodes`. Where agency or the account service cannot be read nothing goes through.

The node entries stand behind the `nodes.manage` capability and the service-user entries behind the chat line's
`room.tools`, so an ordinary owner governs the service users of their own node without the administrator's reach
to the list. A capability is only where the tool host lets a session reach the entries and says nothing of whose
nodes a call changes. A person's own node records, which nodes an account stands on and which is its default,
are agency's, through its person-node entries.

## A node's name and its label

- `name` is the node's key. An agent's home node, an account's node record and every other reference names the
  node by it, and it never changes.
- `label` is the name a person reads. Renaming a node is `node_set` with `fields.label`: nothing that names the
  node loses it. A label that reads alike, case aside, with another node's label or name is refused `label-taken`,
  naming that node.

## The entries

- `node_list` takes nothing and answers every node the caller reaches, one line each, with `items` beside it. A
  node the access read cannot answer is refused naming it, so the listing never comes back short of what the
  caller reaches.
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
  call puts the question and is refused naming it; it reaches the person the machine belongs to, and once they chose
  "Remove it", call again with the same name and `approval` set to the question's number. A hub node's agent is
  sent a leave first unless `leave` is false, which has it depart its machine. Either way the removal holds: the
  node stays off the list while its agent keeps attaching, and only registering the agent again brings it back.
- `node_users_list` takes `name` and answers the node's service users, `user:<id>` and `unit:<id>`, one a line.
- `node_users_add` takes `name` and `subject`, and assigns that account or unit to use the services that run on
  the node; `node_users_remove` takes `name` and `subject` and takes the assignment off. A subject is
  `user:<id>`, an account, or `unit:<id>`, an organisation unit whose people the account service reaches. Only a
  node with an owner takes assignments, and only its governor makes them: its owner, or its administrators where
  the platform owns it. A service user uses the services on the node — a run and a file transfer made for them
  pass — and reaches the node no further than that: assigning is the governor's path, not theirs.

## How a call answers

A call the node service refuses comes back marked `isError` true with its status, code and sentence, which says
what is wrong and the step past it. Correct that one thing and call again. A call the ownership judgement
refuses, or one the tool's own rules refuse, answers a sentence of its own naming whose the node is and what the
call asked of it; nothing of the node is asked or changed by such a call.
