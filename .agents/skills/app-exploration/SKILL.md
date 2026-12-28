---
name: app-exploration
description: How to look for faults in the Clausters applications from the user's point of view, without a person at the screen — exploratory testing by AI agents that use a headless application through its window (pictures, pointer, keyboard) with a musician's task and the manual, a second agent that tries to disprove each report, and random walks of editing held against rules that are always true (undo gives back what was opened, a window looks as its file reopened does), with the scripts that open the sessions, play the steps and shorten a failing walk. Consult when asked to explore, bug-hunt or test an application, the host or an editor as a user would, before a release's by-hand pass, after a change that crosses several views, and when a fault found by hand needs to be reproduced and cut to its shortest steps. Checking one change you just made is clausters-gui's check by script; writing the test a fault ends in is audio-testing or the suite of the layer at fault.
---

# Finding what a user would find

A scripted test asserts what its author thought of. What a user finds is the rest: a second window that disagrees, a dialog that does not fit, a verb that does nothing and says so nowhere. This is the procedure that finds those with nobody at the screen. Three parts, each covering what the others cannot:

| Part | Finds | Misses |
|---|---|---|
| **Explorers**: agents that use the window for a musician's task | wrong results, misleading words, dead ends, disagreement with the manual | what needs many repetitions, timing, sound |
| **Verifiers**: other agents that try to disprove each report | the explorer's own mistakes, the rule behind an odd behavior, the cause | faults nobody reported |
| **Walks**: random editing held against invariants, no model at run time | lost edits, a window that parts from its document, undo that does not undo | anything no invariant states |

An explorer alone is not enough. A model that drives a window confuses its own misses with the program's faults and works around a fault without noticing it; about one report in five does not survive a verifier. **Report only what was reproduced from a fresh session by somebody who did not find it.**

The explorers and verifiers are subagents, which spend the reader's plan: start them when the reader asked for an exploration, and say how many. The walks spend none.

## Before starting

```sh
.agents/skills/app-exploration/setup.sh            # the build of the working tree, as "host"
.agents/skills/app-exploration/up.sh try notes     # a session: name, scene
.agents/skills/app-exploration/do.sh try "drag 500 354 500 270" "key z ctrl" stop
```

`setup.sh` builds the host and the client's library into build folders of its own, a small multitrack to work on, and a stand-in for the sound card (`pace.c`: a null card on a real clock, with an input). Everything is under the git-ignored `target/explore/`. A session has its own home, its own copy of the material and its own ports, runs `--headless` and **opens no window on the reader's screen**: keep it so.

**Sessions left open take the machine down.** Each holds about half a gigabyte, most of it graphics memory that no process list shows, so agents that open a session per check and stop none exhaust the memory and the reader's desktop goes with it. `up.sh` refuses a fifth session, or any with less than 8 GB free; tell every agent to stop one before starting the next, and run two agents at a time. The walks start their hosts without `up.sh`: count them in.

- **Look at a session yourself first.** If the material is wrong, the waveforms are missing or the window is not the one the reader sees, every explorer reports that and nothing else.
- **Name the build.** A session takes any host in `target/explore/bin/`, and `setup.sh NAME` leaves this tree's there under that name. For another commit's, build it in a worktree with the cargo line of `setup.sh` and copy it in beside. Which build a fault is in is then a fact, not a guess. Never replace a host that sessions are running on.
- **The editor as a page is the scene `page`** (`up.sh NAME page`): a browser with no window over the page `crates/clausters-editor/page/build.sh` left, with a microphone that hears a pluck a second, moved by the browser's own pointer, wheel and keys, and with files dropped on it from the desktop (`page.mjs`). It opens as the editor does, with no document.
- **A scene is a function in `scenes.py`**: what is open when the session starts. Add one per situation worth exploring (one document in two windows, a script's own editor, a format, a long take). A scene that opens a document in a way no user could makes false findings.

## The explorers

Give each one `explorer.md` to read, then its session's name, scene, build, the chapter of the manual, and **a task**. Brief them as in this shape:

> Read `.agents/skills/app-exploration/explorer.md` first and follow it exactly. Your session name: ex-tune. SCENE: notes. HOST: host. Manual chapters: `notes.md` and `score.md`. Two windows are open over one tune: a piano roll and a written page. Your job as a musician: finish this short tune. On the roll, move notes, change their lengths, draw new ones, delete one. On the page, turn note entry on and write the notes that are missing. After every edit in one window, look at the other. Then undo to the start and redo.

- **A task and not a list of features.** "Write eight bars from nothing" crosses the features in the order a person does, which is where the faults between two of them are. Say what to do and never what is suspected: a hint makes the finding worthless as a measure and narrows what is looked at.
- **One task per explorer**, each on a different part of the program, three or four at a time. Different tasks find different faults; the same task given twice finds mostly the same ones, and is worth it only to see whether a fix holds.
- **What makes a task find things**: two windows on one document; editing the same thing by its two routes (the pointer and the menu, the roll and the page); undoing everything and going on; closing and reopening; the smallest window; the first use of a thing, before any default is set; an empty document.
- **The rule that matters most is to write the expectation before opening the picture.** Without it a model describes the picture and finds it reasonable.
- **They read the manual and nothing else.** One that reads the source starts explaining the program instead of using it.

## The verifiers

Give each `verifier.md`, its sessions' prefix, the scene, the build, and the explorer's findings with their steps, numbered. Leave out how sure the explorer was. One verifier takes one explorer's list. It answers a verdict per finding, the shortest steps, the cause with its file and line, and the test that would have caught it.

Read the verdicts critically too. "Works as written" may cite a rule that is itself the fault, and "confirmed" may rest on what the verifier would prefer. Where the rule and the finding disagree and no document settles it, it is a **decision for the reader**: write it as a question with what each answer leads to, and do not count it as a fault.

## The walks

```sh
E=.agents/skills/app-exploration; PY=target/explore/venv/bin/python
$PY $E/walk.py walk-1 1 60                                      # session, seed, steps
$PY $E/shrink.py target/explore/walk-1/steps.json picture       # the rule that failed
```

A walk takes random gestures, keys and verbs on the multitrack from a seed, and checks the invariants its docstring lists. Run seeds two or three at a time (each has a host and an engine), and count how many edits a walk really made: a walk whose presses miss passes everything.

- **An invariant compares two things that are made by different routes.** The document against itself passes while the window shows something else. The strongest one compares the edited window with a new window over the file it would save. It compares the tracks and not their headers, which hold what is the view's: a header that stopped answering is an explorer's to find.
- **A failure is first a fault of the rule.** What is a view's (a scroll, a selection, a row's height, a meter that decays) differs legitimately: put it in a known state before comparing (`plain` in `walk.py`), and never widen the tolerance to make a failure pass.
- **Shorten before reading.** `shrink.py` replays the walk without runs of its steps until every one left is needed. Two or three steps name the fault by themselves.
- **Another application** needs what `walk.py` has for the multitrack: how its document is read as data, how it is put in a plain state, and the verbs that leave the window (`AVOID`). Take them out as parameters rather than copying the script.

## Knowing whether it works

Before trusting a run that found little, **calibrate it**: build a commit from before faults already fixed, give an explorer the task it would get anyway, and count which it finds. Whoever writes that task must not aim it at them. A run that misses what the reader found by hand needs other tasks, not more agents.

## What happens to a finding

1. **Write it down the day it is confirmed**, where `AGENTS.md` says what is unresolved goes, with its steps, its cause and the test it lacks. A report left in a conversation or in `target/explore/` is lost.
2. **Say for each whether it is a programming error or a design error.** Several findings with one cause are one fault, and the cause is what is fixed.
3. **Order them by what they do to a user**: loses work, wrong result, blocks a task, misleads, cosmetic.
4. **The fix goes into the owner of the rule, with a test in the lowest layer that shows it** ([[gui-apps]], [[gui-widgets]]). The session's steps are how the fix is checked in the running application, and they are not the test.
5. **Repeat the exploration's steps on the new build**, and the walks after the last fix: a fix can bring in a fault of its own.

## What this does not see

- **What repaints**, on the desktop. A capture draws the whole window, so stale pixels left by a partial redraw never show in one. In the scene `page` the picture is what the browser shows, and they do.
- **The wheel**, which the scripted pointer has not, but in the scene `page`.
- **Long work**, on the desktop. A step waits for the work it started, so its progress panel is in no picture and an `Escape` arrives when it is over. A capture asked of the host outside `do.sh` shows the panel. In the scene `page` a step comes back at once, so the panel is seen and can be cancelled.
- **Sound, tempo and feel.** The card is a stand-in, and its clock is close to real time and no more. Judge no tempo and no smoothness by it. Its input gives a pluck a second on input 1 and the first output, as it is heard, on input 2, so a recording has something to show and what was recorded from the output can be measured against where it was played. The MIDI keyboard is the step `play` (`aplaymidi` into the host's own port, so notes, velocities, controllers, bends and pressures on any channel, at the machine's time and not the card's).
- **A window a plugin draws for itself**: a session has no display, so it opens in none.
- **The real window**: focus, scaling, the desktop's own dialogs, another platform, a page in a browser.

Say these in the report, with the tasks nobody was given, so that what was not looked at is not read as found clean.

## Afterwards

End every session (`do.sh NAME stop`) and see that no host is left running. `target/explore/` grows by gigabytes of builds and pictures: remove the sessions' folders by their names once the findings are written down, and never by a pattern.
