# Projects: a folder for one work

A **project** is a folder with what one work uses in it: its scripts, its sounds, its sequences, and the defs they name. It is a work folder as a code editor's is, and a program in it keeps its defs there instead of in the one place the whole {{alt machine || page}} shares. Two works may then each have a `lead` of their own, and a folder copied elsewhere sounds the same.

No program needs one. With no project everything in this book works as it says, and the defs you send are kept {{alt in your data folder || at the root of the page's storage}}, where every program of yours finds them.

## A project of one script

<!-- python -->
Make a folder, and make it a project:

```sh
mkdir first
cd first
python -c 'from clausters import Project; Project.create(".")'
```

That writes one file, `clausters-project.json`, which is what makes a folder a project. Now a script in it, `tone.py`:

```python
import time

from clausters import Session, Synth
from clausters.defs import SynthDef, control, out, sine

session = Session.live().activate()
sig = sine(control("freq", 660.0)) * control("amp", 0.1)
SynthDef("tone", out(0.0, sig), out(1.0, sig)).send()

Synth("tone")
time.sleep(1.0)
session.close()
```

`python tone.py` plays it, and the folder now has the def:

```text
first/
  clausters-project.json
  defs/
    synthdefs/
      tone.json
  tone.py
```

The script says nothing about the project: the server it boots is in the project the script's file is in. So another script of the folder, `again.py`, sends no def:

```python
import time

from clausters import Session, Synth

session = Session.live().activate()
Synth("tone", {"freq": 880.0})
time.sleep(1.0)
session.close()
```

A program is in the nearest project walking up from where it is: for a script, from the folder of its own file, and then from the working directory. A script somewhere else names the project, `Session.live(project="first")`, and one that wants none says `project=False`. A server that was already running stays in the project it was started in.
<!-- /python -->

<!-- web -->
A project of a page is a folder of its storage. `Project.create` makes the folder and writes one file in it, `clausters-project.json`, which is what makes a folder a project:

```ts
import { Project, Session, Synth } from "clausters";
import { SynthDef, control, out, sine } from "clausters/defs";

const project = await Project.create("/first");
const session = (await Session.embed({ project })).activate();
const sig = sine(control("freq", 660.0)).mul(control("amp", 0.1));
await new SynthDef("tone", out(0.0, sig), out(1.0, sig)).send();

new Synth("tone");
```

The folder now has the def:

```text
/first/
  clausters-project.json
  defs/
    synthdefs/
      tone.json
```

Another page of the same origin, or this one after a reload, boots its engine in the project and sends no def:

```ts
import { Session, Synth } from "clausters";

const session = (await Session.embed({ project: "/first" })).activate();
new Synth("tone", { freq: 880.0 });
```

**A page is in no project until it says one**, with `project` in `Session.embed` or in `Server.boot`: a page is in no folder of its storage, so there is nowhere to look from. Code that runs in the page of clausters-editor is the exception, since the editor runs it in the project it has open.

Under node a client is in a folder, so `Project.find()` looks for the project from the folder of the script, as a Python script's does, and the server it talks to is in the one it was started in.
<!-- /web -->

## What is in it

```text
first/
  clausters-project.json   what makes the folder a project
  clausters.toml           configuration, if you write one

  defs/                    the defs sent in the project
  audio/                   sounds an editor copied or decoded
  sequences/               the sequences a multitrack writes
  peaks/                   the pictures of the sounds, measured again when missing
  midi.json                the server's MIDI bindings
  boot.json                the graphs that start with the server

  tone.py                  everything else is yours
  takes/ sketches/ mix/
```

**Only what programs write has a fixed name**, and each is made the first time there is something to write in it. Everything else is named and arranged as you like: nothing looks for a folder of scripts or of scores, and the project keeps no list of its files. A script, a sound, a score, a roll and a multitrack are files in it, at the same level.

{{alt `Project.find()` answers the project a script is in, or `None`, || `Project.find(folder)` answers the project a folder is in, or `null`,}} and `path` names a file of it from wherever the program runs:

```python
from clausters import Buffer, Project

project = Project.find()
if project is not None:
    take = Buffer.read(project.path("takes", "voice.wav"))
```
```ts
import { Buffer, Project } from "clausters";

const project = await Project.find("/first");
if (project !== null) {
    const take = await Buffer.read(project.path("takes", "voice.wav"));
}
```

A file that names others, as a multitrack names its takes, names the ones in its project by a path from itself. So the project moves whole: copy the folder, and every file in it finds the rest.

## Which def sounds

A name is looked for in the project first and then among yours:

- **A def of the project hides yours of the same name**, whatever kind each is. Outside the project the name means yours, as ever.
- **The ones the project has not are there too**, so an instrument you use everywhere is kept once, outside, and every project plays it.
- **What a program in the project sends, changes or frees is the project's.** Yours are read and never written. A def freed in the project whose name you also have is yours again the next time a server starts.
- **A name beginning with `tmp_` is never kept**, in a project or out of it.

Every program in the project goes by this: {{alt the server, || the engine,}} the GUI host and the engine its applications play on. A roll over a sequence whose notes name `tone` plays the project's `tone`, sent by a script or kept there since last year.<!-- web --> A Faust def is the exception: the applications of a page play none, and say so.<!-- /web -->

A project that has to sound somewhere else, then, holds the defs it names: send there the ones that were only yours, from a script of the project.

## The applications

An application is in the project of its host, and {{alt a host is in the script's, as the server is || `session.gui()` opens a host in the session's project}}. In a project:

- The file dialogs start in it, and a new document's first save is offered there.
- A multitrack keeps its sounds, its sequences and its peaks in the project's `audio/`, `sequences/` and `peaks/`, so two multitracks over one take share it. Outside a project they go beside the multitrack's own file.
- A running host goes to another project with {{alt `host.open_project(folder)` || `await host.openProject(folder)`}} and to none with {{api close_project}}. Its applications' windows close, after asking about work that is not saved, since they play on one engine and its defs are the project's.

`clausters-editor`, the code editor, opens a project as a folder: its files in a tree, each opened in what edits it, and its session run in the folder. File → New Project makes one, which is the other way to begin.

<!-- python -->
From a terminal, `clausters` and `clausters-gui` run inside the folder are in the project with no flag, and `--project <folder>` and `--no-project` say otherwise. [The configuration reference](https://clausters.readthedocs.io/en/latest/configuration.html#the-project-a-program-is-in) has the whole rule.
<!-- /python -->

<!-- web -->
A page's storage is the page's, so a project goes in and out of it by a copy. In clausters-editor's page, File → OPFS downloads a folder as a `.zip` and uploads one whole. The folder is the same on both sides: what a page wrote opens on a desktop with the same defs, and back.
<!-- /web -->

## What stays yours

What belongs to you and not to the work is never in a project: the recent files, the sizes of the windows, what a scan of the plugins found, and your own defs and configuration. So a project can be given to somebody else, or kept under version control, as it is. There, `peaks/` and the `.bc` files beside the Faust defs are what a program makes again by itself, and can be left out.

The example `basics/project` is this chapter in one file: it makes a project, sends it a def and saves a sequence that names it, and plays the sequence from a second program that sends nothing.
