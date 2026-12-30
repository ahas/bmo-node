---
name: bmo-tools-pc
bundle: worker
description: "Use whenever you see or work a person's PC with bmo/pc: the form the screen's news comes in while the PC is in use, and how to act on each, without waits or screenshot loops."
version: 1.0.1
---

# Working a person's PC

Where the platform watches the screen, the watching begins with your first `bmo/pc` call that has a window chosen, and what changes on the screen comes to you unasked, while you work. You do not turn the watching on or ask for the screen. Your actions go out at once; nothing has to stop for the watching.

## The forms the news takes

It comes under `Screen news:` with the answer of any tool call, not only a PC call. It can also hold the end of your turn, or wake you later as the answer of a waiting `bmo/pc_news` call, the same words in its `text`.

One piece of news names the PC, says when the screen was last seen and how many seconds ago, and then holds:

- `Now:` the state of the screen at that moment. The first news has this alone, and it is not a change.
- `Changes:` what changed since the news before, each with its time, the oldest first. `(older changes left out)` means only the newest fitted.

Once news has come, no further news means nothing new was seen: the same thing is never told twice. News that says the watching ended, or `watching` false in a waiting call's answer, means nothing more will come.

## What to do on each

- **A change that matters to the task:** act on it in your very next call. The news is your look at the screen, so no `view` comes first.
- **Nothing to do yet, but more to watch:** once news has come and the watching has not ended, end your turn. The next change wakes you.
- **Your turn is held with news that needs nothing:** end it again.
- **The PC work is finished:** send `done`. It gives the window up and ends the watching.
- **The watching ended and the work has not:** it also ends after three wake-ups in a row, or 30 minutes, without a `bmo/pc` call. Your next call opens it again; where you only need to go on watching, send `view`. Where the PC's person cut you off or the screen is locked, tell them and do not go round it.

## Keeping up with the screen

- **Never wait a set time before acting, and never wait for the screen to change,** with a limit or without one. News keeps coming by itself, so act the moment it shows what you were after.
- **Never write a script that takes a picture, reads it, sleeps and repeats.**
- **Never call `bmo/pc_news` yourself.** News is told once, so a call of your own takes it from where it would have reached you.
- **Work the PC in your own session.** A subagent is told no news.
- **Where no news ever comes,** the screen is not watched and nothing will wake you. Work from the screen each `bmo/pc` answer holds, and send `view` where the next step needs a fresh look, still without sleeping or polling. Where the task can only go on after a change you will not be told of, say so to the person instead of ending in silence.
