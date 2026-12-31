# Files

The code editor and every application handle their files the same way: one
File menu, one file dialog, and the same rules for saving and for files that
change on the disk.

## The File menu

Every File menu has its entries in the same order, and leaves out what the
window does not have:

1. **New**, **Open...**, **Open Recent** and **Close File**. Open Recent lists
   the files of the kinds that Open opens, used lately in any program of the
   host.
2. **Save** and **Save As...**
3. In a page, **OPFS**, which manages the page's own storage.
4. The application's own entries: a page setup, an export, a conversion, the
   code editor's projects and preferences.
5. **Close**, or the code editor's **Quit**.

An entry that ends in `...` asks something before it acts; one without acts at
once.

**An application can be open with no file.** It opens that way from the bar's
buttons, and closing its last file leaves it so: the window keeps its menus and
says where the file would be. Only New, Open, Open Recent, the key sheet and
Close work then; anything else says `no file is open`.

**A window holds one document**, except the audio editor, which keeps a list of
files. In the multitrack, the score editor and the notes editor, New, Open and
Close File put another document in the window's place, or none, and ask first
when the one there has unsaved changes. The document that goes takes its
history with it: an undo never crosses a change of document. In the audio
editor, New and Open add a file to the list, and Close File closes the one
shown.

**A document is open once.** A file open in another window is not opened again:
the window it was asked from says where it is open, and stays as it is. A score
open in the score editor is therefore not opened in the roll as well, since both
would write the same file: close it in one to open it in the other.

## The file dialog

Open, Save As and Export use one dialog, in every application and in the code
editor, the same in a page as on the desktop.

- The path bar, with back, forward and up, says where the dialog is. Beside the
  files are the places: the root, your home folder, and the folders the dialogs
  chose from lately.
- The files show their size and date. A press on a header sorts by it, and
  `Ctrl+H` shows the hidden files; both are kept for the next time. Typing
  over the list selects the first file that starts with what was typed.
- Under the files are the file's name and its **type**. A save adds the type's
  extension to a name that has none. An Open offers every kind it reads at
  once, each kind alone, and All files. A path can be typed as the name: a
  file's is that file, and a folder's goes into the folder.
- **A sound file can be heard before it is opened.** Where a dialog opens
  sound files, the row under the list says the sample rate, the bit depth, the
  channels and the length of the file selected. Its button, or `Ctrl+Space`,
  plays it from the start and stops it, and the slider beside it is the level
  it is heard at. It plays at its own speed, whatever the tempo of the
  multitrack, and what is playing in a window goes on. Selecting another file
  or closing the dialog stops it. The host's page without the applications has
  no such row.
- **New folder** makes a folder, its name typed in a row of the list. **Rename**
  (`F2`) types a new name over the entry selected. Neither replaces an entry
  that exists.
- The button takes what is selected. A dialog that chooses a folder takes the
  folder selected, and the folder shown only when nothing is selected.

What could lose work is asked in an alert over the dialog, which names the file
and its folder and has Cancel as its default: a save over a file that exists,
and a delete. The dialog opens again in the folder it was left in, with nothing
selected.

On the desktop the dialog deletes nothing. In a page it also manages the
page's storage: **Upload...**, **Upload a folder...**, **Download** (a folder as
a `.zip`) and **Delete**, which deletes for good since the storage has no trash:
a file, or a folder with everything in it.

**File > OPFS** is that dialog with nothing to choose, and it selects as a file
explorer does: `Ctrl`+click (`Cmd`+click on a Mac) adds or takes away an entry,
`Shift`+click or `Shift` and the arrows select a range, `Ctrl+A` selects every
entry, and a drag from where there is no entry draws a rectangle that selects
the entries it crosses (with `Ctrl`, adding them); a click there selects none. Cut, Copy, Paste,
Download and Delete act on every entry selected, and a delete of several is
asked once, naming them; Rename is of one entry. Dragging an entry of the
selection onto a folder moves all of them there.

A save never converts what you are editing. Save As offers the kinds that hold the same contents;
writing another format is an export or a conversion, an entry of its own. The
parameters of a kind (the sample rate and the bit depth of a sound file) are asked after the path,
in the application's own form.

## Saving

- **A window with unsaved changes says so**: its title starts with `*`, and in
  the code editor its tab shows a dot. The audio editor's title is of all its
  files, and in its list the name of each one with unsaved changes starts with
  `*` too. Saving, or undoing back to what was
  saved, takes the mark away.
- **A save leaves a whole file or the one it found.** What is written goes
  beside the file and takes its place only once it is complete, so a full disk,
  an error or a program that dies in the middle leaves the old file as it was.
- **A file open in another window is not saved over**: Save As refuses it, and
  says so.
- **A sound file of integers holds nothing past full scale.** What is louder is
  cut at it, and the status line says by how much; a depth of floating point
  keeps it.
- **A document is saved in its own format.** A score read from MusicXML or ABC
  is written as MEI, so its first Save opens Save As with the name ending in
  `.mei`. A sequence's own file is a `.clseq`, so a score opened in the notes
  editor is saved as one, under a name it asks for, and the score is left as it
  was; a MIDI file opened there is saved as MIDI.
- **Save As in another format writes a copy**: the window goes on with its own
  file, and with what it has not saved in it. Where the format has no place for
  part of the document, a dialog says what is left out before it is written.
- **A Save that would lose something asks first**, with "Save over this
  file?": Save as..., Cancel (the default) or Save over it. Something would be
  lost when another program changed the file since the window read it, or when
  the file holds things the window does not write back: a MIDI file's other
  tracks and events, elements of a score the editor does not read, chunks of a
  WAV file besides its samples. A path you type in Save As is already an
  answer, and asks nothing more.
- **A MIDI file saved over keeps what the notes editor does not read**: its
  tracks and their names, lyrics, signatures and system exclusive messages
  stay, and only what was edited changes. Its markers are the sequence's, so
  they are written as the roll has them.

Closing a window with unsaved work asks Save, Don't save or Cancel. A window a
script opened over what it holds hands the changes back to the script and asks
nothing. Closing the
code editor asks once about everything, as [The editor](editor.md#the-window)
says.

## A file another program changed

A window looks at its files on the disk **when it comes back to the front**,
its page or its tab shown again included, and never while it stays there. For each file another program changed since
the window read or saved it:

- **If the window has no unsaved changes in it**, the file is read again, and
  the status bar says so (the post window, in the code editor).
- **If it has**, the window asks "Read the file again?":
  - **Read again** reads the file and loses the changes;
  - **Save as...** saves your version under another name;
  - **Cancel**, the default, keeps your version as it is. A later Save over
    the file then asks first, as above.
- **If the file is gone** (moved, renamed or deleted), the window asks "Save
  what is gone from the disk?", once for every file of its that went:
  - **Save** writes them again where they were, and makes their folder again
    if it went too. A take with no changes comes back exactly as it was;
  - **Ignore** leaves them open. They can still be played, edited, saved and
    closed: an audio editor keeps what they held in its working folder.

Only the first file with unsaved changes asks which version to keep; and a window that comes back with
a question already up only says what changed. A save the window made itself is
not a change.

A multitrack looks at **the sound files its boxes play** as well: one that was
written anew, by the audio editor or by another program, is drawn, measured and
played as it is now, and the status bar says which. The boxes keep their places
and the history goes on, since the multitrack itself did not change.

What a reading again does to the history differs:

- In an application it starts a new history, as opening the file does.
- In the code editor it is one step of the file's history: `Ctrl+Z` takes the
  text back to what it was, and the tab is marked as saved.

In a page the files are in the page's storage, and another tab of the page is
the other program.

## Where an application writes what it makes

- **A document** (a take, a multitrack, a score, a sequence) is written where
  you say. The dialog starts in the folder you went to last, else in the
  project.
- **What an application makes for a document** (the samples of an edit, a
  decoded copy of a compressed sound, a multitrack's sequences and peaks) goes
  in the project of the document's file, and beside the file when it is in no
  project. A multitrack in a project keeps them in the project's `audio/`,
  `sequences/` and `peaks/`, so two multitracks of the project share a take and
  its peaks. What is measured of a sound once is kept there and read from then
  on: the waveform's peaks and, beside them, what a spectrogram draws. Both can
  be deleted, and are made again when a window needs them.
- **A def** goes in the project the program is in, and in your data folder
  with none.

A document names another file by a path from its own folder when both are in
one project, or when the other is under its folder, and by the whole path
otherwise. So a project moved or copied elsewhere still finds its files.

The audio editor renders its edits into a working folder under your cache (in a
page, under `/.cache/clausters/work` in the page's storage), and deletes it
when the window closes. A file you opened is never deleted, and neither is
anything else put among the working folders: only the folders the applications
made there go. If the folder is deleted while the window is open, coming back
to the window measures the peaks of your files again; the samples your edits
wrote went with it, so the window says so once, and a save refuses until you
undo past those edits.

## Dropping files

A file dragged from the desktop's file manager, or from the project's tree, is
taken only where it has a meaning:

| Dropped on | Takes | And does |
|---|---|---|
| the audio editor's take or file list | sound files | opens each as one more file, the last one shown |
| the multitrack's tracks | sound files or MIDI files, one kind at a time | imports them and places them at the second and on the track under the pointer |
| the multitrack's list of sources | sound files | adds them to the sources, on no track |
| the roll | MIDI files, sequences, scores | opens each in a roll of its own |
| the score | MEI, MusicXML, ABC | opens each in a score editor of its own |
| a file's text, in the code editor | any file | writes its path where it was let go |
| the code editor's tabs | a file no application reads | opens it in a tab there |
| the project's tree | any file | copies it into the folder under the pointer |

Anywhere else, and for a kind the place does not take, the pointer says the
drop is refused. In a page, files dragged in from the desktop are first copied
into the storage's `/dropped/` folder; one that is there already is not copied
again.
