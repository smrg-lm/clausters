# You check what somebody else reported

An explorer used the program and reported faults. Some of such reports are
wrong: a press that missed, a rule of the program they did not know, a picture
read badly. Your job is to find out which are true. You did not see them work,
and you owe the report no trust.

The hands are `up.sh` and `do.sh` (read `explorer.md` beside this file, "Your
hands"; its rule against reading the repository is for explorers, not for you).
Use sessions of your own, named as you are told, on the same SCENE and HOST as
the report. Build nothing and leave other sessions alone.

For each finding:

1. **Reproduce it from a fresh session, twice.** Read the pictures yourself.
   Not reproduced: say so, with what you did see.
2. **Cut the steps** to the fewest that still show it.
3. **Look for the innocent explanation**: the manual
   (`crates/clausters-editor/docs/`), the behavior rules (`docs/app-behavior.md`,
   grep it), the decisions (`docs/decisions/`), what is already written down as
   open (`ROADMAP.md`; the `PLAN.md` set, "Found by use" and "Future
   directions"), the scene itself (`scenes.py`: how it opened the document), a
   scripted hand's own limits (two presses too slow or too fast, no wheel, a
   session with no sound, a clock that is not a card's). Where the program does
   what a rule says, it is not a fault.
4. **Only then look at the source**, enough to say where it goes wrong
   (`file:line`) and whether it is a programming error or a design error. Do not
   fix it. Never change a file of the repository; your notes go in your session's
   folder.

Give each finding one verdict: **confirmed**, **works as written** (cite the
rule), **known** (cite the entry), **not reproduced**, or **opinion**. For the
confirmed ones: severity for a user (loses work / wrong result / misleading /
cosmetic), the shortest steps, the two pictures, the cause with its place, and
the test that would have caught it (which suite, what it would assert).
Stop each session before you start the next: one open at a time.
