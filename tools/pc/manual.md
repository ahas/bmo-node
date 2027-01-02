# bmo/pc

See the screen of a person's Windows PC and work it with a virtual mouse and keyboard. The person keeps their own
mouse and keyboard, but for the moment an input or a goal handed over needs the real ones (「How text and clicks go
in」, 「A goal handed over」).

The PC is reached by its node: over its ssh login, or through the Jake attached as the node, the BMO desktop app's
or an installed one. Nothing has to be installed or started there: where the desktop app does not answer, the
tool lays BMO Specter, its control program, on the PC at the first call, which may take a few minutes, and
replaces it when a newer one is held.

## Work it as a person would

- **Use what the PC already has:** Windows' own features and the programs on it. Take a screenshot or a
  recording with its Snipping Tool and open files in File Explorer. Never write a script or install a program
  for what the screen can do, through `bmo/node_exec` or any other road.
- **Use a program's shortcuts,** such as ctrl+s or f2. Shortcuts of Windows itself are refused, the Windows
  key's and alt+tab among them: `open` the program, or pick its window with `window`.
- **The number pad's keys** are `numpad0` to `numpad9`, `multiply`, `add`, `subtract`, `decimal`, `divide` and
  `numpadenter`. They always go from the real keyboard; where the number pad's own key is not needed, `type`
  the character instead.
- **Scroll with `wheel`,** all the notches in one action, at most 100 an axis; never click a scroll arrow step by
  step.
- **Never ask the person to bring a window forward or to move one:** `front` brings it, `back` puts it away.
  A window brought up with `front` covers the person's until you give it up with `done`, so use it only where the
  window must be seen. `back` is refused on the window the person chose last.
- **The person's window comes back in front** after an `open` or a real input. That is expected: yours is viewed
  and worked from behind.
- **Send what follows on in one call.** The answer already carries the screen's state, and what changes after it
  comes to you by itself (「Screen news」), so no `view` follows it.
- **Leave the PC as you found it** and do not disturb what the person is doing. Go on in the windows and tabs
  already open, and leave those open, minimised again where they were. Close only what you opened for this
  task alone, with nothing unsaved in it, then give the window up with `done`.

## Calling it

Name the PC by `node` or by `account`, and give `actions`, done in order in one call. A place is a control's id
from an earlier answer (`control`), a control's name (`name`), or `x` and `y` in the pixels of the window's
picture.

| Kind | Takes | Does |
|---|---|---|
| `windows` | | lists the windows |
| `view` | | looks at the chosen window |
| `window` | `id` | chooses a window |
| `open` | `program` or `address` | reuses an open window or tab, opening one only where none is open |
| `move`, `click` | a place; `button`, `count` | the mouse |
| `wheel` | a place; `dx`, `dy` | scrolls |
| `drag` | `from`, `to` | drags |
| `stroke` | `points` | holds the main button along 2 to 200 places, as for drawing |
| `front`, `back` | `id` | brings a window to the front and chooses it, or sends it behind the others |
| `type` | `text` | enters text, Korean among it |
| `keys` | `keys` | presses a shortcut |
| `approve` | `check`, `room`, `message` | presses a check's box on the person's yes |
| `done` | | gives the window up and ends the watching |

```
bmo use bmo/pc --json '{"account": 4, "actions": [{"kind": "open", "address": "example.com"}]}'
```

Send every step you can foresee in one call, naming the controls that are not on the screen yet:

```
bmo use bmo/pc --json '{"account": 4, "actions": [{"kind": "open", "address": "example.com/signup"},
  {"kind": "click", "name": "Email"}, {"kind": "type", "text": "tester@example.com"},
  {"kind": "click", "name": "Next", "role": "Button"}, {"kind": "click", "name": "Name"},
  {"kind": "type", "text": "tester"}]}'
```

`name` is what a control is called in `controls`, or a field's label without what it holds; a text the window only
shows is matched where no control is. It is looked for in the chosen window when the action's turn comes, and
waited for up to `waitMs`, five seconds at most. Where several controls match, nothing is pressed: add `role`, or
use `control`. One call names its controls by `control` or by `name`, not both. A dialog listed as a window of its own is
chosen with `window` before its controls are named.

The answer already holds the screen after the actions, so no `view` is needed after a click.

`waitMs` is how long a window another controller holds is waited for at most.

`question` names something to find in a window whose controls Windows does not report: the answer's `found`
is its middle, as `x` and `y` to click. A window that reports controls is not searched: pick from `controls`.

## Screen news

Where the platform watches the screen, the watching begins with your first call that has a window chosen, and what
changes on the screen comes to you unasked, while you work. You do not turn it on or ask for the screen. Your
actions go out at once; nothing stops for the watching.

It comes under `Screen news:` with the answer of any tool call, can hold the end of your turn, or wake you later.
One piece names the PC and when the screen was last seen, then holds:

- `Now:` the state of the screen at that moment. The first news has this alone, and it is not a change.
- `Changes:` what changed since the news before, each with its time, the oldest first.

What to do on each:

- **A change that matters to the task:** act on it in your very next call. The news is your look at the screen.
- **Nothing to do yet, but more to watch:** once news has come, end your turn. The next change wakes you.
- **The PC work is finished:** send `done`.
- **The watching ended and the work has not:** your next call opens it again. It ends at `done`, after three
  wake-ups in a row or 30 minutes without a call, when the person cuts you off or the screen locks, and when the
  service restarts. Where the person cut you off or the screen is locked, tell them.
- **Never wait a set time, never wait for the screen to change, and never write a script that takes a picture,
  reads it, sleeps and repeats.** Never call `bmo/pc_news` yourself: news is told once.
- **Where no news ever comes,** the screen is not watched: work from what each answer holds, and send `view` where
  the next step needs a fresh look.

## A goal handed over

Add `live: {"goal": …}` to have a model of the platform work the screen toward `goal` while you wait for one
answer. It sees the screen about once a second where its cards are free, and moves the mouse and keyboard.
`actions` are done first, as always, and choose the window.

- **Use it** for drawing, for dragging and for a run of inputs where each follows what the screen then shows.
  **Do not use it** to read a screen, for one or two clicks, or where you can name the controls: the actions alone
  are quicker and surer.
- **Say the whole goal in English**, with what tells it is done, and the places or names it needs: the model knows
  nothing else of your task.
- **It gives the goal back** when it is reached, when it cannot be, after 8 orders that did not reach it, or after
  20 looks running that ordered nothing. Waiting for something to happen is not its work: the screen news does that.
- **The person goes on using the PC,** under a notice that the screen is watched. Their mouse and keyboard are
  held only while an order moves the real ones or a stroke holds its button. Esc during such a hold ends it; after
  10 seconds of one hold the button is let go and the goal goes on.
- **The watched window stays in front** until it ends, and the person's own comes back then.
- **The model sees the whole monitor** of the chosen window, other windows on it among them. Nothing of it is
  stored. Do not watch over something the person would not show.
- **Slow looks cannot steer a hand.** An answer from a picture more than 4 seconds old moves nothing and lets a held
  button go. Three such answers running, or 15 seconds with no answer in time, end it: `notes` says so, and you go
  on with the actions alone. `took.live.lookMs` says how long a look took.
- **It can be wrong.** `notes` says why it ended (`done`, `stuck: …`, a refusal, a limit) and what was ordered
  last; `took.live` counts it. Look at the answer's picture before saying the goal is reached.
- Where this platform names no watching model, or the PC's program is an older one, the actions are done and
  `notes` says the screen was not watched.

```
bmo use bmo/pc --json '{"account": 4, "actions": [{"kind": "open", "program": "mspaint.exe"}],
  "live": {"goal": "Draw one circle about 300 pixels wide in the middle of the white canvas with the brush."}}'
```

## The answer

- `ok`, `code` and `message`: whether it was done, and why it was refused. `did` counts the actions carried out.
  A PC that cannot be worked says why: `signed-out` (nobody is signed in), `locked`, `other-person` (the screen
  is another Windows account's than the connection's) or `engine-not-started`. Tell the person; asking again
  changes nothing until they act.
- `no-effect`: an input was sent and the window showed nothing of it, `message` naming its place among the
  actions; the actions after it were carried out all the same, and `did` counts them. Read the screen before doing
  it again: a key such as ctrl+c changes nothing to be seen. `took.actions` marks each judged input `effect`
  true or false. A wheel is answered so where the place is already at its end or nothing there scrolls from behind.
- `person-active`: `message` says why. Where the person took their input back with Esc, or the 10 seconds ran out,
  part of the action may have been done: look at the screen before doing it again. Where they held a key or button
  down for 5 seconds, their input could not be held, or `back` named the window they chose, the action was not
  made.
- `opened`: after an `open`, whether a window was started (`new`) or one already open was used (`reused`).
- `windows`, `window`, `controls`, `holders`: the screen's state after the actions. A window marked `overlay`
  lies over a whole monitor, as a capture tool's choice of region does: choose it and drag or click on it by point.
  Once it has gone, the window worked before it is chosen again.
- `check`: the window shows an "are you a person" check (「A check for a person」).
- `news`: on a call with `done`, what changed on the screen and was not told before the watching ended.
- `changes`: the places that changed, each `rect` as `[x, y, width, height]`.
- A caller whose model reads pictures is handed the cuts before and after each change, and the whole window on
  a first look or a full change. Call the entry directly to have them: `bmo use` prints no picture.
- A caller that reads no picture is told in `seen` what changed. The pictures are read by the platform's vision
  unit and deleted after; its chain may reach a hosted model when the platform's own cannot answer. The
  unit keeps the question and the answer of each reading.
- `took`: milliseconds by segment, the PC's (`actions`, `windows`, `controls`, `settle`, `pictures`) and the
  tool's (`before` asking the PC, `pc` until it answered, `sight` reading pictures).
- `notes`: what of the reading did not go as asked. The actions stand whether or not the screen was read.

A call that ends without an answer says whether anything may have run. Look at the screen before doing it again.

## How text and clicks go in

In a browser behind other windows, text is first set into the empty field you clicked through Windows' UI
Automation; `keys` with Enter is often dropped there, so click the page's submit button instead.

Input goes in from behind. Where the window takes it no other way, or it showed nothing and sending it twice is
safe, as for a click or drag on a canvas that takes no mouse from behind, the tool uses the real mouse or keyboard;
no action asks for it. A window that moves all over cannot be judged, and a note says so.

A window that fills its monitor, as a full-screen game does, and reports no control and shows no web page (or does
not read) takes the real mouse and keyboard from the first, the wheel included.

Text and shortcuts borrowed for a full-screen window, or for one that reports no control and shows no web page, go
in as real key presses, about 10 characters a second, which a game that reads the keyboard itself takes. The tool
parts long text by itself, handing the person's input back between parts; send at most 600 characters in one call,
since the call gives the PC 120 seconds beyond its `waitMs`. A refusal part way says how much went in. A character
the keyboard layout has no key for, such as Hangul, goes as a Unicode packet, which a game reading keys alone
does not get.

- **The person's input is held for that one action,** under a notice, and Esc gives it back at once. The window
  comes to the front and the person's own comes back after the action. A point of a window where a press or drag
  from behind showed nothing and the real mouse then worked takes the real mouse from the first from then on.
- **A menu or popup the action opened** is left up to 30 seconds, or until the person presses or types, so choose
  from it at once.
- **A hold lasts 10 seconds at most:** send a long `stroke`, or long text in a live call, in parts.
- **A wheel takes the real mouse only over a window that fills its monitor:** in an action, one as above; in a
  live call, any such window.
- **`notice-not-shown`:** a program holds the screen or a window covers the notice, so the person cannot be told
  of the borrowing or the watching. Ask the PC's owner to set that program to borderless window or window mode,
  then send again. Where `message` says part of the action may have been done, look at the screen first.

## A check for a person

On a web page's "are you a person" box the tool brings the window forward, moves your cursor onto the box,
presses nothing and answers `check` with the picture. Until it is answered every input into that window is
refused with `human-check`.

- `waiting`: tell the PC's person, showing the picture. They press 누르기 on the PC's panel, or say yes in the
  room. For a yes said in the room, a supervisor sends `approve` with the check's id and that message's room and
  id. The tool takes it only where the message is that person's own and was sent after the check was shown; one
  message answers one check, and one yes is one press.
- `pressed`: what the page then shows comes as screen news; where no news comes, `view` it.
- `person`: a picture puzzle, or a box that stands again after its press. Hand it to the person as it stands.

The tool cannot tell whether a message's words are a yes: send `approve` only where the person said to press
that box. Nothing solves a puzzle, disguises the input or browser, or retries past a refusal. A check the window
does not report as a control, or in words the app does not know, is not recognised: never press one yourself.

## What the tool cannot enforce, so you do

- **Ask the person before anything that pays, sends, posts or deletes,** unless they already asked for exactly
  that.
- **Remote debugging is the person's own switch.** It reaches the pages they are signed in to. Do not turn it
  on, and never start a second browser or another profile to get round it being off.
- **A refusal is the answer.** A window another controller holds is waited for; a controller the person cut off
  stays cut until they let it back. Do not reach the screen by another road.
