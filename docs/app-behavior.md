# Application behavior rules

The applications over the document (the audio editor, the multitrack editor,
the notes and score editors) share one host and one set of mechanisms: the
navigation groups, the transports, the layer stack, the dialogs. A feature
added to one of them is checked against these rules before it lands and
tested against them after, because a rule an addition breaks is a regression
even when the addition itself works. Each rule says what holds, and where the
code that keeps it lives.

## Objects, windows and what they share

- **A window has its own editing context.** An audio editor's window holds
  one or several files (`SoundFile`s or buffers) and shows the focused file;
  a multitrack editor's is one multitrack; a score editor's is one symbolic
  score. Two windows over two objects share nothing
  that moves: not a time window, not a cursor, not a meter.
- **A window owns its component bindings.** Switching files changes the
  observed contents and context version while keeping component ids stable.
  Two windows have separate component ids even over one object. A replacement
  tree is published before its corrections, and cursor/selection
  corrections address only the lanes included in that tree. Old content
  gestures are still refused by the context's version.
  Broadcast events are classified for operations only by the window or
  component that owns their target. Other editors neither reserve resources
  nor acknowledge or reject that gesture, including Save from a key or menu.
- **Views of one object share what the object has.** Two views of the same
  file (a waveform and a spectrogram, a roll and a score over one sequence)
  share its time axis, its play cursor and its history, because what they
  show is the same thing. Sharing is by **navigation group**: a widget joins
  its own group unless it declares a `link` (`host::timeline`), and a pane's
  bodies are members of the pane's group. **Takes linked on one axis play
  together**: the host's monitor sounds every server buffer of the group
  from the group's cursor, on one transport, and every lane draws the one
  playhead (`host::play`). Played one at a time, each lane kept a playhead
  of its own and the others stood scattered over the axis.
- **What a hand made of a view is the document's it was made on.** A window
  composed again keeps its zoom, its scroll, its selection and the height of
  its rows; one that opens another file keeps none of them, and that file is
  seen as in a new window, with what it kept laid over it. What is the
  window's stays whatever it shows: its panels, its sections folded, the
  width of its headers. The window says which document it shows (`document`,
  `Editing::window_document`), since two files number their contents alike.
  The audio editor, which holds several files, states each one's view as it
  comes into focus.
- **A transport belongs to an object.** Each audio editor plays on a
  transport of its own (the clients' `AudioPlayback`, one per editor), so
  playing one window moves the play cursor and the meter of that window only.
  The playback holds several files of one editor and one plays at a time.
  The engine every window of an application shares reads each window's
  takes as that window's (`HeldEngine` is keyed by member and file): keyed
  by the file alone, the second window to play read its take into the
  first's buffers and played silence.
  **A pass goes on while the window shows another file**: switching files
  does not touch it, the play cursor is not drawn over a file that is not
  the one playing, and the file list marks the one that plays. Stop stops
  it from any file; play is over the file shown, and **the space bar over
  another file than the one playing plays it at once**, which stops the
  other: it stops only what is shown. *(Until 2026-12-31 the first press
  stopped the other and a second one played.)* Stopped, switching files
  locates the transport to the incoming file's cursor, and **a pass of
  another file that ends on its own does the same**: the file shown comes
  into focus and the transport stands on its cursor, wherever that cursor
  was put while the other file played. Left where the other file goes back
  to, the play cursor stood at a place in that file's frames, away from the
  cursor a back to start had just put down. Rebuilding the view
  (layers, file-list visibility, channel folding or edited contents) keeps
  this association: a hidden play cursor stays hidden on the inactive file. It is held from the window's opening to its
  closing, through a window left with no file, since the clock and the play
  cursor read it by its number.
- **A file is not edited while it plays.** While a file of an editor plays,
  every verb that changes what it holds is refused with the reason ("the file
  is playing: stop it to edit") and reads refused in the menus and keys: cut,
  paste, mix, delete, a stroke, reverse, and
  an undo or a redo that would change that file. **An Apply stops the file and
  renders**: it is pressed while listening to what it applies. *(Found
  2026-12-29: it was refused too, and the second of two spans, applied while it
  still played, was left as it was with the reason on the status line alone.)* A copy, a selection, the
  loop, the views and a save are not edits and go on. Neither is a process
  being set: the points of the gain curve and the list of effects change no
  sample until they are applied, and are moved while they are heard. Another file of the
  same editor, which is not the one playing, is edited as usual.
- **The meter belongs to the viewed file.** Its channel count always matches
  that file. It shows live levels only while that file plays; stopped or while
  another file plays, all its channels show zero. Returning to the playing
  file restores live metering without restarting playback. Mono, stereo and
  multichannel switches resize the existing meter in both directions
  (`AudioEditorPlayback::meters` and the audio application's `playing`
  corrections). Another file viewed clears the levels, the held peaks and the
  clip lamps immediately (the meter's `source`).
- **A clip lamp stays until it is seen.** Lit while something plays, it stays
  through a pause, a stop and the end of a pass, which is when it is read. A
  click on the meter puts it out, during a pass or after it, and so does the
  next play. A track's lamp in its header and the one on its strip in the
  mixer are over the same signal, and a click on either puts out both
  (`Take::lamps_out`, `Host::passes_begun`).
- **A take wider than the device is heard whole through it.** A multichannel
  file keeps its channels apart for editing and metering, and what is heard is
  folded down to the device's outputs by the table a master wider than it is
  (`ChannelMatrix::downmix`): the centre and the surrounds of a 5.1 at -3 dB and
  its LFE left out, and the channels of a width with no table one after
  another on the outputs there are. Playback writes the outputs the device has
  and no bus past them, which is somebody's.
- **Undo/redo resolves its editing context explicitly.** Menus and shortcuts
  target the active document's history; an empty history disables the action
  and never falls back to another document or the application context. Text
  inputs resolve their own editing actions before document actions. Sharing
  an undo order across objects requires an explicit application composition;
  neither opening order nor a shared service instance establishes that policy.
  Every file an audio editor holds -- the one it was opened over included --
  has an order of its own; only an editor opened with `shared_history` /
  `sharedHistory` puts its first file in the context's shared order. So with
  edits in A and an empty B in focus, undo is disabled and A is untouched,
  whichever was opened first.
  **Each editor opened on its own is a unit of editing with an order of its
  own**, however many share an application: two multitracks in
  two windows of one host, two rolls over different sequences, each
  window's undo walks its own and never the other's. A view opened from
  inside an editor is a view of that unit, not another one: a roll opened
  from a multitrack's box takes its entries into that multitrack's order, so
  the multitrack's undo walks them, and the same sequence under another
  multitrack is another structure in another order.
  **A roll closes with its box.** With no box left that reads its sequence, in
  any take lane, whether an edit took it away or a step of the history did, the
  roll and a page over it close: an edit there would enter the multitrack's
  history unseen and drop the redo that brings the box back.
  **A window lets go of its document alone.** New, Open... and Close File in a
  roll give it a sequence of its own: a page or another roll a script opened
  over the one it held keeps it, with its edits and its history, and the two
  are independent from there. A window with nothing open walks no history.
  **An undo and a redo do what their edits do, and no more**, whichever
  window asks: a level put back is told as that value and heard as it, with
  the boxes, the curves and the takes left as they are, and a window over
  another structure is told the version alone
  (`clausters_apps::editing::reached`). A step that goes through a sequence, a
  take or a client's own structure is drawn and made whole.
  **A window that holds unsaved work says so**: where the window is the
  work's only holder (it asks before a close), its title is led by `*`
  while the work differs from its file, in every application, and loses
  the mark when a save lands or an undo walks back to what was saved
  (`closing::shown_title`, read after every run). A window whose client
  keeps the work (it opened it saying `keeps`) wears no mark, since a close
  loses nothing there.
  **A close of unsaved work asks, whichever close it is.** The frame's
  mark, a dock's tab, a page's tab, Escape and File > Close all reach the
  same question while the window is the work's only holder: a host's own
  window, one opened from a menu (the code editor's applications), and one
  a client opened without keeping the work (a sound file the window alone
  writes). Only a client that takes the work back says it keeps it.
  **The code editor's last tab never takes its panel with it.** Closed,
  its changes saved or let go, it goes as any other tab, and a pane saying
  that no file is open holds its place, so the dock does not move and the
  next file opened or made goes where the tabs were. A window the
  editor frees is answered by no `/gui_closed`, so the editor forgets its
  file when it frees it, not when the host would say so.
  **A document is open once in a host**, whichever application has it, since
  two would write the same file: a score in its editor is not opened in the
  roll as well. An open from a window (its File > Open, a file let go over it)
  of a file another window holds is refused, with the application that has it
  named in the window that asked, and **no window comes forward**: a jump to
  another window in answer to an open reads as the file opened there. A sound
  file in the window's own list is focused in it. From outside any window (a
  client's `/gui_app_open`, the host's own start), a window of the same
  application over that file is the answer, and comes forward, the file in
  focus. A client that asked for the file alone is its holder from then on
  when no client held it; one held by another client, or open in another
  application, is refused, with where it is.
  **A window that closed holds no file.** Whatever its kind (an audio
  editor, a multitrack, a roll, a page of notation), a member whose window
  is gone lets its files go by one rule, so a file saved from a tab and
  opened again after the tab closed is not refused as open elsewhere. The
  application frees the window itself, which no `/gui_closed` answers, so
  the rule runs where the member is forgotten, never on the host's word.
  *(Found 2026-11-26: a roll converted to notation, saved as MEI and
  closed went on holding the file, and the file could not be opened.)*
  A scripted history step with a malformed or unknown member is refused
  before selecting an order or preparing I/O. It cannot use the previously
  selected order or truncate an oversized id to address another member.
  Omitting the member, or passing null, still explicitly targets the context.
  A script can explicitly address such a shared context. Within that context,
  a step restores the objects recorded in the entry, including objects out of
  focus, and updates their playback graphs without changing the active
  document, starting playback or rebinding its views.
- **Services retain sources independently.** Contents, all undo orders,
  playback, clipboard and pending work are separate resource roots. Dropping
  one root never frees a source held by another. A source on a lost connection
  cannot be freed on its replacement, even when buffer numbers repeat.
- **A play cursor is drawn in its take's frames.** A transport counts the
  engine's samples, and every view of a take at another rate, the pane
  that draws its play cursor included, reads it by the take's rate over the
  engine's.

- **Successful I/O still requires application confirmation.** A sample edit changes contents/history only after its batches succeed and the original revision is accepted. A rejected commit retains its pending sources until repair settles. A save confirms its destination and saved content revision after I/O; undo to that revision is clean, and edits made during save remain dirty. A completion for a closed/recreated view cannot update its widgets or recreate playback.
- **Collection does not return allocator ids before acknowledgement.** Unreferenced owned sources enter retiring storage in the resource service. Failed cleanup keeps the reservation and its error for retry; an exact release ticket is consumed once. Closing a file follows this same cleanup path. Invalidating a server retires its operations, repairs, locks and cleanup tickets without sending frees to its replacement.
- **An application answers on every front.** A host with no window and no
  adapter draws nothing, and its applications still open and answer their
  verbs: an application's answers wake the loop that serves the protocol, as
  they wake a windowed one.
- **An application's menu and tools are the application's, never a
  panel's.** In a dock they stand along its top, in a window of the
  application's that names the edge (`dock_edge`), once however its panels are
  split; a pane keeps a menu of its own only when it is a script's window
  rather than an application's. **One application per page, one menu
  bar**: an application whose window is on the page shown shows its menu
  in that bar in place of the bar's own, and draws none of its own, so
  menus never nest; the bar's own comes back on a page with no
  application. A list a pane opens is placed against the
  whole dock, never shut inside the pane: a submenu opens beside its list, a
  bar's list hangs over the panels. The application's state (a session up,
  busy or down) is said the same way, in a footer of the application's
  along the dock's bottom, never in a panel's title.
- **Quitting is the application's act, asked once over all its unsaved
  work, by the host.** The close of the dock's window is one request, never
  a close of each pane, and it goes one way whoever closes it: the
  desktop's close, an application's Quit, a script's close. The host
  always knows what would be lost -- its applications say it as it
  changes, and the client that quits the application (`own_quit`) declares
  its own documents (`own_unsaved`) -- so one question, in the host's own
  alert over the dock, lists every document whose window is its work's
  only holder and holds unsaved work, each file of a window that holds
  several, whatever page is shown. **Each has a box, ticked to begin with**
  (a single document is named, with none), and the question is answered
  Don't save, Cancel (everything stays, the panes included) or with the
  save of the ticked ones, whose button says how many they are once that is
  not all of them. **They are listed and saved in the order of the tabs,
  from the one on screen**: the tabs after it and round to the ones before,
  the panels after that one, the next pages. **They are saved one at a
  time, each in view**: its page and its tab are shown, it is saved through
  its own Save (a client's through its `save` hook), and the next waits
  until it is written, so a document with no file yet asks where over its
  own work. One that is not saved (no place given, a disk that refused)
  calls the quit off and stays in view, and the rest is left as it was:
  what was unticked is let go of only at the very end. The application
  ends only once nothing else is left to lose: work that appeared
  meanwhile is asked about again. With nothing to lose it ends at
  the first close; a close left unanswered ends it at the second, and one
  while the documents are being saved asks again. The end is the client's own (`quit`:
  what it remembers, its session) when there is one. A page cannot wait for
  the question, so it asks the browser's whenever anything would be lost,
  the applications' documents included. A pane's own close (its tab, its
  panel's mark) stays that pane's. *(Found 2026-11-26: the code editor
  asked the quit in its code window, on its own page, so with an
  application's page shown nobody saw it and a second close quit without
  asking; and a page left with an application's work unsaved did not ask.)*
- **A panel has one header.** Its bar is the only strip over it: the grip
  and the panel's buttons at the ends, and in the middle the tabs of its
  documents (`dock_tab`), the strip of tools its window names (`header`), or
  the window's title -- never a title row with a bar of tools under it.
  **Tabs take the whole middle, and the tools of the window shown go in a row
  under them**, where it is and then its tools at the end
  (`dock::Dock::docked`): a tab gathered into a panel takes no tool away, and
  one taken out puts them back in the bar. *(Found 2026-12-31: a session
  window opened as a tab over the documentation or the post window covered
  their tools with the bar.)* A
  window whose loss nothing could undo (an editor's post window) says it may
  not be closed (`closable`), rather than offering a close mark it would have
  to refuse.
- **An application's panels are the panels of its window's dock.** Each
  thing that stands beside an application's work is a panel of a dock of
  the window's own: the audio editor's files, Spectrogram settings,
  Processes and Gain envelope, the roll's inspector and display settings,
  the score editor's palettes, the multitrack's sources, inspector, effects
  and arrange. Its bar is the one a panel of the host's dock has: its grip, its
  title or the tabs of the panels gathered with it, its menu, its close
  mark and its fold. A hand folds it, closes it, drags it to another side
  of the work or among another panel's tabs; closed, it is hidden and comes
  back where it stood when it is shown again, by its verb (`show_panel`),
  the View menu or a script. The work is no panel: it has no bar and it
  neither folds nor closes. An application only declares its panels by
  name (`clausters_apps::panels::Panel`) and the dock places them; none
  writes where a panel stands. **Where they stand is kept with the
  project, by their names** (`clausters_apps::dock_layout`): the next
  window of the application finds each panel where the last one left it,
  among the same tabs, folded or not, with its share, shown or as soon as
  it is shown; a panel the window no longer has is left out, a new one
  takes its first place, and another project keeps its own.
- **A panel of settings in parts is one panel.** One that gathers several
  parts (the audio editor's Spectrogram settings, of Analysis and Display;
  the roll's inspector, of Selection and Events; its display settings) is
  one panel that folds whole, its parts headed inside it and parted by a line,
  as a menu's groups are (`clausters_apps::panels::parted`). A panel for
  each part would fold apart from the others and read as settings of its
  own.
- **A panel keeps the width it is given.** What it holds is laid out inside
  it: a grid of buttons whose captions would be wider shares the width
  among its cells, and the panel grows only where what it holds cannot be
  drawn at all in it (each child's floor). *(Found 2026-12-12: the score
  editor's palettes stood more than twice their width, every cell as wide
  as the widest word of any palette, because a column took its children's
  wanted width as the least it could be.)*
  Hiding another panel changes no panel's width: the room it leaves is the
  work's, and it is taken back from the work when the panel is shown again,
  which stands where it stood, beside the whole column it was beside. The
  panels of a column keep one order whichever are hidden, in whatever order
  they are hidden and shown again. *(Found
  2026-12-23: the room was shared among every panel and taken back from one,
  so the audio editor's file list grew at each turn.)*
- **A column of panels shares its height among its open ones**, so an
  application opens with no more of them open than its window shows whole:
  the score editor opens its first palette and the others folded, and a
  hand opens the one it needs. With `dock_fold_last` (the palettes') the
  last open one folds too, and the room under the bars stays empty.
- **An open panel is never under its bar and as much again.** It is the least
  a divider leaves one, and what a column short of room gives each, the
  others sharing the rest (`held_open`).
- **A panel's button acts once for a press.** The host reports a button
  five times for one press: its value up and down, `press`, `release`
  and `click`; a panel's command reads the click alone
  (`clausters_apps::panels::clicked`). *(Found 2026-12-10: the
  multitrack's panels acted on every report, so one press made five
  groups, five VCAs or four snapshots.)*
- **An edit leaves the panels as the hand left them.** A window composed
  again after an edit keeps its panels' folds, their scroll and its
  dividers: the host lays a remembered widget's state back by its
  name (`docs/gui-protocol.md`, `remember`). *(Found 2026-12-10: an edit
  unfolded every section beside the tracks, scrolled their column to its
  top and put the mixer back at the master.)*
- **What the hand holds outlives a window composed again.** The boxes, the
  tracks and the curves held, and the notes marked on a roll, are the host's, told to
  the owner as they change (the tracks at the press that changed them, ahead
  of any edit the gesture makes), and the owner states them back with every
  window it composes, so opening a panel or reordering the tracks keeps them
  held. What the hand holds is itself no reason to compose one: a panel that
  shows the thing held is corrected, since a window composed again closes the
  menu the press opens. *(Found 2026-12-10: the tracks held by their headers were let go of
  when the mixer opened, and a group made then had no tracks; 2026-12-23: the
  roll told its marks only while its inspector was shown, so opening the
  inspector over the notes marked let go of them.)*
- **One parameter is one value in every view.** A parameter is one port
  of one object (a track's volume, a send's level, the master's pan, an
  effect's control), and every view of it (a header's dial, a strip's
  fader, a curve in a lane, an effect's control) stands at one value, at
  the same place on a knob as on a slider, since both read the port
  table's range by one rule. A parameter no curve drives is the
  document's value: a change from any view is an edit, and the window is
  told of the parameter, once, and of no control; a double click on any
  view puts it back at the default. A parameter a curve
  drives is **its curve's bus**, what is heard, which every view reads
  (`reads`); a hand on any view holds it in the curve's node, so every
  other view follows the hand, and letting go gives it back to the curve.
  A switch (a mute, an effect's toggle or list) over a curve reads its
  bus too; it has no let-go, so a click **latches** it from there until
  the transport stops, and with the transport stopped the click is
  refused, saying why. The window **declares** its parameters and its
  controls name them (`multitrack::editor::parameters`), so no correction
  states a value for a control that shows one. **A gesture is one entry**,
  from the hand's first value to its letting go, and a run of notches of
  the wheel on one parameter is one too, let go of once the wheel is still. What a gesture is (an edit, a
  hold, a refusal) is decided as it begins and kept to its end, even if
  the curve is deleted meanwhile; and the members a link moves are counted
  from where they stood as it began, so one that reached the end of its
  range comes back with the hand. *(Found 2026-12-10: a fader moved
  in the mixer left the header's dial where it was; over a curve the
  dial read the curve and the fader the track's own value, 1 and 0.36.)*
  **A curve is made with no points, and showing one automates nothing.**
  From every place that makes one (a header's automation switch on a track
  with none, a menu, a script) it is a lane that draws its parameter's
  value as a resting line, in quieter roles; it drives nothing, so what is
  heard and the controls stay as they were, and the first point a hand
  puts on the line, or a point it moves, starts the automation. The
  header's switch only shows and hides. *(Found 2026-12-14: a header's
  switch made a track's volume curve flat at unity, and a fader at 0.36
  jumped to 1 and was taken from the hand the moment its lane was shown.)*
  **A view that reads a bus stays on it whatever value it is sent**: an
  edit anywhere corrects every view with the document's value, and a view
  over a curve that took it was drawn at the value the curve overrides
  until its bus moved again. *(Found 2026-12-14: with a curve over a
  track's level, moving any control of another strip made that track's
  fader jump to its own level and back.)* **And it is told when it reads
  none**: a correction sets only the props it names, so every view of a
  parameter says its bus or `null` in each one, and a view whose curve is
  deleted or undone goes back to the document's value. *(Found the same day:
  a track's curves deleted left its fader, its pan and its mute on the
  buses the curves had written.)*
  **Every view of a parameter a curve moves shows the curve, whatever the
  parameter is**: a curve the engine sounds without a port to drive (a
  box's mute, played in its take's reading) still writes its bus for its
  views. A view a hand would be heard nowhere on follows the curve and
  edits nothing: the inspector's mute of a box, a control of an instrument
  made for each note (every note reads the curve itself), and any of its fields over
  several boxes of which one is under a curve, where it cannot read one.
  Its label says *curve* and it is disabled; a value that reaches it
  anyway is refused with the reason. **A curve that does not replace a
  value is not shown on it**: a box's gain curve is an envelope over its
  level, which plays times the curve, so the level field stays the box's
  own. *(Found 2026-12-14: the inspector showed and edited a box's stored
  pan under a curve that overrode it; then its mute stood still while its
  curve was not even heard.)*
  **A curve turned off, or a track whose automation is off, drives
  nothing, and no view follows it**: the parameter plays its own value
  and every view of it shows that value, while the curve stays drawn, in
  quieter roles, and edited. *(Found 2026-12-14: no curve could be turned
  off or removed, and a track in Off still had its views follow curves it
  no longer heard.)*
- **What the engine makes for an edit reaches the window after the edit's
  answer.** An answer's corrections are read before the engine makes what
  the edit asked for (a curve's node and its bus), so a window composed
  again over what the engine made is composed after the answer, or the
  answer would put the views back on what was there before. *(Found
  2026-12-10: a curve made on a track left the header's dial at the
  track's own value, at the top for a track at unity, until the next
  composition.)*
- **A band stands over the work, as tall as what it shows.** The
  multitrack's mixer, routing and links are band panels, tabs of one band
  along the tracks' foot (`clausters_apps::panels::Panel::band`). A band
  takes no room: the work keeps its rectangle under it, and what it covers
  of the work is clipped away. It is as tall as what its tab in view shows
  (or as its panel says, where what it shows fills what it is given:
  `Panel::tall`) and never taller than the work, one page at a time, so choosing a tab
  moves nothing above it; it scrolls sideways, and down too where the work or
  a hand leaves it shorter than what it shows, so nothing it holds is out of
  reach; its inner edge is a divider a drag moves, kept with the layout and
  while it is hidden. *(Found 2026-12-23: in a low window the foot of the
  mixer's strips could not be reached.)* **What the work scrolls down
  scrolls on by as much as the band covers**, so its last row can be brought
  above it and a row revealed is not left behind it; opening it moves
  nothing (`Placed::covered`). A band that fills itself with what
  it shows, and so has nothing to scroll, covers half the
  work at most until a hand sizes it, so what it is about stays in sight.
  It is hidden by its close
  mark, by its verb (`hide_panel`) or by the View menu, never by a press on
  the work beside it; a hand moves it only among the tabs of its band, and
  a panel beside the work never into it. *(Found 2026-12-10, the user: a
  panel there that scrolled down, or panned both ways, hid the foot of
  every strip, and pages side by side read as one panel. The band took its
  height from the work above it, which gave way to it, until 2026-12-13:
  the user said the work should never have given way.)*
- **A strip of the mixer is the same lines whatever its track holds.** What
  a track has more or less of (what it is fed by, its effects, its sends) is
  an icon with its count, and opens as a card over the strip's pan and fader,
  one at a time, a page of the same place: nothing beside it moves, and the
  mute, the solo, the level and the output stay in view. A list longer than its
  card scrolls. So the pans, the switches and the faders of all the strips
  stand level, the master's too, and no track makes the mixer taller. What a
  band made taller gives goes to the faders and to nothing else, and so does
  what a lower one takes, down to `fader_min_h`; only then does it scroll. The
  master's four loudness readings stand in the lines where the other strips
  have their switches and their output, so all of them are read at any height.
  *(Found 2026-12-31, the user: a strip took in each part as many lines as the
  strip that needed most, and the mixer covered the tracks.)* The parts are
  told apart by what they stand on, a role of the theme (`ground`), and a card
  has the ground of its strip and an edge, never a darker one of its own.
  In a strip only the signal and a switch that is on, or that has something
  set behind it, are colored: a fader's
  cap and a dial are neutral, and a track header's switches and dials are the
  mixer's own drawing.
- **An icon that opens a section says what is set in it while it is closed.**
  Each section has a color, the track's own where the track has that switch
  (the effects'), and the icon is filled with it while the section is open and
  outlined with it while something is set there, as a track's switches are.
- **A choice offers only what takes effect, each option named for what it is.**
  A track that holds boxes is fed by them and a group by the tracks it sums, so
  their input says so and has nothing else to choose; what turns one kind of
  track into another is a verb of its own. *(Found 2027-01-01, the user: a
  group's input offered "Regions", which made it a folder, with no strip.)*
- **The status line says the last thing done, whoever knows what it was.** A
  report that names its edit is said by the host; one that only says what was
  pressed (a row of a list, a dialog accepted) is said by its owner once it
  answers, in the words of its history's entry, so a refusal never stands over
  something done after it. A verb that changes only the window and reports
  nothing is said by its label (`Events::performed`). Navigation, what is held
  and what is folded leave no line, since the picture says them.
- **The pointer says what a press will do, before the press.** Over text
  a press puts a caret in or selects, the I-beam (a field, the code, the
  post window's lines, a documentation page's text, a sweep over samples);
  over a link, the hand, and over a box of a take lane, which a click
  chooses whole; over what a drag carries, the open hand, closed
  while it is carried (a box, a note); over an edge a drag pulls, the
  resize arrow of its direction (a box's or a note's ends, a track's bottom
  edge, a divider); over a press that draws, the crosshair (a point Ctrl
  adds); a roll's tool is the icon its toolbar shows it with, drawn from the
  host's icons (the pencil over the grid it draws on, the eraser, the
  scissors and the stretch over what they take away, cut and stretch), and
  a score in note entry is its tool's pencil over the staves; over a value
  dragged up and down, the upright resize arrow (a velocity, a knob, a
  number's field); and the arrow over buttons and
  over everything a press only clicks, an edit it would refuse included. A
  score's note is carried, so it shows the hand; a slur, a rest or a time
  signature is clicked, so it shows the arrow. It is the press's own question
  asked with no button down (`Element::pointer`), so a part that changes
  what a press does changes the pointer with it: **an element that takes a
  press answers for its pointer**, the arrow when it is a click, or it shows
  the hand of the page or the column that scrolls under it. It is asked again
  when what is under a pointer standing still changes: a tool taken, a
  modifier held. A press keeps the shape it
  began with until the release: a selection swept out of the text keeps its
  I-beam over the line numbers. **No application sets a pointer**: what it
  says is its tool, its mode and its gestures, and the host reads the shape
  off them. A part that says more than its widget's
  one tip names itself (`Element::tip_at`): a roll's note its pitch and
  velocity. A tip says what is under the pointer, so whatever may change
  that takes it down: a press, a key and the wheel.
- **Text that is read is selected as text.** The post window's lines and
  a documentation page select by the one model a field does: a click
  places the start, two take a word, three the paragraph, Shift extends,
  the drag grows it by the same unit, and the copy key and the middle
  button take it; a hover card's drag selects over the same reading of its
  rows. A page is read as one text in reading order: a paragraph, a
  heading and a line of code each end in a line break, the cells of a
  table stand apart by a tab, and what is only drawn (a copy button, a
  list's mark) is not text.
- **What is said of a whole line reaches the view's edge.** In the code and
  in the post window, a line selected whole is marked to the right edge: one
  the selection goes on from into the next, and the last one when everything
  written on it is selected (`textedit::takes_line`). So is the line the
  caret is on in the code. The scroll bar's slot is kept clear of the text
  and not of the mark, and the thumb is drawn over it. The caret's line is a grey of its own (`hover`), never the
  gutter's.
- **A mark on text is as tall as its line**, and goes under the letters: a
  selection, a match of a search, a caret. Where the lines of a text stand
  apart by a height of their own (the code, the post window, a documentation
  page, a hover card) it is that height; in a field, a number and a text of
  a score it is the band from the face's ascender line to its descender line
  (`font::line_band`), cut to a box shorter than it. It is never the height of
  the capitals.
- **A text that wraps keeps its place when its width changes.** The line at
  the top of a documentation page is the one at the top after its window is
  resized, its text zoomed or a picture of it read, and dragging the window
  back ends where it began (`docs::layout::Place`). So is the post window's
  while it does not follow its output, by the first letter seen
  (`PostView::top`). Turning autoscroll off leaves the rows seen where they
  are, and nothing written, cleared or gone to follows until it is on. What a page measures is
  measured once, and another width only says where each word goes.

## Views and layers

- **A context menu is its item's.** The secondary button opens the menu of
  what it is over, and every entry acts on that and nothing else: over a box,
  the box's; over a track, the track's; over the line of a curve, that
  curve's, and over a break-point its removal too; over a control of a track's header, its default; over the
  stack's empty space under the last track, the panel's (a new track, group
  or folder, the rows' heights); over a time ruler's marker, its card, its
  removal and the cursor taken to it; over a ruler's section, its card, its
  time selected and the cursor at its start; over the rest of a ruler, a
  marker added and the cursor placed there; over a file, what is done to
  it; over a file list's empty space, what is done to the folder shown;
  over a source of the multitrack or an open file of the audio editor, what
  is done with the ones chosen, and over the rest of either list, what is
  done with the list (`chrome::file_list_menus`).
  What acts on something else is in the menu bar, or in that thing's own
  menu, and a menu with nothing of its item's does not open
  (`Multitrack::context_held`, `gestures::ruler_menu`,
  `Files::context_menu`).
  *(Decided 2026-12-12: a box's and a track's menus offered a new track and
  the heights of every row.)*
- **A panel's menu is about one of its windows, and leads with what that
  window does**: the one shown, from its button, and the one whose tab is
  pressed, from the secondary button. The entries are the tools of that
  window's strip as they stand then (the documentation's way back and find,
  the post window's clear and autoscroll), then the panel's own; a pick of
  one of the window's brings its tab to the front and is performed by the
  element that has the tool (`Host::header_entries`,
  `gestures::header_command`).
- **The shape of a curve's segment is chosen where the segment is.** The menu
  over a curve's line or over a break-point lists the shapes of the segment
  there, on a track's row, over a box, in a roll's lane and on a curve standing
  alone, by one list (`Curve::entries_at`); a fade's line lists the fade's, which
  act on every box held. A shape the segment's two values cannot take is not
  offered. *(Decided 2026-12-29, the user: the shapes of a crossfade were in a
  panel of its own, which is gone, and a segment of automation could only be
  bent.)*
- **An open menu says its verbs as they are now**: the press that opens it may
  also hold what is under it, and what can be done with that is known once the
  owner answers, so a list is read again when the window's actions change
  (`Host::reread_popups`).
- **A context menu holds its item, and ends with the bar's menu of its
  kind.** The press holds what it is over as a click does (a box or a track
  already held keeps the rest of what is held), the owner is told before a
  pick reaches it, and after the item's own entries comes the menu bar's
  list for that kind of item, the same list the application gave the bar
  (over a box, the multitrack's Edit verbs over what is held and its Region
  menu; over a track, a group or a folder, a paste, its deletion and its Track
  menu, after its Take lanes over a take lane; over an automation row, its
  header included, the Curves alone; over a time ruler, View > Ruler with its
  Follow and Zoom to fit, and over a section the Track menu's verbs over one
  section, which act on that section and leave the cursor where it is; over
  the audio editor's value ruler, the options of what is on the vertical it
  rules, View > Amplitude ruler or View > Frequency scale, and the vertical
  zoom; over
  a take, the audio editor's Edit verbs and its Process menu; over a roll's
  note, the Edit verbs, its curves and its notation, and over its curves'
  lanes the curves; over a page, the Edit, Notes and Notation verbs on a note,
  the Notation verbs on a mark, the Edit and Measures verbs on a measure or a
  sign of it, and the page's forms on the paper), shown available or not as the
  bar shows it (`chrome::item_menus`, `chrome::ruler_menus`,
  `chrome::value_ruler_menu`,
  `chrome::item_menu`, `chrome::roll_curve_menu`, `score::menu::item_menus`). **Inside the multitrack's time range the range
  is the item**, over its boxes as over the slack and over the curves' own rows (a curve's
  break-point keeps its own menu, its removal first): its menu is the verbs
  over a range, played, looped, zoomed to, cut, copied, deleted, taken out
  or put in, cropped to, made a section or a curve region, and the boxes
  held trimmed to it or filled across it, with nothing held or let go.
  *(Asked by the user 2026-12-17: a box's, a track's, a group's and a
  folder's menus offered none of their menu bar's verbs; 2026-12-18: the
  ruler, its markers and sections, the range, and every application's
  items had none; 2026-12-22: the menu over a box had nothing that edits the
  box, and a page's was a note's over everything.)*
- **An undo and a redo say what they stepped over**, in the entry's words
  ("Undo: Apply echo"), since what a step changes may be out of view
  (`Host::say_did`).
- **A verb that changes nothing says so.** A menu entry, a key or a tool whose
  verb finds nothing to change answers with why on the status bar, as a
  refusal does, rather than doing nothing silently. *(Found 2026-12-17: an
  Unlock over boxes not locked, a split at the transients over a box with
  none, said nothing.)*
- **An edit the window did not draw is drawn by its owner.** A hand's
  gesture is already in the picture when the owner applies it, so its answer
  corrects only what the owner works out from it; a verb, a panel's field or
  a policy changes a picture nobody drew, so its answer corrects everything
  the edit changed (`MultitrackEditor::landed`). *(Found 2026-12-17: a nudge
  and a lock from the Region menu changed the multitrack and left its boxes
  drawn where they were.)*
- **What is selected is selected by the same keys everywhere.** A click
  selects what it lands on alone; **Ctrl** and a click adds it or takes it
  out; **Shift** and a click takes the range to it: in a list the rows
  between, and on a two-dimensional view every item in the rectangle from
  the selection to it (`boxes::range_to`), a multitrack's boxes across
  tracks and a roll's notes across pitches, as a score's notes across the
  staves between. A box
  shown on a group's or a folder's row is that box and is selected the same
  way. *(Decided 2026-12-12: a box and a note were added by Alt, and a
  roll's Ctrl made and erased notes.)*
- **A tuplet is written in as a measure is.** Its rests are written over by
  every way of writing a value there is (a letter, a press, a longer value),
  each value lasting what the proportions around it make of it, at any depth
  of nesting. One across a barline is drawn on both sides of it and is one
  tuplet to every verb. One made in note entry divides the value in hand at the
  cursor, and leaves the cursor on its first rest with the value of its members
  in hand.
- **A value is distributed over what follows, and is never refused**
  (`clausters_notation::spread`). It goes on past the end of a tuplet, or of a
  bar, into what is there (plain time, the next tuplet, the one around), each
  part in the proportion of its place and tied to the next; what passes the end
  of the last measure is lost, as in a paste. The parts are one note to the
  keys that follow: an accidental, a chord's pitch and a move go to all of them.
- **A note given another value is written again where it is**, as an entry is
  (`clausters_notation::set_values`): a rest after a shorter one, what follows
  replaced by a longer one, and nothing else moves. A value or the dot chosen
  with something selected is the selection's, by the key, the toolbar and the
  menu alike; in note entry it is the next note's. Moving what follows is what
  a transformation does (augment, diminish, stretch), over a passage.
- **Writing adds no measure**: neither a note typed nor a paste does, and the
  cursor stops at the end of the last one. Adding measures is an action of its
  own, which in note entry acts at the cursor, and a page over a sequence keeps the empty ones it was given
  (`measures`, in the sequence's `notation` section).
- **Only a click on an item selects it.** A click anywhere else on a view
  (below the last row, in the gap between two) lands on nothing and lets
  go of the selection; it is a marquee of no size, and a marquee takes the
  items its rectangle covers, never the ones of the row nearest to it.
  *(Found 2026-12-12: a click below the multitrack's last track selected
  that track's box under the pointer, because the sweep took the rows a
  drag heads for.)*

- **What is under the pointer is said on the status bar, and only there.**
  Every view says what the point under the pointer is through one
  mechanism (`Element::reading`): the audio editor its time and value, the
  roll a note, the multitrack a curve's value, the score an element as its
  model says it. A control says its name and what it holds. No view writes
  a reading over its own picture, so every application says it in the same
  place; only a view that is a visualization set apart keeps one of its
  own, and the mark on a picture (a plot's hairline) is the picture's.
  *(Found 2026-12-11: four views wrote it on plates in four corners and
  the score said nothing.)*

- **Corrections address composed components.** A view's event and correction
  registry includes only widgets present in its current tree. Reserving a
  stable id for an optional component does not make it a correction target;
  removing a stacked lane stops its corrections, and showing it again reuses
  its id. Pending operations rebuild corrections from the current composed
  state when they finish; a recreated binding receives a fresh state push,
  rather than the old gesture receipt. Undo/redo keeps this rule when files or view layouts change.

- **What a group holds is seen in the headers**: a numbered column per
  track down their left edge (`t1`, `g1`, `f1`, by kind and place, not by
  name), a group's going on as a thin strip over every row it holds at any
  depth, so a level takes a few pixels off a header and not a number's
  width. The
  columns take their width from the headers and never from the axis, so
  grouping, nesting or folding moves nothing on the time axis; a press or
  a menu on a group's column is the group's (`multitrack::nest`).
- **What a header shows has an order, and the last of it gives way.** The
  name, then the volume, mute, solo, the automation switch, pan, width and
  the take lanes' switch (`track_headers::CONTROLS`); where the band
  is too narrow, the first with no room ends the row and nothing after it
  takes its place. A reader chooses which are shown (View → Track Headers,
  the preferences). *(Found 2026-12-22: one level of nesting dropped the
  automation switch and two the width's dial, because they were laid out
  last.)*
- **A folder held is held alone, and shows its reach.** A press on a group's
  or a folder's header holds that one track, so a verb over the tracks held
  acts on it and not on each it holds; what goes with it (deleted, hidden,
  frozen) is drawn with a fainter wash of the selection
  (`track::Hold::Within`), and is not held. An automation row's header holds
  its curve the same way, one kind of thing at a time
  (`Multitrack::press_curve_header`). *(Found 2026-12-27: a press on a group
  held every track in it, all drawn alike, and an automation row could not be
  held at all.)*
- **A switch says with its fill what it does, and with its border that there
  is something.** A track's `A` is filled while its automation rows are
  shown and bordered in its color while it has any, faintly while none of it
  is heard; an `E` is
  filled while the effects are heard and bordered while there are any
  (`track::draw_rung_toggle`). What is hidden, off or bypassed is still announced.
- **A policy the window shows is told to every verb it names.** The ripple is
  what closes up behind a delete or a cut, of a time range and of boxes alike
  (`area::delete`, `area::remove`); a delete of boxes closes only the time
  they leave empty and touches no box that was not held. *(Found 2026-12-27:
  the boxes' delete left its gap under every ripple.)*
- **A curve is armed apart from a recording.** The `W` of an automation row
  arms the curve: a hand on its control writes into it while the multitrack
  plays, with no track armed and no recording under way, and arming a track
  to record arms none of its curves (`MultitrackEditor::arm_curves`).
- **A size a hand changes has an edge to drag.** A track's row, an
  automation row and the headers' width are each dragged by the edge the eye
  sees, the gap beside it included, with the pointer saying so; a wheel with
  a modifier is a second way and never the only one. The width is the
  window's, kept with the multitrack's.
- **A track dropped among the rows lands where the rows around it say.**
  Right under a group's header, or between two of its tracks, it goes into
  that group; after a group's last track, among tracks no group holds or in
  the empty space under the stack, it comes out. A group dragged follows
  the same rule and carries what it holds, and a track added goes where it
  lands the same way (`routing::drop_row`, `routing::contain_by_place`). The
  window reports which track and where it was let go, never only the order,
  which two neighbours swapped leave the same whichever of them moved. *(Found 2026-12-12: a
  group dropped under the stack went into the last group, out of sight
  when that group was folded.)*
  A row made from a track's menu (*New Track*, *New Group*, *New Folder*,
  *Above* or *Below*) is instead at that track's level: above it, or below
  it and what it holds, in the group that holds it
  (`routing::place_beside`), since the menu names the track it is beside.
- **What the owner works out from a gesture is told with its answer.** A
  gesture the document takes as drawn is acknowledged and the view keeps
  its picture, but what the edit derives and no hand drew is sent back in
  the same answer: on a multitrack the strips, the curves, and what holds
  which track (`folders`, `folder_sums`, `boxless`), which a header dragged
  into a group or out of one changes by where it lands
  (`MultitrackEditor::derived`). *(Found 2026-12-12: a track dragged into a
  group showed on the group's row only after another action.)*

- **A widget is corrected with its own props, and only its own.** When a
  history step draws every widget of a window again, each one is answered
  with what it draws: the multitrack with the multitrack, its ruler with its
  cursor, a button of the transport row or of the close form with nothing.
  A view's props set on a control are not ignored -- `weight` is a place prop
  every widget takes -- so a toolbar answered as the multitrack grew to fill
  the window.

- **A box of samples is the audio editor's view of its take.** Each box in
  the multitrack draws its take through the view the audio editor draws a
  file with, placed in the box at the box's window onto the take (its
  start, its rate, its laps), so it zooms down to the samples and reads
  past its summary as that window does. A join is a take made of parts,
  drawn the same way. The multitrack draws only what is its own around the
  picture: the box's frame, fades and label, the curves, the
  selection and the cursor, over the picture.

- **A box read backwards mirrors what displays its take, never what
  annotates it.** The layers that are the take (its samples, its
  spectrogram, a measure's trace, a loudness curve) are its source read
  backwards, and each is turned on its own; what is written over them (a
  true-peak figure, a ruler, a read-out) is placed on the box and reads
  forwards, as the box's curves do. A layer that draws text puts it in an
  annotation drawn after the layers, never inside its own picture. Check
  it on a reversed box with every measure on, the loudness numbers
  included. *(Found 2026-12-07: a reversed box's captions were drawn as
  mirror writing.)*

- **A master wider than the device is heard whole through it.** Its
  channels are folded down to the device's outputs by the standard table
  the tracks' way into a narrower master uses, and only what is heard is
  folded: the master, its meters and a render keep every channel. Check it
  with a 5.1 master on a stereo device: the centre and the surrounds are
  heard, and a render writes six channels.

- **What plays goes on whole through a change of its effects or its width.**
  An effect put into a chain fades in and one taken out fades out; the first
  effect of a box, its last one gone, a pan or a stereo box that makes a mono
  track stereo change the nodes that play it, and no sample is missing or
  doubled between them. Check it by doing each over a steady sound, playing
  (`a_region_that_changes_readers_as_it_plays_is_heard_whole`).

- **A plugin is saved in the state it plays in.** What a plugin keeps
  besides its controls is read from the node that plays it at each save and
  each render, and is no edit: it moves no version, adds no entry and
  leaves nothing unsaved. A node made when the multitrack opens is given
  the state the file kept, once; a node seen before keeps its own. Check it
  by changing a setting inside a plugin's editor, saving, closing and
  opening the multitrack again, and rendering it.

- **A join sounds as its boxes did.** A box read backwards, at another
  speed or around a loop is rendered first, as it plays, and the join is
  one entry of the history once the render is written; the halves of a
  cut, in whatever direction and at whatever speed they read, are put back
  as the window they were and render nothing. Check it by joining a
  reversed box to a plain one and playing it, then undoing and redoing.

- **Four words, each its own question.** A **view** is one picture of an
  object on a lane (the waveform, the spectrogram). A **visualization layer** is
  a measure drawn inside one view, on that view's vertical (peak, RMS). An **edit layer** is a body a hand edits, superposed on a view in a
  pane (the take, the gain envelope); one is in hand at a time. Views are
  placed as **alternatives** in one lane, one shown at a time, or **stacked**
  in lanes of their own on one axis.
- **A view changes the picture, never the verbs.** The waveform, the
  spectrogram alone and the two stacked are pictures of one take, and every
  verb, key, tool and gesture does the same in each: select all, the ends, a
  delete, a sweep, a click. A view whose picture is not a summary (the
  spectrogram's columns) is still the take for whatever asks for one.
- **How a take is listened to is the window's, and changes nothing of it.**
  The gain and the speed beside the audio editor's clock (a client's
  `listening`) are the ear's: no edit, no step of the history, nothing a save,
  a render, a statistic or the meter reads. They hold for whatever file the
  window shows and go on over a file changed, a loop and an edit. The speed
  keeps the pitch, by the stretch the multitrack plays its boxes with, and the
  play cursor passes over the take as fast as it sounds. What plays goes on
  from where it is when either changes, with no gap and no click, and **a
  paused cursor does not move**. The gain follows the hand; the speed is the
  one the hand lets go at, or the wheel goes still at, and a figure typed is
  taken at Enter. *(Found 2026-12-26: the speed changed on every step of the
  knob, each a locate and a silence, and paused each converted a position the
  engine had not reached yet, so the cursor walked.)*
- **The three views are one button**, whose icon is the view shown and whose
  press is the next one; the View menu and the keys name each.
- **The defaults, not the limits.** The audio editor's menu superposes the
  edit layers (the envelope over the take) and the visualization layers of
  one quantity (RMS inside the peaks), and places the waveform and the
  spectrogram as alternatives (`view_wave`, `view_spectrogram`) or stacked
  (`view_both`) (`clausters_apps::audio::editor::Views`). The mechanism keeps
  every combination: a script still superposes a spectrogram and the traces
  in one view through `editor.layers`, as long as one quantity claims its
  vertical. A change between one lane and two
  redefines the window (`restructure`), and the host keeps the zoom, the
  selection and the layer in hand.

- **An edit replaces a picture whole, never from the left.** A take edited
  under the same buffer (a paste, a cut, an undo: the owner's `reload`) goes
  on being drawn as it was until the summary of the new take has come whole,
  and is then replaced at once, extent included. A view asks for a take's
  summary at the level its width resolves, once it has been drawn, so what an
  edit costs follows the window's width and not the take's length; zoomed
  past that level it asks a finer grid over what it shows, handed over whole
  too. A view that is not drawn (a window closed, a canvas off screen) asks
  for nothing.

- **The wheel goes to what is under the pointer, and out through what holds
  it, never across.** An element with a wheel of its own takes it, then the
  scrolled area it sits in, then the time axis of the view it is part of. A
  window's one time axis also claims its empty pixels (the gap between
  lanes, the slack under the last one, a margin), since there they are that
  axis, and a Shift+drag there pans it. A column beside the axis is not one
  of those pixels: an application's panels, a list and the inspector under
  it keep the wheel and the Shift+drag when they have nothing to scroll or
  are already at their end, and nothing else moves (`SoleAxis::reaches`, in
  the host's hit test). Check it on every application with a panel open and
  short enough to fit: the wheel over it, over its frames and over the gaps
  between its parts moves no axis. *(Found 2026-12-07: the wheel over the
  multitrack's panels, with nothing to scroll there, zoomed the tracks'
  time.)* While a menu is open it has the wheel wherever the pointer is, in
  another window too: nothing under it or beside it moves. And Ctrl with the
  wheel asks the window for a zoom only where the window has that verb.

- **A scrolled area that is moving keeps the wheel until it is still.** What
  its scroll brings under a pointer that has not moved (a fader, a knob, a
  list with rows of its own) was not pointed at: the notches that follow are
  the area's, at its end too, until the wheel has been still for a third of
  a second or the pointer goes elsewhere (`Scrolling`, in the host's wheel).
  *(Decided 2026-12-28: scrolling a mixer's strips turned the fader that came
  under the pointer.)*

- **What is lit under the pointer is what the pointer is over.** A row of
  a list or of the files panel, an option of a choice: the lit part moves
  with the pointer from one part to the next, and never stays where the
  pointer was, so the only rows that read as chosen are the ones selected.
  An element whose hover is finer than the whole widget says which part is
  lit (`Element::lit_part`), and the host repaints when that part changes,
  as it does when the widget under the pointer changes. *(Found
  2026-12-07: the row lit in the files panel stayed where the last repaint
  found the pointer, and beside the row selected two rows read as
  chosen.)*

- **What an edit makes is seen.** A track added, a folder made and the tracks
  an import lands on are brought into view in the window that made them,
  scrolling the least that shows one of them whole and not at all where one
  is already. A note the keys move past the pitches shown is followed the
  same way. What was held stays held, and another window over the same
  document stays where it was. *(Found 2026-12-23: with the window full,
  Add Track and an import changed nothing on screen.)*
- **Every scroll bar is the host's one bar.** Whatever scrolls -- a plane,
  the code, the post window, the documentation's page and its code blocks,
  a table, a list, a hover card -- shows `controls::ScrollBar`: its thumb is
  no shorter than a grip (`handle_grip`), its track is `scrollbar_w` thick,
  a press on the thumb holds it where it was taken, a press on the track
  brings the thumb's middle there first, and a drag moves the view as far as
  the thumb moves. The pointer over any bar is the arrow, answered by the
  host from the bars an element shows (`Element::bars`), never by the
  element. A list that scrolls makes room for its bar beside its rows, and
  says it holds more with the bar, not with an arrow of its own.
- **A scroll bar is over what it scrolls, what moves included.** A meter or a
  playhead that passes under a bar is seen through it, as a still picture is,
  and so is whatever is under the hand on a dock. The part of a bar over a
  live layer is drawn after that layer and the rest with the picture
  (`frame::standing`), each pixel once. Checked by
  `a_scroll_bar_stands_over_what_moves_under_it`.
- **A view on a time axis has a bar over its vertical, and its overview along
  its time.** What the wheel scrolls down a view (the tracks of a multitrack,
  the channel rows of a take, the pitches of a roll) shows the host's bar at
  its right edge while it holds more than it shows (`chrome::bars`), drawn
  over the view, which gives it no room of its own: a view is as wide with it
  as without. A vertical that is only zoomed, an amplitude, has none. The rows
  of a take have theirs under an envelope being drawn too. Fitting a
  multitrack leaves its last box clear of the bar, since its axis goes on past
  its contents; a take ends at its last sample. Across,
  the overview is the bar: it scrolls and zooms, and no second one is drawn
  under a window that hides it.

## The time axis

- **A take bounds its axis.** A group that holds a view of stored samples (a
  navigable, not live, `signal`: `OnAxis::bounds_axis`) navigates exactly the
  take's extent: zooming out stops at the take, and nothing else on the axis
  lengthens it. A curve over the take (the gain envelope), a
  marker list are read *on* that axis. A shortened take shortens the axis
  even where a curve's points still reach past it.
- **A step of the vertical zoom leaves what is worked on where it is**: the
  track held, or the held box's, where it is in view, and else the middle of
  the view; over frequencies the band selected, else the low end of a linear
  scale, where it is in view. Zoom to Fit takes back what the steps made, the automation rows'
  heights included.
- **The views of one take show the same channels.** Scrolling the channels of
  the waveform scrolls the spectrogram's, one put in beside the other begins
  where it stands, and a panel shown or hidden moves neither
  (`Host::share_channels`).
- **Zoom to Fit shows what is there, on both axes.** The time from the
  start to the end of what a view holds, its own extent and not that of
  what it shows inside: a multitrack spans its boxes, and a box's take,
  whole, does not lengthen it (`Host::set_take_total` keeps the extent an
  element states). A view whose vertical is its rows fits them to the
  height it is drawn in (`Element::fit_rows`), and one whose range is far
  wider than what it holds (a roll's keys) goes to what shows it, as it
  opens (`Element::fitted_y`). *(Found 2026-12-10: each
  box's source registered as the multitrack's extent, and Zoom to Fit
  showed three times the boxes' length and left the tracks as tall as
  they were.)*
- **A time in a field is written as the window's ruler counts.** An
  inspector, a marker's card and a form name their window's time ruler, so
  bars and beats, seconds, samples or timecode are typed and read there in
  the unit chosen under View > Ruler, and change with it; an application
  states no unit of its own and rounds no time. A place counts from one, and
  a length from zero over the bars it covers where it lies. The field is as
  wide at any tempo and in any meter, so a tempo moves nothing beside it.
- **A tempo change keeps the music where it was.** The position cursor stays
  on its beat, in the clock, on the line and in the editor alike, and the
  transport stands there. The boxes it moves are settled as an edit of boxes
  is: those it brings together are crossfaded by the overlap policy and their
  curves follow, but nothing is cut, since nobody put one box over another. A
  change of the tempo or the meter moved onto another of its kind is refused:
  replacing it would lose it without a word.
- **The clock and the selection's figures are the axis' own marks.** The
  toolbar of a window with a time ruler has the play cursor beside the
  transport and the selection's start, end and length at its far end
  (`clausters_apps::times`), in the ruler's unit. The host keeps them, so an
  application writes none; a time typed is the ruler's own locate or range
  and is answered as that gesture is, while it plays too. With nothing
  selected the edges stand at the position cursor and the length is zero, and
  a length typed selects from there. An edge that passes the other carries it.
- **A view that follows the cursor is moved by the host, and a hand takes
  it back.** View > Follow states on a window's time ruler how the group's
  view follows the play cursor (`follow`: off, a page at a time, or
  continuously with the cursor at the middle), and the host moves the view
  from the transport on each tick (`Host::follow_heads`), so no message
  crosses a frame; each frame moves it again with the clock it draws the
  cursor by (`Host::follow_frame`), so a continuous follow keeps the cursor
  at the middle: moved only on the tick, a frame drawn between two ticks
  showed the cursor run on past the middle and jump back with the next. A
  zoom keeps it: the play cursor stays where it stands on screen (at the
  middle, or where it was on the page; inside the axis at its ends), and
  the follow goes on over the new length, so the mode View > Follow ticks
  is always the one the view keeps. **While it plays, only a hand down holds
  it**: a press on what the group shows (a drag on the ruler, a pan, an
  edit) holds the view while the button is down, so what it drags does not
  slide under it, and as it comes up the view follows again; a wheel, a
  key or a view an owner states again are followed over at the next tick
  (`Host::hold_follow_under`, `Host::let_go_follows`). A hold that outlived
  the hand left the menu ticking a mode the view no longer did. *(Found
  2026-12-18 with a zoom and 2026-12-20 with a drag on the ruler: each
  left View > Follow ticked over a view that had stopped following.)*
  **It follows only while the transport plays**: stopped, a mode chosen, a
  zoom to everything and a scroll leave the view where they put it, with the
  cursor in it or not, and a locate moves it once at most, by the next rule.
  The host asks whether the transport runs
  (`HeadClocks::runs`) and never whether it has a position, which it always
  has. *(Found 2026-12-23: a stopped window went back to the cursor as soon as
  a hand let go of the overview, and Zoom to Fit showed half of it past the
  end.)* The view the pass left is told once, when it stops. It is window
  state: two windows over one take each follow their own axis, and nothing
  of it is recorded.
- **The view goes to the position cursor where anything but the pointer on
  the view puts it.** Go to start and Go to end, by a button, a menu or a
  key, a time typed in the clock or in the selection's figures, a marker or a
  change chosen by its name, a script's `locate`: where the place is out of
  sight the view moves to it at the zoom it has, with a quarter of the view
  before it, and where it is in sight nothing moves. A click, a sweep, an
  edit that lands and a step of the history put the cursor and leave the view.
  It is a preference of each application (`cursor_in_view`, on at first), read
  by the host as it puts the cursor (`Host::cursor_in_view`), so no window
  states it and no application moves its own view: an application that puts
  the cursor itself says where (the `placed` effect), and the host draws it
  there and shows it, on a time axis or on a page through the plane it lies
  in (`Element::time_place`). It is not View > Follow, which is the play
  cursor's and moves the view only while the transport plays. Checked by
  `the_view_goes_to_a_cursor_no_hand_on_the_view_put` and
  `a_page_is_scrolled_to_a_cursor_put_out_of_sight`.
- **The overview shows all there is, and its rectangle is the view.** The
  strip over a window's ruler (over the take, in the audio editor) draws
  everything on the time axis and a rectangle over the part the views show.
  It holds no view of its own: a scroll, a zoom, a page turned by the follow
  and a drag of the rectangle are one move of the window's axis, wherever
  they are made. A press that moves it records nothing and puts no cursor.
  It is as long as what the window holds, or as far as the view reaches where
  that is further. Every view it is over gives it a picture, whatever the
  view shows itself: a take shown only as a spectrogram is still its envelope
  there. An edge of the rectangle can be held where the strip ends too,
  beside a panel's divider. View > Overview shows it or hides it, the
  window's own: shown at first over a take, and hidden over a multitrack and a
  roll. A window with no chrome or no file has none.
- **What is drawn of the grid is the grid.** The bar lines and the steps down
  the multitrack and the roll, the bars the ruler numbers and where a hand's
  edits land are one count (`BeatGrid`): from the start of each bar, through
  the tempo map. Lines thin out as the view goes out, by its zoom alone and
  never by where it stands, so one scrolled is the same picture moved, and a
  snap keeps the step that is not drawn. They are under what the view holds,
  and View > Grid lines is the window's own, on at first.
- **The changes on the ruler are the Tempo and Meter panel's list**, the same
  rows in the same order. A hand on a tag asks what the panel asks, by the
  panel's verbs, and the change moves from where it was taken, not to the
  pointer. The ruler settles nothing: a tempo lands on the grid while snapping
  is on and a meter on a bar, and one that is refused, or let go where it
  stood, is drawn back.
- **The overview stands over the view's body, as a scroll bar does**, and never
  over the headers of the tracks or a roll's keys, so with everything in view
  what it draws is right over what the view draws (`layout::overview_at`). The
  wheel over it is the view's own zoom, about the place of the strip under the
  pointer (`Overview::aim`); off the rectangle the view goes there first, as a
  press does. **Near an end of the strip the view is held against that end**,
  both ways, so no sliver is left out that a hand cannot point at: zooming in
  it is the pointer that is near it, zooming out the rectangle's edge. A
  multitrack and a roll go on past their contents, and there the strip is as
  long as the view: while the pointer is on it its scale stays
  (`timeline::Reach`), or each notch would move what is under the pointer.
- **An edit does not zoom.** A take's first picture fits its view; a take
  that changes length under a view already drawn (a paste, a cut, an undo)
  keeps the window's length, as a drag does, and only re-clamps it
  (`Host::set_take_total`). A list's length is registered as the list is set,
  before its picture is read, so a view set in the same answer stands, and it
  is the list's length that the axis keeps: the picture of the take before an
  edit, drawn until the new one has come, never registers its own. The editor
  holds the same window the host draws (`AudioEditor::keep_on_take`), so what
  answers later, a copy or a measure, moves no view.
- **A paste lands at its end and is shown whole.** The position cursor, and
  the play cursor with it, goes to the end of what a paste put in; where that
  runs past what the view shows, the view opens out until the pasted span is
  inside, and a paste inside the view moves nothing of it. A paste asked past
  the end goes in at the end, and the view is opened from there.
- **A script's cursor and span are the window's.** A client's `locate` and
  `span` leave the window drawing the cursor and the selection the editor
  holds, as a click and a sweep do, so a paste from the keyboard lands where
  the script put the cursor.
- **A history step keeps the cursor on the take.** An undo or a redo that
  shortens the take under the position cursor or a selection puts them at its
  new end, and the window is told so with the restored list.
- **Undo and redo in a plugin's window are the window's that hears it.** What
  the plugin's editor moves is an edit of the multitrack or of the audio
  editor, so Ctrl+Z and Ctrl+Shift+Z step that history, and the plugin does not
  get them. *(Found 2026-12-10: the keys went to the plugin, which did nothing
  with them.)* Checked by `a_plugins_own_editor_moves_its_effects_parameter`
  and, with the keys pressed, by the by-hand tests of the plugin's editors.
- **An undo or a redo touches neither the cursor nor the selection.** Both stay
  as they are when the step is asked, whatever they were when the edit was
  made, and so does a region of the spectrum, the play cursor and a pause: a
  play after the step goes on from where the pause was. Only a step that moves
  the take's time (a cut or a paste taken back or done again) carries them, so
  that each stays on the frames it was on: a cursor at the end of a paste is at
  the paste's position once it is undone, and what stood after a cut is later
  by what comes back. A cut taken back with nothing selected selects what it
  had taken. *(Found 2026-11-26: undoing pastes left the cursor at the end of
  each undone paste, further from the audio it had been placed on with every
  step. Found 2026-12-26: each half of an entry then said a cursor and a
  selection of its own, so an undo put back those of the edit over the ones
  just made, or none, and ended a pause.)* **A selection a step made lasts until
  the next step**, which has its own or none; edited, it is the hand's and
  stays. *(Found 2026-12-27: a second undo left what the first had selected over
  an edit it had nothing to do with.)*
- **A pan or a zoom draws from what is held, never from nothing.** A view
  zoomed past its take's summary holds a finer summary, or the samples, over
  what it shows and half a view past either edge, and asks for the next span
  once it comes within a quarter of a view of what it holds; a grid on its way
  that still covers the view is let land rather than asked again. Zoomed in
  past the grid it holds, it draws from that grid until a finer one comes,
  never from the coarser summary under it. Samples are drawn one by one only
  where the run held covers the view; beyond a run there are no zeros to draw.
  A take of hours is addressed by frames past what an `int32` counts, as longs
  on the wire.
- **A spectrogram of a list holds the whole take under the span shown.**
  It is asked of the list in tiles, stretches of columns of a quarter of
  the bins: the ones the view shows, at about a column to the pixel, and the
  whole take coarse. A view draws each pixel from the finest it holds there,
  so a zoom out, or a pan past what is held, shows the whole take coarser at
  once and never stretches the last column over the rest. What is on
  screen is asked first and then half a view past either edge, and each tile
  is drawn as it comes. **What a view does not show is not analyzed, sent or
  uploaded for it**: a vertical zoom asks for the bins it shows, a pan for
  the tiles it uncovers and nothing for the ones it was over a moment ago,
  and an ask the view has moved away from is let go at its next answer, what
  came of it kept.
  The whole take, analyzed as the file's spectral summary, is read
  from the summary. The audio editor's views keep their analysis: the first
  time a view asks for an analysis, each file's summary of it is made beside
  the peaks, and every ask after it is read from that summary; a
  multitrack's boxes keep theirs the same way, and a window composed again
  asks for nothing it had drawn. A view of a few seconds is analyzed
  meanwhile, and one that shows much of the take waits for the summary. The summary is deleted with the peaks. **A view
  with nothing to show yet** (opened, or turned to the spectrogram) draws a
  bar of how far its columns or the summary they wait for have got, never
  an empty picture; once it has a picture, what comes after is made behind
  it. The bar counts the summaries of all the files its own list reads and
  only goes forward: another view's file moves nothing of it, and a view that
  moves while it waits goes on from where it was. After an edit the whole take is asked again first,
  at the length the take has now, and the picture before the edit is drawn
  only where its columns reach. After a change of analysis (a window, an
  overlap, a shape) the span shown is asked first, and the whole take only
  when a view shows it, unless the summary answers it; an ask of the
  analysis before is let go at its next answer, so changing a setting many
  times analyzes only the last. Going back to one of the last two analyses
  left draws the tiles it had at once and asks nothing for them;
  an edit keeps none of them.
- **A play is drawn from its first block.** What a run sends the engine (a
  play, a stop, a locate) is taken at the engine's next block, after the
  window has heard the run end, so a window keeps its playheads' tick for a
  settling after each answer of its application rather than read the
  transport once and sleep (`Host::settle_window`). **The settling ends on
  the engine's clock, not the wall's**: once a block that started after the
  answer has been processed and a frame read after it has been drawn, or
  after two seconds of an engine that processes nothing. Measured in wall
  time, a page whose thread was busy past it read the transport before a
  locate was taken and never again, and the play cursor stood where it was
  after a back to start.
- **A playing window draws what moves, not the window.** A frame asked for
  by a playhead, a meter or a live reading copies the picture kept under
  the live layers and draws them over it, antialiased as a whole frame
  draws them, so the work of a playing window does not grow with its size or
  with what its views show. The picture is drawn again only when a whole
  frame changes it.
- **A redefine keeps what has not changed.** A window redefined in place (a
  panel shown or hidden beside a view) keeps the pictures of every view that
  reads the buffer it read: the view does not empty and is not asked for
  again, and the fetch the new tree makes lands in the picture on screen,
  without counting as an edit of the take. It keeps its place in the dock
  the same way: a window whose menu the dock's bar shows goes on showing it
  there and draws no bar of its own, not even for a frame, and the dock's
  bar shows the menu as the new tree has it. A multitrack's boxes are such
  views: a window its owner composes again (an effect bypassed, a strip
  added) keeps every take its boxes drew. *(Found 2026-12-10: the boxes
  went empty for a moment on every bypass, the multitrack element built
  anew with none of its takes until each was read again.)* What a hand made
  of a view's own state is kept too: the multitrack's rows stay as tall as
  the reader left them, and its stack where it was scrolled, whatever panel
  is shown or hidden beside it (`Element::carry_view`). *(Found 2026-12-11:
  View > Mixer took every track back to the height its payload states.)*
  The one thing that moves it is a track made past its edge.
  And what the window's owner says of a view is said the same in the tree
  it composes and in every correction: one list of the props that are the
  window's and not the document's (the folders folded, how a box of
  samples is drawn, the time range), read by both. *(Found 2026-12-17:
  View > Mixer took the fold toggles off every group and folder, the
  window composed again without the `folded` the corrections carried.)*
- **A panel whose rows moved is composed again, whatever moved them.** A
  correction carries a value; a row (a strip, a send, a section, an effect
  of the chain shown, a chain the chooser offers) is a widget, and no
  correction adds or takes one. So a hand, a script's edit and an undo or
  a redo that changes what a shown panel's rows are have the window
  composed again (`MultitrackEditor::panels_layout`). *(Found 2026-12-10:
  an insert undone left its effect listed in the effects' panel, which
  then offered its editor and its pages for an effect no longer there.)*
- **Every application's window asks before a close loses its work**, by
  one reading (`closing::window_asks`): it asks where it holds its work
  alone and has its close form, whichever way it is closed (its own close,
  its tab, its page's cross, a quit). The host writes that reading on every
  application's window it draws, so no application leaves it out; the roll
  did, and the cross of its page closed it unasked.
- **A close gives up the edit still being made, unasked.** What is not in the
  document yet is no work it holds, so a file with nothing else to save closes
  at once; a save given up leaves the file it was writing over whole, and one
  that lands while the form is up closes the window, with nothing left to ask.
  A recording is the exception, since nobody can make it again: it is taken in
  first ("A recording ends before its document is left").
- **The dock's bar shows an application's menu, never its tools.** On an
  application's page the bar shows that application's menu in place of its
  own, and the tools that are entries of its own menu (the code editor's
  evaluate, interrupt and restart) are put away until its own menu is shown
  again; the buttons that open an application stay on every page. A verb
  asked of the bar is still the bar's: it is read in the bar's own menu,
  never at the same place of the menu it shows, which is another verb of
  another window.
- **A spectrogram shows only magnitudes the analysis measured.** A pixel
  inside one bin or one column shows that value, so a bin taller than a pixel
  is a block as tall as its band and a column wider than a pixel a block as
  wide as its hop; a pixel over several columns shows their mean power,
  and one over several bins the largest of them, so the same sound reads
  as loud zoomed in and out and a tone narrower than a pixel stays lit.
  Nothing is
  interpolated between two values unless the view asks to be drawn smooth
  (`interpolate`), a look the settings offer beside the colours and the
  range of levels they span. No column is finer than the hop between
  the analysis's windows, so a zoom past it draws the same windows wider and
  analyzes nothing; and a column is drawn centred on the windows it was
  measured from, so a click lights the block it is in. Nothing lies before
  a take's start or past its end, so the first and last columns reach the
  edges rather than leaving half a window dark there.
- **A list's spectrogram is its columns, wherever the host runs.** A file is
  a list whether or not its segments are mapped (in a page they are not), so
  its texture is asked of the list as columns and never analyzed from
  samples the view read back for its trace. Reading a run back to analyze it
  is for a server buffer drawn from its summary, which has no columns to
  ask.
- **A view switch draws what the other view left.** Moving between the
  waveform and the spectrogram keeps both pictures of a take: the summary
  with the finer grid a zoom grew in it, and the columns, whole take and
  span. Switching back draws what was held at once, at the zoom the window
  has, and only a picture never resolved is asked for; an edit made while
  the other view is shown forgets the hidden summary, which is of the take
  as it was. A hidden waveform that let its samples go counts no channels,
  so the spectrogram shown instead is ruled one row a channel.
- **A time is never narrowed.** A group holds its times as NTP ticks
  (`clausters_core::timing::time::Time`, an `i64` of 2^-32 s) at the rate its
  members speak; on the wire a whole frame crosses as an `int64` and a
  window's edge as a double, never as a float or an `int32`; and a time
  becomes a pixel only as a difference from the view's left edge, taken
  before anything is narrowed to the `f32` the GPU draws with. A float
  holds a whole frame only up to 2^24 of them, under six minutes at 48 kHz.
- **An authoring surface has headroom.** A group with no take and a surface
  written into (a multitrack's lanes, a roll, a pane of curves alone)
  navigates past its content (`Host::NAV_HEADROOM`) and, empty, over a grid
  (`EMPTY_BEATS` of its tempo), so there is somewhere to draw or drop into.
  It reaches the position cursor and the selection however far they are put,
  so a time typed past all of it is shown.
  The two never mix: a take's presence removes the headroom.
- **A live view slides.** A view of a bus (a retained scope, a recording)
  bounds nothing and refits only while nobody has navigated it.

## The vertical axis

- **The vertical is the view's, never the group's.** A take's amplitude
  window (`y_start`/`y_len`) is its own: a linked view shares time, not
  height. The wheel over a take's ruler zooms the amplitude about its centre,
  and a drag there pans it.
- **The vertical is in the units, and at the zoom, of the one layer that
  claims it.** Two quantities over one body are never ruled together: in a
  signal's stack the layer on the axis claims it (a spectrogram in hertz, the
  traces in their value), and in a pane the body in hand rules the gutter
  (`host::layers::child_rules_y`), the take's amplitude or the envelope's gain.
  Each quantity keeps its own window (`EditorProps::measure_y`): a frequency
  axis opens no further than Nyquist, an amplitude past full scale, and
  switching the view back finds each where it was left.
- **Every row-relative question asks one layout.** A stacked view's rows are
  `host::bands::Lanes`: the even split by default, folded channels as strips a
  control tall, a floor of three controls an open row is never thinned past,
  and a scroll when the floor does not fit. Drawing, the ruler, the
  spectrogram's viewports, the cursor readout, a value-restricted sweep, a held
  sample and a zoom's anchor all read it, so none of them can disagree.
  Each row is ruled on its own, and **an edge two rows share is ruled once**:
  a label that cannot keep half the clear space between labels from it is
  dropped and its tick stays, so the labels of two rows keep the space the
  labels of one row keep (`ruler::label_tops`). A label is centred on its
  tick, and one the end of its row pushes onto the next is dropped too.
- **Numbers one over the other are one column.** The labels of a ruler beside
  a view, a meter's and a fader's ladder among them, are written against the
  right edge of a column as wide as the widest, on whichever side the strip
  stands, with a sign's room kept where the scale has negative numbers
  (`ruler::draw`, `Scale::signed`): units stand under units and a sign never
  moves the digits. **A number alone that changes in place follows the same
  rule**: a sign is as wide as a digit (`Family::Figures`), a value centered
  under a dial or in a meter keeps its digits centered with the sign outside
  them (`font::centered`), and one said beside others is padded to the widest
  it gets (`font::padded`). *(Asked by the user 2026-12-26: in the audio
  editor's value ruler the negative numbers stood a place to the right of the
  positive ones.)*
- **A value ruler is an edge of the view it rules**: nothing stands between
  them, and what is beside it keeps its own margin.
- **A row's height is a length, so it is logical.** A track's or an
  automation row's `height`, the gap between rows, the floor and ceiling a hand
  zooms one between and the stack's scroll are kept as the wire states them and
  resolved at the window's scale only where a picture or a hit test reads them
  (`Multitrack::stack`, the roll's automation rows), so a track is as tall
  beside its header at every density, and a hand's drag is made logical before
  it changes one. A row taken out keeps the height a hand gave it, so an
  undo brings it back as tall as it was.
- **A click on what is drawn over a box is a click on the box.** The line of
  its level, its fades and its curves take a drag, and a press that moves
  none of them selects the box, as anywhere on it, with Shift and with Ctrl
  too where the line has no use for the key.
- **A box's rows are its view's rows, with no scroll.** A box of samples lays
  its channels out by the audio editor's own layout (`Lanes::placed`): the
  view's folds and strips, an open row never thinner than one control, and no
  scroll, since the stack the box sits on is what scrolls. A take whose
  channels do not fit at that floor is drawn overlaid on one row, every
  channel still in it, and pulling the track's edge gives the rows back; a
  spectrogram, which cannot be overlaid, shares the box evenly instead.
  **Overlaid, the rows are one row as tall as the box**, with none of the
  view's floor, scroll or folds, which are its stacked rows'. *(Found
  2026-12-17: a group's row made shorter than the view's floor drew its
  samples in a row taller than itself, cut at its edges.)*
- **A box is drawn at the level it plays, and a group's row at what reaches
  it.** A box's samples are drawn times its gain, read per column: its
  level and the curve over its gain scale them, and under a fade only what
  the fade leaves is drawn, nothing of what it takes away; a box of notes is
  veiled, translucent, over its fades, so its notes stay in sight. Where two
  boxes cross, the contents of both are drawn after the ground of both, and a
  box's fade greys its own notes and nothing of the other's. A
  group's row is one signal, a row per channel, each the sum of the
  columns of what reaches that channel at their gains, their tracks'
  faders and their sends' levels, a group that reaches it counted as its own
  sum, read once a frame. What reaches it is what the routing says
  (`routing::reaching`, the `reaching` prop), an output or a send, and never
  what the group holds; where
  many parts meet, the sum is kept between frames by level of the pyramid
  and refilled only where its parts changed. **A draw never fills it**: what
  it does not find kept it draws from the parts, as with nothing kept, and
  the window sums that after the frame, a slice at a time while its loop
  waits, so no draw costs more for the keeping. **A group is not a folder**: its row shows, holds and edits no box, and
  draws nothing of the samples but the sum. Neither costs a read the
  picture did not already make. *(Found 2026-12-17: a held box drawn over
  the sum, and a fade's greyed samples under what it leaves, gave a row
  several waveforms and no way to tell which one was heard.)*
- **A row's sum measured is true or is not shown.** The sum of a group or a
  folder is drawn from the peaks of its boxes, greyed, or, once measured, from a
  render of what reaches it, in the ink of a take. The render is drawn only
  while the multitrack says what it was made from (`render::measured` answers
  the same job): any edit that changes the sum puts the added peaks back, and
  one that does not (a name, a marker, a track elsewhere) leaves it. Which of
  its two views a row shows, and whether its sum is measured, are the window's.
- **A group's sum and a folder's minimap show what sounds.** What does not
  sound -- a track muted, a box muted, a solo elsewhere, a folder or a VCA
  muted over a track -- is left out of a group's sum and greyed on a
  folder's minimap, by the document's one rule (`nodes::silent`, the
  `silent` prop). A row does not read its own silence: a muted group still
  shows what it holds, its header saying it is muted. What changes in time
  (a curve over a mute, an effect) is not read. A box muted is drawn greyed
  on its own track, with a red `M` before its name; a track muted is its
  header's to show, and its boxes are drawn as they are.
- **One object, one colour.** The channels of a take stacked in rows are drawn
  in one colour, since colours of their own read as separate tracks; only
  channels overlaid on one row are told apart by colour.
- **Where the rows overflow, the plain wheel over the ruler scrolls them** and
  Ctrl zooms the amplitude, as a roll's keyboard gutter scrolls its octaves.
  Where they fit, the wheel zooms as it always did.
- **A column of headers is a vertical strip, and the plain wheel over it
  scrolls the rows it heads**: the multitrack's track headers scroll the
  tracks, as the ruler of a stacked view scrolls its rows; over the content
  the wheel keeps the time axis's. *(Found 2026-12-10: the wheel over the
  headers zoomed the time, and a track pushed under the mixer could not be
  reached.)*
  Over the headers Ctrl and the wheel zoom every row at once, by one factor,
  held where a row would pass its floor or its ceiling so the rows keep their
  proportions, and the place under the pointer stays under it
  (`Multitrack::scale_rows_about`); one row alone is sized by dragging
  the bottom edge of its header. Over the content the wheel is never the
  rows'.
- **A number of a time ruler is part of the axis**: as the view moves, one
  the strip's end crosses is cut there, and comes in and goes out with its
  tick. It is held inside only at the axis' own ends, the start and the end
  of a take (`ruler::Ruler::over_axis`), never at the view's, where it would
  appear at once and be pushed along.
- **Shift turns the wheel sideways over a time axis**: over any view with
  one (a multitrack's tracks, a roll, a take) the plain wheel zooms the
  time and Shift scrolls it, as Shift scrolls a plane sideways
  (`Gestures::wheel`). *(Asked 2026-12-12: Shift and the wheel over the
  tracks scrolled the stack, and Ctrl resized a row there.)*

## State, history and verbs

- **Which curves of a multitrack are shown and which tracks are hidden are the
  document's**, so showing one is an edit that an undo puts back: they are part
  of opening it again as it was left (`docs/decisions/apps.md`, "A track hidden
  is the document's"). What else a view shows is the window's, and no history
  has it. A control's reading says what it shows and never the name of a mode:
  the `A` of a header reads *Curves shown* or *Curves hidden*, since *Automation
  off* is the mode in which no curve plays.
- **A preference is in force as it is chosen.** What a reader chooses in
  File > Preferences... is each application's own (the audio editor's, the
  multitrack's, the notes editor's, the score editor's; the window shows
  only the sections of the application it was opened from), and it moves
  every window of that application open then, through the verb its menu
  or its panel would use (`clausters_apps::editing::preferences::applied`, so
  the window is drawn and its menus tick what it now does), and every
  window opened after starts with it. A window's View menu changes that
  window alone, until the preference is chosen again; what a document
  keeps goes over the preference as it opens, and what a script asks as it
  opens one over both (`clausters_apps::preferences`). It is no history
  and no document's. *(Found 2026-12-20: a preference reached only the
  windows opened after it, so turning the RMS level off did nothing to the
  editor it was chosen over.)* The space bar's is in force through the key
  table rather than a verb, since it is the hand's: where it pauses, the menus, the tips
  and the key sheet show the space beside Pause, and a `play` the reader
  binds in `[gui.keys]` stands over it. A panel of settings (the
  spectrogram's, a roll's display) ends with "Use as default", which makes
  what it shows the preference.
- **The engine every application plays on is configured in all of them, and a
  change boots it again.** The Audio engine section of Preferences is one, whichever
  application it was opened from. A choice is in force, and kept, only once
  the engine runs so; one the device does not take leaves the engine as it was
  and says why in the section, and so does one made while something records,
  which nothing interrupts. Every window goes on from where it was, at the
  same second: what played is paused, and its position, its loop, its takes
  and its tracks are the same. It is no history. At the start alone, what the
  device does not have gives way to the machine's own. Its sizes (buffers,
  nodes) are the next start's: a client of the engine holds ids of them.
- **An audio device lost is said, and another plays.** The engine goes on over
  the device chosen where it is there again, or the system's default, and every
  window of the applications says so; with none left each says "no audio
  device", and the engine is opened again once the preferences find one. What
  played is paused where it was, as by a change of the engine. **What was being
  recorded is kept**: the recording ends there, and what came in is a take on
  its track. What was chosen stays chosen.
- **A take there are no buffers for is said**, once, in its window, with where
  more are chosen; the rest plays.
- **What the engine has no room for is left out whole, and said.** A document
  may hold more tracks, effects and sends than the engine has buses or nodes
  for. What there is room for sounds as it should; a track or an effect there
  is none for is not made at all, never made with a bus missing; the edit
  stands, and the status line says what ran out, once. Once something is taken
  out, and nothing plays, what was left out is made with the rest. *(Found
  2027-01-01: past forty tracks with a program attached, every later change
  of the multitrack was dropped in silence, whatever it was about.)*
- **A status bar says the server its window plays on.** An application's says
  the applications' engine (its rate, its load, its synths), whichever server
  a script is attached to and with none; a dock's footer says the one of the
  pane it speaks for (`Host::player_of`).
- **What a control shows is the hand's while a hand is on it, then the
  bus's that drives it, then what its owner last stated**, and no writer is
  turned away: each writes its own layer and the first there is shows
  (`clausters_editing::parameter`; `docs/gui-protocol.md`, "Answering an
  event"). So a control stands where the hand is however slow its
  application; an answer to an old step, an undo or another window's edit
  that lands in the middle of a drag shows as the hand leaves; and a
  control over a curve goes back to the curve with no flicker. An
  application slower than the pointer is handed only the newest value of
  each parameter waiting for it, whatever made it (a drag, the wheel, a
  key), and every act (a click, a let-go, a verb) in its order. *(Found
  2026-12-19: every fader and knob of the mixer jumped under the hand, back
  to where it had been an answer ago, and the sound trailed it by the queue
  of steps; and a correction in the middle of a drag could be lost for
  good.)*
- **What a hand holds of a list, it holds by what it is**: a box, a note, a
  point, a marker or a section in the hand is the same one when its owner
  states the list again in the middle of the gesture, in another order, with
  more of them or fewer (`host::held`). It is drawn where the hand has it and
  everything else as stated; what the hand left stands until the answer; and
  where what it holds is gone the gesture ends and the status bar says so. A
  selection is found again the same way, and the card open over a marker or
  a section gives what it says to the one it was opened over, found by what
  it was, or to none where it is gone.
  *(Found 2026-12-19: a key held while a roll recorded lost its note at the
  first answer, and kept the length of one step; a name being typed over a
  marker closed at any edit.)*
- **An application answers every report with what it left**: one that
  moved nothing, or that it refused, is told the panels' values as they
  stand, since an answer that says no value took the one reported
  (`MultitrackEditor::landed`).
- **A script's edit corrects every panel the window composed**, as a
  history step does: the views, and the mixer, the inspector and the
  effects panel beside them, each told what the edit moved (the host's
  resync asks the editor's, not each widget's own props); and one that
  adds a strip, a send or a group composes the window again. A fader a
  script moved drawn where it was is how this was found, by a check of the
  mixer.
- **Whatever a script moves, every window is told the version it left**:
  an edit, a step of the history, in any application, whether its answer
  says anything or not, and a window opened after it draws the same
  version. So a gesture made after a script's undo is applied and never
  refused as overtaken; only one already in flight when the script moved
  the document is. A script's undo, which answers nothing of its own,
  left the host one version behind, and a cut after it was refused once,
  which is how this was found.
- **A script's open is answered once the file is open**, not when the
  window appears: what the open reads into the engine is read, so the
  script's next call (a process, a save) acts on the file instead of being
  refused for work pending on it. An audio editor opened over a mixdown
  and processed on the next line is how this was found.
- **A script's step is answered once the work it started has landed, and
  a refused one says why.** A verb, a hand or a key a script plays on an
  application's window returns when what it asked for is in, renders and
  all, so the next line finds the file free: a cut after a reverse cuts the
  reversed take. A verb the window refuses (not available now, no such
  verb, its owner's reason) raises that reason, the one its status bar
  shows, instead of answering as if it were done. A cut on the line after
  a reverse was refused for the reverse's pending render while the script
  was told it had cut, which is how this was found.
- **An edit's policy is an argument of the verb, never a field of the
  edit.** What a delete closes up, what an overlap does, whether automation
  follows and what a paste does to what is under it are passed to the verb
  that produces the edits, which states every change they cause; the edits
  themselves carry none, so an undo puts back exactly what was there. A
  window keeps the policies it passes as window state, which no history
  records; one that is a default of the document (whether an overlap
  crossfades) is an edit of the document.
- **An edit of boxes changes the tracks it reaches.** A box moved, trimmed
  or faded writes the crossfades of its track, and of the one it went to,
  and no fade on another. A crossfade's length is the overlap's and its shape
  is each fade's own, which no move changes. Whatever an overlap is told to do,
  and whichever verb moved an edge (a cut, a trim, a stretch, a delete of time),
  a crossfade whose overlap is gone goes with it: the policy says only whether
  new ones are made. One owner, `area::stated` and `area::settle`.
- **A crossfade is heard between two boxes that sound.** With one of them muted
  the other has the default edge there, drawn and heard, and nothing is written:
  an unmute gives the crossfade back whatever was edited meanwhile, and an
  overlap made over a muted box is crossfaded for when it sounds. One owner,
  `TakeLane::edges`.
- **A box's pan is heard on any track.** A track whose boxes are all mono plays
  two channels while one of them is panned, that one by the pan's law and the
  others at its centre, so nothing else in the track changes level
  (`read::played_width`). What the track records stays as wide as what it
  holds.
- **A snapshot is of values and not of the routing.** A recall leaves an output,
  a send's tap and a meter's point where they are.
- **A cut inside a fade makes new ones.** The half the fade is on keeps it, as
  long as the half beside the edge of the cut and its own from there on; the two
  edges of the cut take the multitrack's default, whole; and the box that crossfaded with the one cut keeps its
  fade, since a cut moves nothing. Anywhere else the halves meet in butt edges
  and the cut is not heard; the butt edge is the two halves' together, so once
  one of them is removed, moved away or reads another part, the other has the
  default's edge again, or the crossfade of what it now overlaps (`Fade::cut`). A box of notes plays the notes that start in it, so
  one the cut falls inside of ends at the cut. One rule for every way of cutting
  (`clausters_document::multitrack::edit::cut_fades`). *(Decided 2026-12-23.)*
- **The automatic fades are the multitrack's default** (`Defaults::fade`), which
  Edit > Automatic fades turns off and on as an edit. The preference is what a
  new multitrack starts with: one already open with work in it keeps its own,
  since it is the document's, turned off and on again too
  (`Defaults::fade_kept`).
- **An edit of a sequence corrects the windows that show it**, the rolls and
  pages over it and the multitracks with a box of it, made by a hand or by a
  script, and no window over anything else.
- **A window is found as it was left, and what is kept is declared.** Each
  element names the props of its state that a later run finds
  (`Element::kept`), each window the widgets whose state it keeps
  (`remember`) and with which layer, and no store names a field: an element
  added to an application is kept by declaring it, with nothing written
  anywhere else. Three layers keep it. **The application's** (a panel
  folded, its width and scroll, a divider) is the same for every document,
  kept by the host under the window's key. **The document's** (the view of
  what the window works on: its zoom, its scroll) goes with the document:
  in its file where the format has room for it (the multitrack's view), and
  by the project, by the file's path, where it has none (a sound file, a
  symbolic score, a sequence). **The project's** is the applications'
  windows open over it and what each program keeps of it (the code
  editor's files and arrangement), among the user's data by the project's
  folder, never in it. Nothing asks to save any of it: it is taken as a
  gesture ends and as a window closes, and a view is no edit, so it marks
  nothing unsaved. A redefinition of a window keeps what its widgets are
  now; a document that is gone is left out of what reopens, and said.
- **A client reaches every application the same way.** Every application's
  handler answers the same members under the same names, in both clients,
  and an application that does it its own way is the defect: `read()` is a
  copy of what the window holds now, whole, with its editing context's
  `version`, read in one turn; `version` is that version alone. A take is
  samples, which cross by disk: the audio editor's `read` writes the file in
  focus to a sound file and changes nothing of the document. What a hand
  changes is told to the client holding the window (`/gui_app_changed`,
  `on_change`), an edit that renders once it lands. A window a client did
  not open is listed (`app_windows`) and taken by its id where no client
  holds it (`open_app(window=...)`), answering the same editor an open
  answers. A window outlives the client holding it: `release()` lets go of
  it and it goes on as the host's own, asking before a close loses work,
  and a code editor session that ends lets go of its applications' windows
  rather than closing them; so does a script that goes, whether it stops
  its host handle, its interpreter exits, its connection closes or, on UDP,
  it stops renewing its hold for thirty seconds. A change here
  is checked in every application. A curve's editor is no application:
  `open_app` refuses a curve, and `edit` opens its view alone, which holds
  no window of the host's.
- **A window's verbs reach its view, with its chrome or bare.** Every
  application's window names the view its verbs address (`main`), whether it
  carries its menu bar and tools or is the view alone, as `edit()` opens it:
  a script's `step_up`, `select_all` or key reaches the roll it opened as the
  same verb from the menu would, with nothing focused. A window with no
  `main` hands every verb to its owner as the window's, where the view that
  holds the selection never sees it.
- **Renders live on disk and go with their session.** An editor's working
  folder is under the user's cache (`clausters_gui::host::workspace`), never the
  temporary directory, which is memory on many machines; it is removed when
  the window closes (or later, when no take reads a render of it pasted
  there) or the process ends, and by the next editor to open where
  the process was killed, unless something unsaved is kept in it. A render that fails deletes what it had written
  there, so a disk filled by a long reverse is given back at once.
- **What is unsaved outlives a program that ends without its end.** While
  the application runs, what the quit would ask about is written down some
  seconds after it changes, and never at rest: each window's document in its
  working folder, and the client's own as it hands it over (`own_kept`). The
  next run opens it again as it starts, not saved, with no question, and says
  so on the window's status line; closing it asks as it always does. A
  document whose file another program changed since, or that a window has
  open, opens with no file, so it is written over nobody's. What is saved,
  closed or let go of at a quit is kept no longer. One that ended the program
  twice as it opened is left on the disk and said in the log, so it cannot
  stop the program from starting.
- **What does not fit is refused, and what is open stays.** A thing as large
  as somebody asks for (a file read whole, a packet, a take analyzed) asks
  whether there is memory for it before it is made
  (`clausters_core::platform::memory`), a write that fills the storage leaves
  what was there and no part of itself, and each says why where it was asked
  for. Nothing open is let go of to make room.
- **Work over a window can be called off without closing it.** The progress
  panel's Cancel button, or Escape while the panel is up, calls the owner's
  work off (`"call_off"`): a render stops before its next piece, the edit it
  was for does not happen, and its pieces are deleted. Closing the window
  calls it off the same way. It is every application's, and is answered
  before anything the work under way refuses (`Editing::start`): a freeze, a
  mixdown and a save stop as an edit of a take does. What was called off is
  no refusal, so the bar says it as something done. **A piece that is long by
  itself is followed inside**: an edit of a spectrum is made whole before a
  frame of its render is, so it tells how far it is and looks at the call-off
  as it goes (`dsp::spectral::edit_while`).
- **A picture that is not of what is shown says so, or is not drawn.** The
  take before an edit stands for the one after it until the new picture comes,
  in the view and in the overview of a spectrogram alike; where a summary is
  being made for it, a minute of work, a bar over it says how far, as over a
  view no tile lies in. Another file's picture is never drawn under this one's
  ruler: past the moment a window keeps its last frame, the view is empty. A
  summary no list reads any more is let go of, so an edit that writes the take
  whole does not wait for the summary of the file it replaced.
- **The form that asked for a long work is down while it runs**, a save's
  depth as a close's Save: over it, the hand could not reach the Cancel that
  stops the work, and the form's own would only close the form.
- **What one window does moves what every window offers.** Two windows over
  one structure walk one history, so after an edit in one, the other's menu
  and its keys offer the undo that takes it back: every window's actions are
  read again after a run, and the ones that moved are said (found 2026-11-10,
  when Ctrl+Z in a second roll did nothing after an edit in the first).
- **An editor's time window is the reader's.** A roll, like a multitrack,
  does not re-frame or page its view when what it holds changes, since a
  change there is mostly the reader's own edit (found 2026-11-10, when
  writing a take as notation drew the last note at its written value and the
  view jumped to it, the notes before it off the screen).
- **A step redraws every window it moved, whichever window took it.** An
  undo or a redo walks one history, so every window over what it changed is
  corrected with it, whether the step came from a key, an entry or a
  client's call (found 2026-11-10, when Ctrl+Z in the multitrack put a box's
  notes back and left its roll drawing the edit).
- **The list of the history is the order an undo walks**, in every application
  (**View → History**): the same one in every window over that order, its
  state the row selected. A row chosen goes to its state as one step (one turn,
  one picture, one change of what sounds), forward or back, over every
  document the order holds; refused, it leaves the history where it was and
  the list says so. The entries undone stand after it until an edit takes
  their place. An entry is named by what was done (*delete a box*), never by
  the structure it wrote (*edit the boxes*), wherever that can be read, in the
  words the menus and the manual use: what is put on and what is taken off are
  two names (*mute a track*, *unmute a track*), an effect's control is said with
  the effect, and an edit of some of a file's channels says which. The column
  *In* names the document, and a box's notes by the box.
- **Each open audio file keeps its own state and history.** Switching files
  restores its cursor, selection, gain curve and view settings. Undo/redo
  steps only the focused file. The independent file list is on the left and
  can be hidden; hiding it changes neither focus nor playback.
- **The inspector under the file list says what the file in focus is**: the
  file it was opened from (the compressed one a take was decoded from), its
  container, sample format, rate, channels, length, size and the tags its
  header carries, followed by focus. *Analyze statistics*, at the panel's
  head so that no File table pushes it out of view, measures the take as it is
  now (peak, true peak, DC offset and RMS per channel, and the EBU R128
  loudness) without editing it, so it is no history entry; the numbers stand
  while the take is the revision measured, and an edit leaves the panel
  without them until it is measured again.
- **A paste lands at the position cursor, and a cut, a paste or a mix leaves
  nothing selected.** A mix, like a paste, leaves the cursor at the end of what
  it put in, and one that runs past the end of a take makes it longer. The cursor is the line a click puts down, or the start
  of a selection once it is let go. After a cut or a paste the frames a
  selection named have moved, so the selection is cleared and the cursor
  stands where the edit landed. A score's measures are selected by their
  number, so opening or taking out measures clears a selection of measures
  the same way.
- **The ends are before the first frame and past the last.** Going to the
  start puts the cursor before the first frame, which plays too; going to the
  end puts it past the last, where the take has played out: a play from there
  stops at once unless it loops, and a paste there goes after all of it.
- **A play has its notes' defs as they are kept when it starts.** The
  engine the applications share looks the names up in the project's defs and
  the user's, reads what is new, and waits for a Faust def to compile rather
  than rolling past its first notes. A name nobody has is said on the status
  line of the window that plays, once per play, and the rest of the notes
  sound (`AppEngine::ready_defs`, `Editing::unfound`).
- **A pass that ends on its own is taken in at once, in every application.**
  The transport stops at the end of the take, the selection, the notes, the
  score or the multitrack's contents and goes back to the position cursor,
  and the editor hears it on its next turn, with nothing else asked: it is no
  longer playing, the window is told, and an edit refused while playing is
  available again (`Editing::stopped`). A pass that ended stays ended: going
  back to the start afterwards moves the cursor and plays nothing, since the
  roll, the page and the multitrack, like the audio editor, no longer
  believe their transport rolls.
- **An application comes back from a panic, in every application.** A
  client of the engine that stops a transport an application plays, or
  frees what an application made (a script's `panic` on the applications'
  engine, Ctrl+. in the code editor, a script's free), is heard on the
  application's next turn: a transport it stopped is a pass that ended, as
  above, and every playback that lost a node forgets what is gone, frees
  what is left and is made again over its document, on its own transport
  (`Editing::recover`): the multitrack and the audio editor at once, a roll
  or a page on its next play. Nothing is lost but what was sounding, and a
  play afterwards sounds. Before this, both windows said they played and
  sounded nothing until they were opened again.
- **The cursor moves the music.** In every application with a cursor, the
  play cursor follows the position cursor whenever the position cursor moves,
  whatever moved it: a click, a selection let go (whose start the cursor goes
  to), an edit landing, an undo or a redo, a client's locate. The play cursor
  moves on its own only while it plays. A stopped transport stands on the
  position cursor, and a file playing goes on
  from it, its pass ending as the loop switch says from there. What sounded
  is cut, and what starts on the place it lands on sounds, as a stop, a
  rewind and a play would have it. The two
  cursors move together everywhere but in play, where the position cursor
  stays where the pass began: a selection made whole at once (select all) is
  one let go, and the window is told the position cursor moved.
- **A control and the automation of its parameter are one parameter.** A track
  automation moves a parameter of the track's graph, and a control of that
  parameter (a header's level) shows it: it reads the curve at the play cursor,
  playing or stopped. A hand on the control takes over for as long as it holds,
  and is heard; it writes nothing, neither the curve nor the track's own value,
  and letting go gives the parameter back to the curve. Any parameter is asked
  by its port (`automated`), never by a list of the ones known today.
- **A page over a sequence plays that sequence.** Its tempo and its curves are
  what the roll plays and what the page's play cursor is timed on, so the sound
  and the line agree in every window over it; a page of its own plays its score,
  at the engraver's tempo.
- **A rewind is where the next pass starts.** It lets go of one item picked on a
  page, which would start the pass there; a stretch is what a pass plays, as a
  time range is, so it stays and the rewind goes to its start. Home and End on
  a page are the same placing. A press selecting on a page places the cursor
  there as a click on a time axis does, so a pass in progress moves to it.
- **A click lets go of a time range.** Anywhere on the view, on a box or a note
  too: a range is swept on purpose, and any place clicked after it ends it. A
  place given by its time or its name (the clock typed, a marker chosen, the
  ruler's own menu) is the same click. A
  drag of something else keeps it, and so does a press on a header's control.
- **The markers' list and the ruler are one.** What a hand does in the list
  (**View → Markers**, in every application with a time ruler) is done on the
  ruler and told by it, so it is the same edit, with the same history, as one
  made on the strip, and a marker changed anywhere is changed in the list. A
  marker chosen alone puts the cursor at it; several are only chosen, to be
  removed together in one step.
- **The multitrack and the roll play by the audio editor's rules.** What
  the space bar plays, how a pass ends, what the loop switch does to a pass
  in progress, what a placed cursor and a selection let go do to the music,
  and what a play after a pause resumes are one policy
  (`clausters_editing::pass`), which every playback carries out. A selection,
  the multitrack's time range among them, plays from its start to its end
  wherever the position cursor is, and with none the pass starts at the cursor
  (`pass::space`). Each keeps
  only its unit (the multitrack the transport's samples, the roll its
  beats, crossed by the tempo) and its end: a pass with no selection stops
  where the end switch says, or runs on, and a loop with no selection
  repeats the contents: every note, in a roll, and the page to its last
  barline, in a score, whatever rests stand before it.
- **Every application has one transport.** Its toolbar holds the same five
  tools and its Transport menu the same entries (`clausters_apps::transport`):
  back to the start, play or pause (`pause`), stop, on to the end, the loop
  switch. The play tool shows what a press does, the pause icon while the
  transport rolls and the play icon while it stands, a pass that ended on its
  own included; a pause stays where it stands and a play after it goes on
  from there; stop goes back to the position cursor and lets the pause go.
  The space bar stays play or stop.
- **A pass begins from silence, and one resumed goes on.** Before a play that
  is not the end of a pause, what the transport governs starts again on its own
  memory (`Op::TransportReset`), so the tail an effect had where the last pass
  stopped, however it stopped, is not in this one; a plugin is asked the same.
  The master's integrated loudness and its range follow the same rule, and
  measure only while the transport rolls. A stop and a pause empty the meters
  and what each effect says it takes away. A meter the transport does not
  freeze (the master's, the audio editor's) falls on across a stop, and is
  emptied where a pass begins.
- **Where a pass can roll on past its contents, the transport has an end
  switch.** The multitrack, the roll and the score have `stop_at_end`
  (Shift+L) beside the loop switch, in the toolbar and in the Transport menu:
  on, a pass that is not looped stops where the last region, note or bar
  ends; off, it rolls on past them. The roll and the multitrack treat time
  alike, one events and the other audio, so both start with it off; a page
  starts with it on, since a score ends with its last bar. A take always ends
  with its last frame, so the audio editor has none.
- **The chain of sections is played by a switch of the window's, over the
  timeline as it is** (`play_chain`). The transport goes from the end of one
  section to the start of the next, so the position, the playhead, the meters
  and the curves are the timeline's all along, and nothing is translated. A
  play starts at the cursor where a section of the chain holds it, in the
  first that does, and at the chain's start otherwise; it stops at the end of
  the last section and goes back to the cursor, whatever the end switch says,
  or starts over with the loop on. A selection is played as ever. The switch
  is no edit and is not kept with the file; it is refused with no chain, and a
  chain emptied plays the timeline. A recording and a render are of the
  timeline: a recording started while the chain plays leaves it. A hand that
  writes automation writes no further than the section it began in.
- **The metronome is the transport's, and no part of the document.** The
  multitrack, the roll and the score have `metronome` (K) after the end
  switch: while the transport rolls, a click on every beat of the meter in
  force, a higher one where a bar starts, from the document's own tempo and
  meter, so a change of either moves the clicks of a pass in progress, and a
  locate and a loop take them along. The clicks go straight to the device:
  past the tracks and the master, so no meter moves for them, no solo or
  mute reaches them and no render has them. The switch is the window's and
  starts off. A take is counted in no beats, so the audio editor has none.
- **Everything that plays is heard together.** An effect that takes time (a
  linear phase equalizer, a lookahead limiter) delays the other tracks, the
  boxes of notes and the metronome by as much, bypassed too, so a bypass moves
  nothing. A curve is applied to the sound that was played where it is written,
  so a hand that holds a parameter with a curve is heard as late as the rest.
  What comes in at an input waits for the effects of its own track and for no
  other, and a render has none of it: its first sample is the first of what was
  asked for.
- **The sustain pedal holds what it is down over**, played live and played
  back, whatever the instrument: a note let go under it sounds until the pedal
  is let go or its key is struck again, and one that ends as the pedal is
  pressed is not held. The note's written length does not change. A box lets
  its pedal go where it ends, a stop lets go of every one, and a pedal never
  let go holds to the end of what is played.
- **A recording is one edit, placed where it was played.** What a file holds is
  late by the device's round trip and by what the effects that play add to
  it (in a page under Firefox the device's part is taken as 40 ms, since the
  browser cannot be asked safely), and by nothing a person sees: the region
  starts where the transport was and reads its file that much later, and no
  sample is rewritten. Where what the effects add changes as it records, the
  take is cut there and each side is read by its own. A take already on the track stays in its lane; each pass
  of a loop is a lane of its own, and the last that reached the end is played,
  since one stopped early is a pass let go of. A punch cuts the regions, never
  the files, and past it the transport plays on. The ruler draws it while there
  is one, whatever is selected, and a hand moves its ends. A recording begins where a
  play would, so from the pause where there is one, and a pre-roll of a bar is
  a bar long, wherever in its bar the recording begins.
- **What is being written is drawn as it is written, and costs what it adds.**
  A curve under a hand and the notes played are drawn ten times a second of
  the engine's clock, and a take by pieces as long as Preferences says, a
  second unless it says otherwise; between two of them the window draws its
  play cursor and nothing else. Each piece says only what is new and the frame
  that shows it draws the strip it reached, however long the recording is and
  however much the window holds (`grown`, `Element::grown`). A take is measured
  by one thread for all of them, which tells the takes of a recording as far as
  each other, reads the files as they grow and asks
  nothing of what writes them, so no recording waits for its picture; and as it
  lands its peaks are whole, so the box is drawn at once. What is drawn
  meanwhile is where it will land and is edited by nobody. A curve that the
  pass itself makes has no row until the pass ends.
- **What a recording writes on is settled as it begins.** Arming or letting go
  of a track meanwhile is for the next one, and Record ends the one under way
  whatever is armed. A track that names no inputs records as wide as it plays,
  and an input the device has not is said, never recorded as silence.
- **A recording says where it goes as it begins and as it lands**, by the names
  of its tracks, with those out of sight marked, since a hidden track that is
  armed records as any other does.
- **What is played lands where it was heard.** A note recorded from a MIDI
  input is placed by the instant its port took it, not by when a thread read
  it, and a take of notes is laid out as a file of sound is: on a track, a box
  of its own file, which counts its bars from the bar the recording started in,
  by the multitrack's tempo and meters (`a_recording_is_counted_by_the_meters_of_the_tracks`);
  in a roll, notes beside the ones it has, one edit of the
  sequence, with nothing written on the disk until it is saved.
- **A recording ends before its document is left**: a save, a new file, an open
  or a close takes in what was played first, so none of it is lost without
  being asked about. A multitrack's files take a moment to land, and until then
  the take is unsaved work: a save waits for it, a window whose client keeps
  its changes closes after it, and an undo is refused.
- **An undo while a recording rolls stops at where it began.** It takes back
  what was done since, and nothing before, which is refused in words: the
  recording is what the hand did last, and in a new multitrack the step before
  it is the track it records on. It holds in a roll as on the tracks
  (`Editing::step_refused`).
- **A take whose track is gone is said.** The file of a track removed while it
  was recorded is a source as the others are, on no track, and the landing says
  so.
- **An input is heard through its track.** It goes in where what the track holds
  does, at the level a recording of it will play at, so the effects, the sends,
  the bus, the fader, the mute and the solo are the input's too, with the
  transport stopped as with it rolling. While one is heard a stop freezes none
  of the tracks: what they hold fades out and the input goes on, and the
  effects ring. A track with no strip (a folder that sums nothing, a VCA, one
  there was no room for) has no input heard: it would reach the device past
  every level and mute. A roll's input has no track and goes to the device.
- **A track made wider or narrower as it plays loses no tail.** It is another
  graph, and the one it was rings out beside it: nothing plays into it, its
  effects and its sends go on, it follows the track's fader, mute and solo,
  and it is freed once it is silent. One that does not fall is no tail: an
  effect that makes a sound of its own is already heard in the track, so the
  one that was fades out, and so does any after half a minute. Checked by
  `a_tail_goes_on_as_its_track_is_made_wider` and
  `what_an_effect_makes_of_nothing_is_no_tail`.
- **A track that holds nothing is as wide as what comes into it**, armed or
  monitored: that is how wide its take will make it, so one input is panned
  before it is recorded as it is after. The document's width is left as it is.
  Checked by `an_input_is_panned_as_its_take_will_be`.
- **What is armed is the window's; how a track is monitored and whether it is
  record safe are the track's.** Arming writes no history and no file, so a
  document opened again records on nothing until a hand says so. A window
  closed is armed no more, a roll's among them.
- **The ports are there for as long as the program runs**, whatever a window
  holds: the device's outputs and inputs and the fixed MIDI ports, all opened
  as the host starts. One that came and went with a track armed lost the
  connections made to it by hand. A page differs in what a browser asks a
  person for, its microphone and its MIDI devices: the first track or roll
  armed or monitored asks, and for MIDI a list of its ports opened (the list
  and not the menu it is in), or a note sent to one. The list says where that
  stands while it is open, waiting, refused or the devices, and a refusal is
  asked about again by the next list opened and by nothing else. There a track its file says is always heard waits for it,
  its switch lit as one that is not heard yet, and a press over it asks. A
  recording that cannot be made says why and nothing rolls.
- **A MIDI port is of the program that takes what comes in by it.** The
  server's are fixed when it boots; the applications' are their client
  `clausters-gui`, one set for all of them: fixed ports, inputs and outputs,
  that the preferences make, name and close and that stay until they are
  closed there, and one each way for a device, for as long as it is
  connected. No window makes one of its own, and a menu that chooses a port
  leads to the preferences for more.
- **What plays out of a MIDI output makes no sound of the application's.** A
  track, a box of notes, a roll or a score with an output chosen sends its
  notes there in place of its instrument, heard and recorded by a track armed
  alike, by the mute, the solo and the loop it has; a stop lets go of every
  note. A box follows its track until it has an output of its own, on a track
  of sound too. An output that is not there stays chosen and is said, and a
  render or a bounce leaves its notes out.
- **A track of notes and a roll take every MIDI input or the one chosen**, by
  its name: a track's is an edit, kept in its file, and a roll's is its
  window's. Every device is listened to with nothing to wire, one plugged in
  later included. An input chosen that is not there stays chosen, is listed as
  not connected, and nothing else is heard in its place.
- **An armed track's meter shows its input** while the track does not play what
  it holds, its strip stopped or silent. The input writes its level on buses of
  its own and the meter is read there meanwhile: a bus has one writer.
  *(Found 2026-12-27: the strip wrote its silence and the input its level on one
  bus in each block, and a meter read between the two flickered.)*
- **The loop switch is each window's.** A key or a tool flips it from where
  that window has it (its owner's `loop` reading), and a play carries that
  window's: the host's one switch had been flipped from wherever another
  window left it, so a press could set the switch to what the window already
  had and only the second one worked.
- **A copy of a take is made on the server.** Copy and cut in the audio
  editor copy the span into a server buffer the clipboard names, whatever
  its length; a paste copies it again on the server. No sample crosses the
  wire. Editors sharing the same live client connection can paste it across
  files and windows, including after closing the origin. Other connections,
  expired publications and legacy buffer numbers without an exchange refuse.
- **Copy publishes only when ready; cut removes only after publication.** A
  failed copy keeps both the previous clipboard and the file unchanged. A cut
  whose target changed during the copy refuses removal. Paste and Paste mixed
  create destination-owned samples; later clipboard replacement cannot change
  them or their undo history. An in-flight paste retains its snapshot until
  its sample-producing steps finish. Remote clipboard replacement is reconciled
  at the next clipboard action; no periodic clipboard polling is introduced.
- **Typed contents and system text have distinct authority.** A typed copy
  updates the host's system-text mirror. Unchanged mirrored text preserves the
  typed document and blobs. New external text replaces them as text, even when
  it looks like JSON; it cannot establish a buffer lease. Samples must match
  their declared shape exactly; malformed or truncated payloads refuse.
- **A copy of a thing is the thing whole, asked of its owner.** What a view
  draws of a thing is not all it is, so a copy is never made from the
  picture: the multitrack's boxes are copied by the editor as their regions,
  with every property each has (fades, level, pan, color, curves, mute,
  layer, and what a newer writer added), and a paste gives each a new
  identity and keeps the rest. The element keeps what is its own: where the
  block lands and the refusal of one that does not fit. A box pasted into
  another multitrack reads the same file there, and is refused, naming the
  file, where that multitrack does not hold it. *(Found 2026-12-06: the
  host copied a box as its picture and a paste lost everything but where
  it was.)*
- **A paste into a score writes over what is there.** The space of a score is
  its measures, which are there before anything is written in them, so a
  paste (`clausters_notation::paste`, over `tuplet::overwrite`) replaces what it
  covers with what was copied, its values and its marks, and nothing else
  moves; a tuplet under it goes whole, and a paste inside one starts where the
  tuplet does. It is made at the cursor in note entry, else where the selection
  starts. A passage of several staves goes on as many, as boxes of several
  tracks do, and what there is no room for, past the last measure or under the
  last staff, is left out with nothing said. Making room is a verb of its own,
  the measures inserted. A cut leaves rests. What was pasted is selected.
- **A block keeps its rate.** A block pasted from a file at another rate is
  a take at its own rate, read at the ratio; a mix needs one rate and is
  refused across two.
- **Clipboard storage and undo storage have separate lifetimes.** A copy names
  the spans of files it is of, and a file it names -- a render included -- is
  kept while the clipboard holds it, whatever the history let go of and after
  the editor it came from closed. Pasting the copy keeps it; replacing it
  neither clears history nor deletes a file a list still reads. A file the
  editor opened is never deleted: only renders are.

- **A file dialog says what it does in itself, never on the status bar.**
  Its own widgets answer to the host and no owner hears them, so a press of
  Cancel or a file selected is no line of the window's history. A delete
  removes the entry its question named, whatever is selected by then.

- **A file another program changed is read again when the window comes
  back**, in every editor and the code editor, by one rule
  (`clausters_apps::on_disk::back`). The window asks to be told when it is
  activated, and each open file read from the disk is then looked at, each
  change once; nothing looks while the window stays in front. A file whose
  document has nothing unsaved is read again as the window's own open
  reads it, and the status bar (the code editor's post window) says so. One
  with unsaved work asks `Read the file again?`: Read again (which loses
  the work), Save as... (which keeps it under another name) or Cancel, the
  default, which keeps it as it is, and a Save then asks before it writes
  over the change. A window asking something else when it comes back only
  says what changed. The editor's own save over the
  file is no change. An application's file read again starts a new
  history, as an open does; the code editor's is one step of its history,
  which an undo takes back to the text it had.
- **A file moved, renamed or deleted while it is open asks once whether it
  is saved again** (`on_disk::GONE_FILES`: Save or Ignore), one question for
  every file of the window that went. Save writes each where it was, the
  folder above it made again if that went too: a document from what the
  window holds, a take with nothing unsaved byte for byte from the file held
  open since it was read, and one with changes as it is now. Ignore leaves
  them open. **A file gone never stops the window**: the others are shown,
  it goes on playing, and it closes as any other, asking only when it has
  changes of its own. *(Found 2026-12-31: closing a moved file did nothing
  on the screen, since the next one to show was gone too.)*

- **A Save over a file that would lose something asks first** (`Save over
  this file?`: Save as..., Cancel, Overwrite, with Cancel the default).
  Something is lost when another program changed the file since the window
  read it, or when the file holds what the window does not write: a MIDI
  file's tracks and everything in it that is not a note where the merge
  cannot keep them, a score's elements the editor does not read, a WAV's
  chunks beside its samples. A path somebody named is an answer already: Save
  as asks nothing more, and a script's save that names no path is refused
  with the reason, while one that names it writes. The close form's Save
  asks the same, and what the close was for waits for the answer.

- **A MIDI file saved over keeps what the notes editor does not read.** Its
  tracks, their names, its markers, its lyrics, its signatures and its
  system exclusive messages stay as they were, and only what was edited
  changes. A sequence of a multitrack edited and saved in place is merged the
  same way; one whose file another program changed, or that the merge would
  lose something of, goes to the multitrack's `sequences/` instead.

- **A choice in the file list is navigation.** It is never refused as stale,
  and the list keeps its widget across switches, so a hand clicking down it
  lands on the file it clicked last. **Several are chosen as in any list**
  (`Ctrl`, `Shift`): the take in view stays while it is among them, so files
  are gathered without going through each, and Close File closes them all,
  the ones with nothing to save at once and each with changes brought into
  view and asked about in turn. A Cancel keeps those not answered. What acts
  on a take (Save, Save As, Analyze) is over the one in view.
- **A list beside the work leaves the window its letters, `Home` and `End`.**
  Every list a panel shows, whatever it lists, finds no row by a name typed over
  it: the arrows walk it and Enter acts on the row, and any other key does what
  it does over the view (`panels::Panel::showing`). *(After a press in a list the
  loop's and the views' letters did nothing, `Home` in the history went to its
  first entry, and nothing on the screen said that the list had the keys.)* A
  list in a dialog keeps them, since nothing behind it can be meant. A fader
  and a dial leave `Home` and `End` too once a press has turned them, and keep
  the arrows, which step them; one reached with Tab shows its ring and keeps
  them all. **So with a copy and a paste**, where the window offers them: after
  a knob, a fader or a number is turned by hand they are the window's, since
  nothing on the screen says the control has them. In a window that offers
  none, a script's panel, they copy and paste the control's value.
- **An edit is in the history; a view state is not.** Cuts, pastes, strokes,
  curve points and Apply are history entries; which layer is shown, which
  channels are folded, which folders of a multitrack are folded, the scroll
  and the zoom are not, nor the
  spectrogram's settings, which are the window's whichever file is in
  focus.
- **A track hidden is hidden everywhere, and is heard.** Hiding is the
  document's, an entry of the history and saved: the track, and what it holds,
  takes no row in the stack and no strip in the mixer, in every window over the
  multitrack. What it plays, and what a solo or a mute does to it, does not
  change. The list of the tracks keeps its row, dimmed with its check off, so
  what is out of sight is said there and is brought back there.
- **What is played is not an edit; what the hand does is, once per
  gesture.** A value moved by live input (a controller, an automation
  playing, a bus, another client) makes no history entry, in any
  application. A hand's gesture is one entry, from press to release; a
  recording pass is one entry of the application that records, and each
  later edit of what it recorded is its own. Where a value has several
  writers, which is a live node parameter in a panel and never a document
  with its one owner, an undo writes the value the entry stored, whatever
  the parameter holds by then (`docs/decisions.md`, "A live parameter's
  undo writes the value it had").
- **An application is an API; a menu is a caller.** Every action is a verb
  of the application in the shared crate, which both clients call by the same
  name; a menu entry, a key and a tool only call it and hold no state.
- **An action's state is read, never kept.** The owner publishes each
  action's reading -- what it addresses, whether it can be taken and why not,
  a switch's or a choice's state, pending work -- as the window's `actions`,
  recomputed from the file, the selection, the history and the pending
  operations whenever a turn or an operation moves them
  (`verbs::ActionState`, `AudioEditor::actions`). A menu entry, a tool and a
  key read that one object: an action that cannot be taken is a disabled
  entry, a tool that does not light, and a key or a `/gui_verb` that does
  nothing. A text field holding the focus answers its own editing first
  (`host::actions`): its copy and paste are the field's, and an undo while
  typing addresses the field, never the document.
  A paste is offered only where the clipboard fits the destination, with
  something on it: boxes in a multitrack, notes in a roll, a passage on a
  page, and samples in a take, whatever the width of either (the take fits the block to
  its channels), the same rate for a mix, a server copy on the same connection --
  read against the platform's clipboard as it is at the paste, so text
  another program copied since is what does not fit. An action refused from
  its key or a script's verb is said on the window's status line with its
  reason; it never does nothing in silence.
  An empty selection is the one objection the host reads for itself: a sweep
  or a pick is drawn there before the owner hears of it, so a Ctrl+C right
  after one is never refused on a reading that predates it -- the host reads
  what the addressed view holds (a take's span, a roll's notes, a
  multitrack's clips) and the owner refuses it when nothing is selected on
  arrival.
- **A process acts on what is selected, and on nothing else.** Reverse and
  the Apply of a list of effects are not offered with no selection, and asked for by a script
  they are refused with why; the whole take is processed by selecting it,
  which a double click on it does as Select all does. The gain curve is no
  process of a span: it is drawn over the whole take and changes nothing
  where it is at unity. *(Decided 2026-12-23: Apply processes took the whole
  take where nothing was selected.)*
- **One process is in hand at a time, and every process is worked the same
  way.** A process the audio editor sets before rendering (the gain curve, a
  list of effects) has a panel, and showing one's puts the other's away. The
  panel's head is the same for all, and is the menu's: Hear, Apply, Reset and
  Cancel, one verb each whatever the process. Apply renders it and Reset
  takes it back to what it starts as; Cancel resets it and puts the panel
  away; the panel hidden by its switch or its close mark keeps what was set.
- **What is heard before an Apply is what the Apply renders.** The process in
  hand is heard on the take as it plays, from the moment its panel is shown:
  the curve by the reading of the take, with the shapes the render uses, and
  the effects by the chain a track has, fitted by the same rule. Nothing is
  written. A list of effects is heard over a selection, as it is applied: with
  none, every effect of it is bypassed and the take sounds as it is, its nodes
  and a plugin's own editor staying. It is heard once: a list applied stays in
  the panel and its Hear goes off, since the take has it now, until another span
  is selected, which turns it on again unless a hand turned it off. An Apply
  stops what plays first, so a render never takes over from what is sounding.
- **The effects panel is of what it was asked for, and never of the master by
  default.** The `E` of a track's header and of a box, the effects button of a
  strip and **Effects** in a track's or a box's menu open it over that chain. The
  panel shown by its own entry opens over the track in hand, or over the chain it
  showed last with none, the first track's where it showed none; what is held
  after that does not change it. The master is one more strip, chosen by its
  button or in the panel's choice. *(Found 2026-12-29: the panel opened over the
  master, so an effect meant for the track in hand was heard over every one, and
  the `E` bypassed the chain where a hand looked for its effects.)*
- **The arrows walk the position cursor, and Shift selects with it**, in every
  view on a time axis: the takes, the multitrack and the roll, by the one verb
  (`gestures::walk`). A press is a pixel, or a sample where one is wider, so the
  smallest place seen can be reached; a key held goes faster with the time held
  and not with the platform's repeats, up to half the view a second, and the
  view follows. The edge a selection was begun with stays: the other arrow takes
  back what one added. A key held is one sweep, let go of once it is up. Where
  arrows have a use of their own (a page's notes, a list, a field) they keep it.
  *(Decided 2026-12-29, the user.)*
- **An editor always has a position cursor.** The audio and multitrack
  editors hold it as a place, never as "none": a file opens with it at the
  start, a click, a selection let go, a locate or an edit landing moves it,
  and a verb at the cursor (a spot, a trim or an align to the cursor, a
  snap point, a split, a paste) and a stop's return read it as it stands,
  with the snap on too: the grid is a drag's
  (`a_multitrack_opens_with_its_cursor_at_the_start`,
  `a_take_opens_with_its_cursor_on_the_first_frame`). A script that names
  its instant reads it instead.
- **A view hands a verb whose rule is the document's to its owner.** The
  multitrack's Quantize (Q) moves nothing in the host: it asks the owner,
  whose regions' quantize moves a group whole and keeps a lock
  (`a_quantize_from_the_multitrack_moves_a_group_whole`).
- **A window that describes its actions offers nothing else of the host's
  table.** A verb the owner gives no reading (the audio editor has no
  `split`, `join`, `quantize` or `snap`) does nothing from its key and is not
  on the key sheet, so the sheet lists what the window does.
- **A menu's word says whose it is.** A word the window has an action for is the
  window's, over what is held, from the bar, from a key and from a button's
  list, as the grid's chooser is. What a list means for one thing alone (a
  strip's sends, a header's menu) is named with that thing after a colon
  (`send_to:new`, `set_folder:12:9`), which the window never performs as its
  own, and whose state is the one of the word with the colon, `set_folder:`,
  never the one about what is held.
- **A tool takes no focus.** A button of a toolbar (a verb's, or any `flat`
  one) leaves the keys where they were, so the space bar after Rewind plays
  rather than pressing Rewind again. Tab reaches the controls of a form, whose
  Space presses them. **Where a control stands says whether a press keeps the
  keys**: in a dialog a button, a checkbox and the options drawn out keep them,
  as a form's do, and anywhere else (a panel, a strip) a press leaves them, so
  the space bar plays rather than removing the next effect, once a field has
  given what was being typed in it.
  A combobox, a segmented control and a toggle drawn as a button keep the
  keys off a press the same way: after a hand picks one the space bar plays
  and the arrows are the page's. Tab reaches them, and then their own keys
  work them.
- **A dialog is modal for verbs as for the pointer.** While one is up, a key,
  a menu entry or a tool reaches only the element focused inside it -- a
  field's undo is the field's -- and never the object behind it, which does not
  refuse one it has disabled either.
- **A dialog takes the keys as it comes up and gives them back.** Its first
  field has them, else its default button; Tab comes round inside it; as it
  goes they return to what had them. Escape, its close button and a press
  beside it ask it to go; an alert dialog (the close form) is answered only
  by Escape and its buttons. In a dock a dialog stands over the whole dock,
  whichever pane it belongs to.
- **A caption stands beside its field, and the fields of a column line up.**
  In a panel beside the work and in a dialog that asks for several things, a
  number, a list and a line of text have their caption at their left in one
  column (`caption_w`, `form_caption_w`); a question alone in its dialog keeps
  its words over the field, and a band along an edge names its fields in a
  row, each as wide as its caption. The heading of a part is quiet and flush
  with what is under it, and no length of a layout is a number where a size
  role says it.
- **No ground is black and none is white, and two that stand side by side are
  told apart.** In both looks: a menu on its bar's ground, a meter's well on
  its strip, a roll's black-key rows on its white ones. A row of tools ends in
  a line, as the menu bar over it does. A color of a view is a role of the
  theme, checked in the two looks.
- **A label is the name of its option.** An entry of a menu, a field of a
  dialog or a panel, a value of either and a preference say what the option
  *is*, brief and exact, as a noun or a verb with its object ("Range",
  "Destination", "Tracks pre-fader", "Zoom to selection"): never a question,
  a sentence, an article, "on or off", or how the field is typed. A switch is
  named by what it turns on. What the option does or how it is typed, where
  the name leaves it open, is its tip (`forms::Spec::tip`, `Row::helped`,
  which a panel shows as a tip and the preferences under the row), and the
  rest is the manual's. Only an alert dialog asks, in its title. A label of a
  new application is held to it by
  `forms::tests::a_label_is_the_name_of_its_option`, which walks the verb
  table, the dialogs and the preferences.
- **A dialog keeps its title and its buttons in a window too short for it.**
  Its fields scroll between them (a `plane` that hugs, `forms::dialog`), and
  Tab brings the field it reaches into view.
- **A dialog takes no room in the window, up or not.** Every dialog an
  application may ask in is a child of its window from the start, held
  closed, and comes up by its `open`: nothing of it is laid out in the
  window's flow, so the contents, the toolbar and a bar's tools keep every
  pixel. Check it with an application open and no dialog up: nothing stands
  between its contents and the window's status bar. *(Found 2026-11-27: the
  dialogs sat on the pages of a `stack` in the flow, whose empty pages kept
  their margins, so every application had an empty band over its status bar
  and the code editor's bar lost the width at its end.)*
- **The keyboard brings a field its text selected.** A Tab onto a
  single-line field, or a dialog coming up with it as its first field,
  selects what it holds, so the first key replaces it; a press places the
  caret where it lands, a text area keeps its caret, and a field whose focus
  is given back or set by a script keeps its caret too. Only the field that
  has the keys shows a selection. *(Asked by the user 2026-12-21: a dialog's
  first field opened with its caret at the start, and what was typed went
  in front of what it held.)*
- **A text field keeps its own history.** Ctrl+Z undoes its last change (a
  run of typing is one step), Ctrl+Shift+Z or Ctrl+Y redoes it, and the
  document behind it is not reached while it holds the focus.
- **A text of the document typed in a panel is written at every character, as
  one entry**: a track's comment. The entry ends when the field is left, when
  it is of something else, or when another edit comes between. The answer to
  what was typed never states the field's own text, since the hand may be
  further on.
- **Several things held are moved together.** Where the boxes or the notes
  held differ in what an inspector's field is of, the field shows how far all
  of them are moved, `+0` until they are, and never one's value as if it were
  all's. They move by the same amount and stop together, at the first one that
  reaches its limit, so what is between them stays. With *Relative* off the
  field shows none and the value typed is every one's. Boxes move by the same
  seconds, as a drag of several and a nudge move them, whatever the tempo under
  each, since the bars are a reference over what was recorded; notes move by
  the same beats. What the field shows counts from none again once something
  else moves them, an undo included, and the field says so at once. *(Found
  2026-12-23: a step of the pitch of several notes gave all of them the first
  one's.)*
- **A number pressed is selected, and keeps the editing verbs.** A press (or a
  Tab) shows the value selected, or the part of a time under the pointer: the
  figure typed next takes its place, a cut and a delete empty it, and a select
  all takes the whole of it. While it is typed Ctrl+Z gives the figure up, and
  a letter reaches nothing behind the field. A number turned by a drag or an
  arrow is not selected, and with nothing selected and nothing typed the verbs
  are the document's.
- **A number given with Enter gives the keys back to the window**, out of a
  dialog: a figure pressed next is a tool's, `Home` is the axis', and a copy, a
  paste, a cut and a delete act on what is selected behind it, which after a
  time of the axis' own marks (the clock, a selection's start, end and length)
  is the very selection just typed. In a dialog the keys are the form's, and
  Enter accepts it.
  What was typed is a gesture of its own, one step of the history however
  soon the next follows.
- **What a dialog refuses stays in it.** A dialog accepted with values that
  cannot be (a section that ends before it starts, a render of a time range
  with none selected) stays open with what was
  typed and the status line says why; it is never closed with the values
  dropped.
- **A name typed in place is a text field, whole.** Where a view opens a
  field over a label (a track's name on its header, an entry of the file
  list, a text of an engraved page, which the page draws as its own
  text),
  the label under it is not drawn, the name
  opens selected so the
  first key replaces it, the window's undo, cut, copy, paste and select all
  are the field's, a key the field does not take acts on nothing behind
  it, and nothing is reported until the name is given. It is one field,
  driven by the host, whose owner only draws it and answers for the name
  (`host::elements::in_place`). *(Found 2026-12-12:
  a track's name field drew the old name under the new one, its chords
  reached the multitrack behind it, and each key was told to the owner.)*
- **A click that leaves a field typed in place gives what was typed and does
  what a click there does**, another row of the same list included. It only
  gives it where giving it moves what was clicked: a marker's time that puts
  its row in another place.
- **A time before the axis' start is no time**, and sets nothing wherever a
  time is typed.
- **A menu entry and its key are one verb, with or without a pointer.** A key
  addresses the view under the pointer; a menu entry has no pointer over the
  take, so it addresses the window's last selection or its one take, and a
  pane, its take and a curve over it are one take (`gestures::keys::sole_take`
  counts the views that hold samples themselves). A selection put on the
  pane -- by a script's `select`, or a sweep over its ruler -- addresses the
  take on that axis, since the pane has no samples to copy. A take whose owner
  copies is a take before any of its samples reach the host, as in a page
  whose window is out of view and fetches nothing, so a script's `cut()`,
  `copy()`, `delete()` and `paste()` and the Edit menu act on it the same
  (`WidgetKind::holds_samples`).
- **An ellipsis says the verb asks before it acts.** A menu entry whose verb
  opens a form that has to be filled before anything happens (the audio
  editor's New..., Open..., Save As...) ends in `...`; one that acts at once does not,
  whatever it shows -- a switch that shows a panel (Spectrogram settings), a
  view chosen, a sheet to read. It is the convention of the platforms' menu
  guidelines, the same in every application; a switch or a choice never ends
  in one (`verbs` tests), and the audio editor's forms are the verbs that do.
- **A new file has no samples, and is saved in the bit depth it was made
  in.** The audio editor's New... asks the sample rate, the channels and
  the bit depth (64 or 32-bit float, 32, 24, 16 or 8-bit), never a length:
  the rate is any whole number of hertz, and the file
  starts empty, written nowhere, and an edit (a paste, a drawn stroke) puts
  samples in it. A take is processed in 32-bit float whatever its file is,
  and a save writes the depth the file was made in, or opened in, until a
  Save as, which has the same field, or a conversion of the take chooses
  another: an opened file of a
  depth no file is written in (a 20-bit FLAC) is saved in the narrowest
  integers that hold it, and one that states none (a lossy file) in 32-bit
  float. A
  file is finite, so a ruler never shows a duration it does not have: over
  a take of no samples the time ruler shows its start, `0`, and nothing
  else.
- **A file is handled alike in every application.** The File menu is built
  once (`chrome::file_menu`), the score's and the code editor's with the
  others': New, Open..., Open Recent (the files of the kinds its Open opens,
  from the host's one list of what was opened or written, `host::recent`, a pick opening
  one as Open would), Close File; then Save and Save As...; then, in a page,
  **OPFS** alone between two lines, the files the page keeps
  (`host::file_dialog`, its `manage` mode); then what is the
  application's own (a page's setup, an export, a conversion, the code
  editor's preferences); then Close or Quit. The words are the window's verbs' (`verbs::WINDOW`), so no
  application says "session" or "file" where another says neither, and a
  scope restates one only to add the ellipsis of a verb that asks (the audio
  editor's New...). **Open, Save As and Export are one dialog, the host's
  `file_dialog` element**, which every application and client asks through
  (a form whose `Spec::file` is a `forms::FileRequest`) and nothing else
  draws: the form says what it chooses (a file to open, or several, the
  file to write, a folder) and the kinds of file (`forms::FileType`), and
  hears one report, the kind chosen and the paths, or a cancel. The dialog
  shows where it is (the path bar, back, forward and up), the places beside
  the files (the root, the user's folder, the folders any dialog of the host
  chose in lately), the files with their size and date, ordered by the
  header pressed and the hidden ones shown on asking (`Ctrl+H`), both kept
  for the next opening, a name typed over the list selecting the file it
  starts, the file's name
  in a field under the files, which a file selected fills and where a path may
  be typed (a folder's is gone into, as one selected is), and **the file
  type under the name**, as file dialogs have had it for decades: a save
  offers the kinds it writes and adds the chosen kind's extension to a name
  that has none of them; an application that writes any name (the code
  editor, whose sources are text) offers All files among them; an open
  offers every kind it reads at once, each of them, and All files (`*.*`).
  **What may lose work is asked in a dialog over this one**, an alert that
  names the file and the folder it is in and whose default is Cancel: a save
  over a file that exists, and a delete, whichever way it was asked for (the
  tool, the chooser's menu, the project's tree). It is never a line under the
  files, nor a second press of the same button. An environment of the code
  editor's is asked about the same way. **The dialog manages the
  storage it shows, with the tools its mode enables**: New folder in every
  one, and outside a save Rename (F2) and, in a page, Upload..., Upload a
  folder..., Download and Delete, of the entries selected (a rename of one)
  and never of the folder shown. A folder goes in whole, is downloaded as one
  zip of it and is deleted with what it holds. **The storage on its own (a
  page's File > OPFS) selects as a file explorer does**: Ctrl (Command on a
  Mac) adds an entry, Shift a range, Ctrl+A all of them, a sweep from where
  there is no entry the ones it crosses, a drag carries the selection it
  starts on, and a delete of several is asked once, naming them. **No
  change takes the place of what is there**: a rename and an upload are
  refused over an entry that exists. **The button chooses what is selected**,
  as a platform's dialog does: a folder's dialog (New Project, Open Project,
  the documentation's) the folder selected, named in its field, and the one
  shown only with nothing selected or typed; an open goes into a folder
  selected. **An open of sound files lets the one selected be heard first**:
  what it is, a play and a stop (`Ctrl+Space`) and a level of its own, on the
  applications' engine and a transport no application plays on, so nothing a
  window plays moves and no history hears of it; only what is selected
  sounds, and it stops as the dialog closes. That fallback is the choice's alone, and **what deletes has none**.
  What is selected is what is seen: the secondary button's selection is
  reported, and an entry no longer shown is let go of. So **a save is
  the same dialog in a page and in a window**, and nothing on the disk is
  deleted from a file dialog. **What a reader deletes on the disk goes to the
  desktop's trash**, wherever it is deleted from (an environment of the code
  editor's, a chooser whose owner enables it), the question says so, and what
  cannot go there stays where it is and says why: there is no delete for good
  to fall back to. **A name is typed where the entry
  is**, as in a file explorer: a rename over the entry selected, a new folder
  in a row of its own, and never in the field that holds the file's name. A
  line says why one was refused, and in a page how much of the storage is
  used. **The dialog chooses where and which kind;
  a kind's parameters are asked after**, in the application's own form (the
  audio editor's Save As asks the sample rate, the bit depth and the dither
  once the path is chosen), and
  **a save never converts the document**: it offers the kinds that write the
  same contents, a rate or a depth it writes leaves the take as it is, and
  writing as another format is an Export or a conversion, a verb of its own.
  It is the same natively and in a page; no application
  types a path into a bare field, draws a chooser of its own or asks the
  desktop's dialog. Check it with `forms`', the applications' and the
  host's `file_dialog` tests, the multitrack's file tests in the host and
  the editor page's e2e (found 2026-11-22: the score asked for a path in a
  text field, its file entries under the page's, the code editor used the
  desktop's dialog, and the multitrack said "session"; found 2026-11-23:
  only the code editor's dialog had the storage's tools, so in a page an
  application's document could not be taken to the disk nor a file brought
  from it; found 2026-11-25: the code editor's dialog was a second state
  machine beside `forms::Dialogs`, only drawn with the same pieces, and its
  Save As had no All files; found 2026-11-26: the host's `file_dialog` had
  been written beside the applications' file forms and no application used
  it, so the dialog with the path bar was in nobody's File menu; found
  2026-12-18: File > OPFS deleted no folder that held anything, and selected
  one entry at a time, so nothing was done to several at once).
- **The code editor's project is its host's.** Opening, making or closing one
  keeps the editor's files, the one on screen and the arrangement as the
  project left was left, then asks the host (`/gui_project`), which asks first
  about the work its applications and the editor's files would lose; the
  editor follows the answer and, where it changed, closes its files, opens the
  ones the project gone to was left with and starts its session again in the
  folder. A project is open in one program at a time: one another holds is
  refused, and that one comes to the front. With no project the editor is as
  it is without the feature: no panel, its session where the program was
  started. The panel is the host's `files` element as a tree, which
  selects several entries as the storage's own dialog does, a file
  picked there opens in what `clausters_apps::kinds::opens` says, one already
  open in an application is shown instead of opened twice, and File > Open opens
  text as ever. Check it with the editor's tests and the `files` element's.
- **A step tells the window where it left the context once it has landed.**
  Undo or redo from one window of a shared order may restore a file another
  window holds; the asking window learns the new version only after that walk
  has committed, so its next gesture is never refused as stale. Check it with
  `editors/audio_files`: an undo from `first` of `second`'s cut, then a copy
  in `first`.
- **What the owner holds, the owner answers.** A press on a folded strip asks
  the owner to unfold it; a dialog's `OK` answers an outcome (`newFile`,
  `openFile`) the client acts on, since the client is what opens windows.
- **A dialog reads typed text, not notifications.** A field's report is its
  text; its focus (`"focus" 1|0`) is a notification and never a value
  (`forms::read`).
- **Enter in a form's field is its default button.** Every form names one
  button `default` (`OK`, Save), and Enter in a single-line field presses
  it after the field has reported what was typed, as a form submits; a
  multiline field keeps Enter for its new line. The host does it, so no
  application binds Enter itself.
- **A file is chosen in the host's chooser, never in an application's
  own.** A form field that names files is the host's `files` element
  (`forms::Spec::chooser`): it lists the disk in a window and the page's
  storage in a tab, filtered to what the application opens, and takes the
  keyboard when its form is shown. A double click or Enter on a file is `OK`.
- **A chooser opens again where the hand left it, with nothing chosen.**
  Cancelled or accepted, the form keeps the directory last gone into and
  forgets the selection; going into a directory forgets the files chosen in
  the one left. A listing that comes back after the chooser moved on --
  climbed while a slow directory was read, opened again, drawn again --
  replaces nothing, even when it names the same directory.
- **A verb is one of three classes, in every application.** An edit of the
  document is an entry of its history. The window's own state (selection,
  cursor, zoom) is none. **Changing which document the window holds (New, Open,
  Close file) is none either**: a document has a history of its own, the one let
  go of takes its order with it, and nothing walks back across the change. A
  window that replaces its document asks first by the rule a close asks by, when
  it is the work's only holder and has changes (`clausters_apps::closing`), and
  hands the document back to the client that opened it otherwise. An audio
  window adds files rather than replacing one, so its New and Open let nothing
  go; it asks about the file it shows, Close file about that one, and a close
  brings each file with changes into view in turn.
- **With one channel or one voice edited, a roll acts on it alone.** The notes
  of the others are drawn faint and under the ones edited, and take no press,
  no *Select all* and no quantize; a faint note over one that is edited hides
  it neither from the eye nor from the pointer. The lanes offered are the
  channel's curves and those of every channel. The clipboard carries whole
  notes, keys, curves and joins, and a paste says what the format it lands in
  could not keep.
- **What a document's format cannot say is refused before it is asked**: a
  conversion or a curve with no spelling there is a disabled entry with the
  reason, never one that answers with it.
- **A second voice is silent without a rest.** A page draws nothing in a
  whole measure a second voice has no note in, before its first and after its
  last; within a measure it writes in, its rests are drawn.
- **An application that opens files opens without one, and outlives its
  last.** Where an application holds files or documents of its own -- opens,
  adds and closes them -- it opens with none, its window keeping the menu bar,
  the file list and the dialogs and saying where the contents would be that
  nothing is open; closing the last file leaves it in that state, and only
  closing the window closes it. With nothing open, the window's own verbs (New,
  Open, Close, the keys, the file list) answer and every verb that acts on a
  file is refused with `no file is open`. It does not apply to an editor over
  a structure a client handed it, which has nothing to open: the notes
  editor, a curve's view, a panel. The audio editor, the multitrack and the score
  editor keep it.
- **A window drawn again shows the dialog that was up**, its fields holding
  what was typed and its chooser where it was, with nothing selected; a
  window closed and opened again has none up (`forms::Dialogs`).
- **A closed window leaves the page, as it leaves the screen.** The canvas a
  page's client made for a window -- in the element it was given, or of its
  own -- is removed when the window closes, by a script's `close()` or the
  host's `/gui_closed`; a canvas the page handed over is the page's and stays.
  Kept on the page, it went on showing the last frame of a window that no
  longer existed.
- **An application's window in a page is a window, as on the screen.** The
  canvas the host appends for it opens at the size the window declares and
  is laid out at the page's density, read by the host since nobody else
  reports it (`host::web::canvas`); at a fixed 480 x 420 laid out at a scale
  of 1, the editor was crushed and a press at a fractional density landed
  off its mark.
- **An edit shows in one step.** A window whose picture is of another
  length than the take its axis spans (a list just named, its summary on
  its way) keeps its last frame on screen, up to `PICTURE_HOLD_MS`, rather
  than draw the old picture on the new axis (`replies::PictureHold`).
- **What moves is drawn over the picture, never through it.** A frame drawn
  because a playhead or a meter moved copies the kept picture and draws the
  live layers in their boxes (`frame::underlay`); each pass ends with its
  scissor over the whole target, since WebGL resolves and presents by a blit
  the scissor clips, and a pass that ended on a box left that box
  transparent in a page.
- **A correction addresses only what the window drew.** A prop set after a
  turn -- the play cursor, the level meter -- names a widget of the window as
  it was last drawn; a widget the window was asked for and did not draw
  (anything of an empty window) is not corrected until a redraw carries it.
- **The chrome does not wait for a file's work.** A window over a file is
  drawn whole as it opens -- menu bar, toolbar, file list and level meter --
  while the file is still being read and summarized; what that work yields
  reaches the window as corrections. The meter reads no bus until the
  playback says where it writes, and the answer that says so points it
  there, so nothing about the window's layout moves when the file is ready.
  And a window drawn after the
  focused file changed reads the meter of the file it now shows: the playback
  is told which file is viewed before the window asks where its level is.
- **A settled window does nothing on a period.** Stopped, an editor's meter
  reads no bus and its playhead stands on a transport the server says is
  stopped, so its window is neither ticked nor drawn until something changes
  (`/gui_activity` answers an empty `demand`). Playing ticks only what reads
  the playing file; hiding a window stops its drawing and queries but not the
  playback; closing it releases what it ticked for (`docs/architecture.md`,
  "Activity: what an open application keeps doing").
- **A playhead that moves is drawn every refresh of the display**, not on
  the frame tick: a cursor moved by a timer the display does not follow
  steps unevenly. Only the live layers are drawn, and only while the window
  can be seen and its transport rolls (`docs/gui-protocol.md`, "What a
  window ticks for"). Only a frame that drew asks for the next: one that
  found nothing to draw waits for no refresh, and asking again after it spins
  a core (`Host::asks_next_frame`). Check it with `editors/audio_files`:
  loop a file in `first`, copy from it, and `activity()` stays near the tick.
  It is drawn **where the transport is at that refresh**: the engine
  publishes its counters once per audio block, which is the device's period
  (47 times a second at 1024 frames), so a rolling counter is carried between
  blocks at the engine's rate and never steps back (`clocks::Glide`). Read
  only as published, two frames in five on a 60 Hz display found the cursor
  unmoved, and each such frame asked for no next one. Read slower than the
  blocks come (a small block, a window ticked at a lower rate), every frame
  finds a new block of an age it cannot know, so the line runs on at the
  rate from where it was drawn and a reading only raises it: drawn where
  each block said, a cursor followed by its view moved by a block more or
  less from frame to frame.


- **A failed repair remains reachable.** After resolving an I/O failure, an audio editor's `retry_pending()` / `retryPending()` retries its pending repairs without repeating the edits or measurements. Until repair succeeds, the affected objects remain locked and their sources retained. Concurrent retries cannot dispatch the same repair twice; a successful retry does not repeat the original gesture receipt or change history. A multitrack's session work has nothing to restore, so its refusals are repaired at once and leave nothing to retry.
- **Where a file is written, and how it is named, in a project and out of
  one.** Three kinds, each with one rule:
  - *A document* (a take, a roll, a score, a multitrack) is written where the
    hand says. Its dialog starts where the hand last went, else in the project,
    else in the folder used last, and no document has a folder of its own there.
  - *What an application makes for a document* (a copy, a decoded sound, a
    box's sequence, peaks) goes in the project of the document's file, and
    beside that file with no project (the next entry).
  - *A def and a GuiDef* go in the project the host is in, and in the user's
    data folder with none (`docs/configuration.md`, "Runtime paths").

  A document names another file by a path from its own file when both are in one
  project, or with no project when the other is under its folder, and by the
  whole path otherwise. What is the user's (the recent files, the windows'
  sizes, the working folders) is written in no project.
- **A multitrack keeps its files in its project, when its file is in one.**
  The `audio/`, `sequences/` and `peaks/` are the project's, so two multitracks
  of a project share a take and its peaks, and beside the file otherwise
  (`multitrack::sources::Place`). Which project is the file's own, the nearest
  above it, not the one the host is in; only a multitrack with no file yet takes
  the host's. In a project a save writes over no sequence but the ones in
  `sequences/`.
- **A new sound file takes its name before it is written.** The name a
  recording, an import or a freeze chooses is made there and then as an empty
  file (`platform::files::claim`), so another host with a project in the same
  folder is given the next one; what is refused, fails or is called off gives
  its name back. A recording is named by its track and by the local time it was
  asked for, one for all the tracks of a pass (`Guitar-20270101-153012.wav`).
- **A save into another folder goes on naming the same files.** A path read
  from the folder the file was in is written from the one it is in now.
- **A multitrack's sources are its list, whether or not a region reads
  them.** View > Sources shows every take of its table, in the table's
  order, with how many regions read it (directly or through a join), its
  shape, and a mark for a file missing (`!`) or outside the multitrack's
  folder (`*`). A file that did not open is still a row, and the window that
  opens the multitrack says which it is. A sound file read where it is is one source, however many
  times it is brought in; a copy is a file of its own. A row chosen is what the inspector under the list
  shows, as the audio editor's does; a choice is navigation, never refused
  as stale, and so is a drop. A double click opens the file in the audio
  editor.
- **A source stays when nothing reads it any more.** The sources are what the
  multitrack has to work with, whether they are used or not: a box deleted,
  an import undone, a recording undone or a part of notes whose box goes
  leaves its source in the list, a save writes the list as the window shows
  it, notes as sound, and a window closed without saving one brought in asks.
  Nothing takes one out by itself. Only a render's is no work to save, being
  rendered again. Checked by
  `a_source_no_box_reads_any_more_is_kept_and_saved`.
  *(Decided 2026-12-28: a save dropped the notes that no box read.)*
- **What comes into the sources and what leaves them is no step of the
  history.** An import into the list only, a file dropped on it and a removal
  are unsaved work that an undo leaves as it is: an undo answers to what is
  on the tracks, and one that took a file in or out of a list that may not
  even be shown would do it unseen. So a removal keeps what it takes out, and
  a box brought back by an undo, a redo or a paste brings back the source it
  reads, in the list and in the file saved. Checked by
  `the_unused_sources_are_removed_and_an_undo_leaves_them_out` and
  `a_source_in_use_asks_before_it_is_removed_with_its_boxes`.
- **A source is removed by its own verb alone, and a hand is always asked
  first**, since no undo brings one back. The alert has Cancel as its default
  and says whether anything reads what would go: a box, directly, through a
  join or under its processes, which is what the list counts. Of a source in
  use it says how many boxes go with it, and offers to hold them instead;
  accepted, the boxes are one edit, which an undo puts back. Of sources
  nothing reads it says that no undo brings them back, and offers to choose
  them in the list instead. A script's call is the act itself and is asked
  nothing, but one in use is refused, the window saying why, unless the call
  says its boxes go too. A source a frozen track plays is refused to both,
  since the track would be silent. No removal touches a file on the disk,
  and the alert says when notes go that are in no file of their own.
- **Delete with the keys on the list of sources is about the sources chosen**,
  and asks as their removal does: what the keys act on is what holds them. It
  never falls through to the boxes held, with nothing chosen either. The audio
  editor's list chooses which file the window works on, so its keys stay that
  file's and Delete there deletes the selection. Checked by
  `delete_on_the_list_asks_about_the_sources_chosen`.
- **A missing file is found again by its source**, and only a missing one: the
  source keeps its identity, so its boxes, their edits and their histories
  stay, and the other missing ones that are beside the file chosen are found
  with it. It is unsaved work and no step of the history. A file of another
  length is taken, and the window says so. Checked by
  `a_missing_file_is_found_again_and_the_ones_beside_it`.
- **The audio editor's list closes, it does not remove.** Its entries are
  its files' own (Save, Save As, Analyze statistics, Close File), each
  asking what the File menu's asks, and over the list a new file, another
  opened, and every file with nothing to save closed, but the one playing: a
  file with changes stays, so nothing is asked.
- **A drop on the tracks places as an import places.** Rows of the list let
  go over the tracks are regions of their whole takes at the second under
  the pointer (snapped as a box's move is), the first on the track under it
  and each further one below, a new track where there is none: one entry of
  the history. Files of the project's tree let go there are imported at that
  second and on that track, read where they are; sound files and MIDI files
  are dropped one kind at a time. Files dragged in from the desktop's file
  manager are dropped the same way; onto a page they are copied first into
  its storage's `/dropped/`, and read there: a path from the root, which
  names the same file from whatever folder the document is saved in. A file
  that is there already, byte for byte, is that one and is not copied again,
  so dragged in twice it is one source, as on a desktop. What would land
  under the last track is marked on the row a new one takes.
- **Only the named surfaces take a drop, each with one meaning.** Nothing
  else in a window takes one, with no default over the rest of it, since two
  applications read the same kinds and a default would have to guess which;
  a file of a kind a surface does not take is refused there, the pointer
  saying so. Which application reads which file is said once
  (`clausters_apps::kinds`), and every meaning is a verb the application
  already has, so a drop is one more caller of it. The surfaces:
  - **The audio editor**, over the take or its list of open files: sound
    files, each opened as one more open file, the last one shown.
  - **The multitrack**, over the tracks: as above. Over its list of
    sources: sound files, imported into the sources only, on no track.
  - **The roll**, over the roll: the files a roll reads (MIDI, a sequence's
    own, a score); **the score editor**, over the score: MEI, MusicXML,
    ABC. Each is opened in a window of its own, the window it was dropped
    on left as it is.
  - **The code editor**, over a file's text: the path inserted where it was
    let go, as plain text, from the project's folder for a file in it and
    whole for any other. Over the tabs, or the pane shown while no tab is
    open: a file no application reads, opened in a tab where the gap was.
    Over the project's tree: any file from outside, copied into the folder
    under the pointer; the tree opens nothing dropped on it. Its menu opens
    a file in the other application that reads it, and imports a sound or
    MIDI file into a multitrack open, chosen by its document's name (the
    list is the one open when the menu opens), or into a new one.
- **A multitrack's peaks are a cache.** A take whose peaks file is gone (its `peaks/` deleted while the multitrack is open) is drawn from its samples meanwhile, never blank and never refused, and is measured again into it, the folder made again, when the window comes back to the front. Checked by `the_host_owns_a_multitrack_opened_from_a_file` and, for the drawing, `peaks_deleted_under_a_drawn_take`.
- **A box follows its file.** A take written anew (saved by the audio editor, or by another program) is drawn, measured and played as the file is now, which is what a freeze, a render and opening the multitrack again give; a take pasted into another audio editor's file keeps the samples it had. Each reader is told which version of a file a list is of (`clausters_core::platform::files::version`), so none goes on with what it kept of the one before. A file that is only open, or read, is the one it was: its version is told from the date its storage gives, in a page as on a disk, so a window that comes back with its files as they were measures nothing and says nothing. The multitrack looks when its window comes back to the front (in a dock, when its page or its tab is shown again or the keyboard comes to it), and before a script plays, analyzes, renders or calls a verb that finds what it does in the samples; it says which files it read again, and the peaks of the file before are deleted, so no level is measured off them. What is playing meanwhile goes on: over the file it had open, or, where that one can be read no more (a page), over the one now at the path when it has the same shape. Peaks older than their file, or of another length, are measured again at the open. Checked by `a_take_changed_on_disk_is_read_again_when_the_window_comes_back`, `peaks_of_the_file_before_are_measured_again_at_the_open`, `a_file_replaced_is_answered_by_what_is_there_now`, `a_take_handed_over_again_reads_the_file_that_is_there` and, in a page, `clients/web/tests/apps.html` and `multitrack-editor.html`.
- **The audio editor's working folder is a cache but for its renders.** Deleted while the window is open, the peaks of a file still there are drawn from its samples meanwhile and measured again, the folder made again, when the window comes back to the front; a render the take reads went for good, so the window says so once, and an operation over it (a save, a write, an analysis, an edit that renders it) refuses with why, until an undo goes past the edit that wrote it. Checked by `a_working_folder_deleted_under_the_window` and `a_window_back_measures_what_went_and_says_a_render_once`.
- **A multitrack summary belongs to the multitrack that asked for it.** Source measurements publish together after their operation succeeds. A duplicate completion cannot advance a later batch, and a response from a replaced or closed multitrack cannot attach peaks to its successor, even when the source ids are the same.
- **A multitrack save confirms its captured contents.** The multitrack's destination and checkpoint change only after storage confirms the prepared document. Later edits remain unsaved; conversation and navigation alone do not make it dirty. A save-and-close waits for confirmation, and a failed save keeps the window and the previous destination and checkpoint.
- **A close form goes down with its answer, in every application.** Its Save runs with the window usable: what the form was up for waits for the confirmed write, stays undone if the write fails, and stays undone if the contents moved meanwhile, the status line saying why. Only a save over the file a take reads refuses edits while it runs, since another file takes its place under the list that reads it.
- **A save leaves a whole file or the one it found.** What is written goes beside its name and takes it when it is whole, in every application, export and render, and in both clients' own writes: a full disk, an error or a render called off leaves what was there as it was. A save over a file a take reads renders into the working folder and puts the render in the file's place, the file kept in the folder first, so at every moment there is a whole file at the path, and a program that dies in the middle of a save loses neither.
- **A take pasted elsewhere keeps its samples.** A paste names the files the copy was of, so a save over one of them, in whichever window or file of a list it is made, repoints every take that reads it, its undo order and the clipboard to where the file is kept; and a render is not deleted when the file that made it closes while another take, or the clipboard, still reads it: it goes with the last one.
- **A file open in another window is not saved over.** A save as, or a script's read written to a path, refuses a file another window has open or another row of the same list, and says so: what that window holds would be gone from the disk, and its next save would write over this one.
- **A document is saved over a file of its own format and no other.** A score read from MusicXML or ABC is written as MEI, so it has no file to save to until it is told one: Save opens Save as, offering its name with the extension it is written with, and a script's `save` or `Score.write` with no path refuses. Naming the file itself still writes over it. A sequence's own file is a `.clseq`, whatever it was read from but MIDI, so a score opened in a roll is saved as one, under a name asked for, and the score is left as it was; a roll over MIDI has its MIDI file.
- **Save as in another kind of file writes a copy, and says what it leaves out.** A roll is saved as a sequence, as MIDI or as MEI, by the type chosen or the extension typed, its own kind first (`clausters_apps::notes::file::saves`). In its own kind the file is the window's from then on; in any other it is a copy, so the window keeps its path, its unsaved mark and what waited for a save. Where the kind has no place for part of the sequence (`left_out`), a dialog names it before anything is written. A script that names the path is not asked: the status line says it once it is written, and `EventSequence.left_out` before. The same rule writes a script's `EventSequence.save`.
- **A press that only lets something go leaves its drag to the view.** On the paper of a page the press clears the selection and the same drag pans, so nobody drags twice to scroll; the pointer is the open hand there with or without a selection. An element says it with `Claim::Pass`. Checked by `a_score_says_what_a_press_on_it_does`.
- **What a file loses as it is read is said.** The engraver converts a score of another format to MEI and leaves things out, part of it with no word. What the text of the file says in a way that can be counted is held against the model (`clausters_notation::Score::unread`): a tempo of an ABC takes the value its field counts, and the endings, the tunes after the first and what the engraver logs are said on the status line of the window that opens the file, a page, a roll or a multitrack, as it opens. A file read whole says nothing. Checked by `what_a_score_of_another_format_loses_is_said`.
- **A refused operation corrects its window.** What the abort read back reaches the gesture's answer, beside why, so a picture a gesture moved ahead returns to what the take holds.
- **A view of a multitrack goes with the multitrack.** A roll opened from a multitrack's box edits what that multitrack holds, in that multitrack's order. When the window lets the multitrack go (File > New, Open..., Close File, or its own close) the rolls opened from it close and the order goes with them, so nothing walks or draws a multitrack no window holds; the application goes on. A roll that goes with its multitrack's window is closed as its own close closes it: its application forgets it and whoever asked for it hears it go (found 2026-11-10, when a closed multitrack left its roll's member open).
- **What a window does not do is refused with why.** An application publishes a reading for every verb of the window's table, so a key, an entry or a script's `/gui_verb` that asks for something the structure cannot do says so on the status line. A points editor is the plain case: a curve plays nothing here, has no grid, and its points have no clipboard, so a Ctrl+V over one explains itself and turns nothing into points. Such a verb is read as `absent`: refused with why, and left off the window's key sheet, which lists what the window does. A page reads the verbs of a grid and a mix the same way. A curve's holder may play it: with `on_play` (`onPlay`) set, the window's play is available and calls it, from the space bar or a widget that names the verb. A points editor needs only what it does: no engine, no device, no playback. An editor publishes its readings from the moment its window opens.
- **A change of a window's multitrack asks as a close asks.** File > New, Open... and Close File put another multitrack in the window's place, or none; where the window is the work's one holder and its multitrack has unsaved work, the close form asks first. Its Save changes the multitrack only once the file is written, and not at all if the multitrack moved while it was: what waited for a save is done only over what the save wrote, and a close waits the same way. A window a client holds hands the multitrack back to it instead, and asks nothing. The menu's file verbs name no data a gesture was drawn against, so they are never refused as overtaken, and the window is told the version it draws after the change. A multitrack opened read-only is so alone: the one the window makes or opens in its place saves where its own file is.
- **Content confirmation preserves current presentation.** Showing or hiding an envelope while an edit or history restore waits for I/O remains in effect after confirmation and redraw. Curve visibility is matched by identity against the current file, not restored from the prepared content snapshot.
- **What stands on a take's time follows it.** A cut and a paste of the audio
  editor move the markers, the points of a gain curve not applied and where a
  pasted region begins with the sound they are on, in the same entry; over
  chosen channels no time moves, and nothing does.
- **An applied curve is put away.** Apply renders the gain curve into the take and leaves it at unity, which shows nothing: once the render lands the curve is hidden and the hand is back on the take. A step of the history over the curve shows it, with its panel: an undo of the Apply, of a Reset or a Cancel, or of a point, changes what only the curve shows, and in a window without it would pass for one that did nothing; the Apply done again puts it away again (`AudioEditor::curve_walked`). A step over the samples that moves the curve with them leaves it as the hand has it. What a confirmation tells the window is the whole pane as the editor holds it (its label, the body in hand, whether the curve is shown), never part of it.

- **A roll edits monophonically or not, and the switch is the window's.**
  Monophonic is an option of whoever edits, like snap: the sequence holds
  none of it and flipping it records nothing. On, a gesture never leaves two
  notes of one line (a staff and voice, else a channel) overlapping: a note
  lengthened or moved over the next shortens it from its start (its onset
  moves to where the edited note ends, its end stays), removes it where it
  covers it whole, and shortens the note it starts inside to end there, all
  in the gesture's one entry, so one undo gives every note back. A length
  that reaches the next note does not join them. Off, notes overlap as the
  hand leaves them, exactly as before the switch existed.
- **A roll opened from a box keeps to the part the box plays.** Boxes may share
  a sequence: the passes of a recording under a loop, the halves of a box split.
  The roll edits the notes that **begin** in the box's window, which are the ones
  the box plays; the rest are drawn faint and taken by no gesture, and a verb
  with nothing selected keeps to the part. A note may be drawn or moved out of
  it, and is then one of the others. There is one roll for a sequence, so a
  double click on another of its boxes moves the open roll to that box's part.
  A note selected that stops being taken, by the part, the channel or the voice
  edited, is let go, so no verb acts on a note drawn faint.
  The part follows the box as it is trimmed, slipped, stretched or walked by the
  history. The switch (Edit > Keep to box) is the window's, on as it opens,
  recorded nowhere and refused by a roll of no box. Checked by
  `a_roll_keeps_to_the_part_its_box_plays` and
  `a_roll_of_a_part_edits_the_notes_that_begin_in_it`.
- **A join on a roll is a link, and `J` over notes of one pitch that touch
  still makes them one note.** Over any other selection of a line, `J` joins
  each note into the next without a new attack and Shift+J takes the joins
  away; each is one entry of the sequence's history, and a join is drawn as a
  line from where a note ends to where the next starts. A roll whose owner
  holds the sequence asks it for every join, so the notes made one keep
  their curves; on a page they are a tie.
- **A join keeps the curves of what it joins**, in the roll and in the
  multitrack alike: a curve both had is one curve, measured from the joined
  thing's start, and across a gap between the two (or up to a first point
  the second placed after its start) it holds the first's last value until
  the second's first point; a curve only one had comes as it was. It is the
  inverse of a split, which cuts each curve where it cuts.
- **MIDI has no join.** A note-on there is always an attack, so a sequence
  written in a MIDI format holds no join: `J` over its notes holds one pitch
  on, making the notes of one pitch one note whether they touch or not, and
  refuses notes of different pitches. Only a page (a slur that joins) and a
  sequence for the server hold joins. A conversion says them in the format
  it writes: to MIDI, a join into the same pitch is one note and any other an
  attack; to notation, a join into the same pitch is one note, tied where
  the metre cuts it, and one between different notes a slur that joins.
- **A roll's mode is the window's, and it changes nothing in the sequence.** In
  events mode a roll shows the notes as they are played; in notation mode, the
  page they read as. Two rolls over one sequence may be each in its own. A
  sequence written as a page opens in notation mode and any other in events
  mode, and *Notation mode*, the Notation menu's first entry, goes from one to
  the other. An edit in notation mode is made on the page and written back to
  the sequence as what it changed there: a note it did not touch keeps the time,
  the length and the velocity it was played with. One written for MIDI has no
  notation mode, refused naming the conversion that gives it.
- **What a page needs and the sequence does not say is asked once.** Turning the
  mode on opens a dialog with the meter, the key signature, the shortest value,
  the tuplets and the writing, each filled in with what the notes suggest; what
  the sequence says already is shown and not asked, and with nothing to ask
  there is no dialog. The answer is kept in the sequence as one entry of its
  history. A script says it in the call and is asked nothing.
- **Nothing the roll does changes a sequence into MIDI, or MIDI into a
  sequence.** Going from one to the other is a **conversion into a copy**,
  opened in a roll of its own and untitled, the sequence the roll edits left as
  it was, since MIDI has no word for part of what a sequence holds. *Convert to
  MIDI 1.0*, *to MPE* and *to MIDI 2.0* leave the notation out and keep what
  sounds, refused with why where a curve has no spelling in the spec, and
  *Convert to sequence* keeps both lengths, the joins and every curve. A
  conversion to what the roll edits already is refused.
- **What the notation mode shows** (the system, a part, a staff) and the voice it
  edits are the window's.
- **A page's beams are written, never left to whoever draws it.** An edit ends
  with the beams the groups of each measure give, in the document like any other
  line, and leaves the groups a hand beamed otherwise and the ones a file was
  written with.
- **A sequence has one reading, whoever opens it.** A page over it, its notation
  mode, its file and what the conversion's form opens with take the meter, the
  shortest value and the tuplets from the same place (`Transcription`), and a
  tuplet nobody asked for is read only in the beats its notes are on exactly.
- **A note's level is written by the key it states.** A velocity stays a velocity
  and an amplitude an amplitude, and a note made among notes that state only
  amplitudes states one: a page reads the two on different scales, so a note
  changed from one to the other would be read as softer while it sounds louder.
- **A note drawn is as loud as the one nearest it in time**: the one before
  where two are as near, the loudest of a chord, and a velocity of 100 where
  there is none.
- **An edit on a page over a sequence is written in the sequence's format, and
  does not change it either.** A note written there takes both its lengths in a
  sequence of events and what it sounds alone in MIDI, and a curve MIDI has no
  spelling for is left out. What the format has no word for (a spelling, an
  articulation, a slur, how a silence is written) is kept beside it in the
  sequence, and the page after the edit is the page read again; a MIDI file
  says none of it. So the notes are written one way whatever order they came
  in, and an undo gives the page back as it was.
- **A roll has a file of its own unless it is a view of another window's
  sequence.** Its File menu takes the multitrack's shape: New, Open... and
  Close File whoever holds the sequence, and Save, Save as... where the
  window is its sequence's only holder -- a roll opened by
  `clausters-gui --roll`, over a conversion's copy, or by a client that does
  not keep the sequence. There the title wears the unsaved mark, and a
  close or a change of file with changes the file does not hold asks first,
  as every application's window does (`crate::file`, the score editor's
  rule written once). Save writes its own kind of file: a Standard MIDI
  File for MIDI 1.0 and MPE, a Clip File for MIDI 2.0, and for every other
  sequence a file of its own, which holds all of it. No save changes what the
  roll edits: another kind of file is a copy, and going from MIDI to a sequence a
  conversion. A roll over a client's sequence hands it back when New,
  Open... or Close File put another in its place, as a multitrack does, and
  saves nothing. A roll over a multitrack box's sequence, or opened beside
  another window over its sequence, is a view of that window's document:
  it has no file verbs and refuses them with why, as a page over a sequence
  does.
- **In notation mode a gesture writes what a page writes.** An onset lands on
  the reading's grid and a length on a written value; a note drawn is in the
  voice edited; a velocity moved is written as the dynamic it is nearest; and
  what each note sounds is derived from the page in the same entry, so it is
  heard at once. Where a part writes its polyphony in voices, two notes of one
  voice overlap only as a chord, and a gesture that leaves any other overlap
  is refused with why. A note of a voice other than the one edited is drawn
  faint and is not taken by a press or a marquee.
- **A window with a time axis has one time ruler, and its unit is the
  window's.** The multitrack, the roll and the audio editor compose the same
  strip (`clausters_apps::ruler`): over the tracks and over the roll, under
  the take in the audio editor, drawn as its mirror there so its marks face
  the views. The views under it draw no strip of their own and count their
  readouts in its unit. View > Ruler (a client's `ruler`) chooses bars and
  beats, minutes and seconds, samples or a timecode at a standard frame
  rate (`clausters_core::timing::timecode`, the one rule the clients'
  `timecode` binds too), recorded nowhere; bars and beats
  are the multitrack's and the roll's default, seconds the audio editor's,
  where bars and beats are refused since a take has no tempo. In bars and
  beats every label is `bar:beat` at every zoom, and a meter stated that is
  the one in force changes none of them. A press on the
  strip is the window's: a click places the position cursor and Shift and a
  drag sweeps a time range.
- **A time range is the ruler's, and is over the whole stack.** On a
  multitrack and a roll it is swept only on the ruler, with Shift (the
  ruler's table, `GestureMap::of_kind`); a drag on the tracks or the grid
  selects what it covers and never sweeps one. On a multitrack it names no
  rows: it is over every track, those added while it lasts included, and
  is drawn down the whole stack (`MultitrackEditor::area`). A delete, a cut
  and a copy act on the boxes held, then on the range, then (the delete) on
  the tracks held; one picked from the menu over a range or over a track is
  that item's, whatever else is held. A track's menu over one of several
  tracks held acts on all of them where an act takes several (Delete, Freeze,
  Unfreeze), and on that track where it is about one (its name, its curves,
  its place). The audio
  editor, whose view holds samples and nothing placed, keeps its plain drag
  on the take for the range. *(Decided 2026-12-12: a range swept with Alt
  on the tracks covered the rows it crossed.)*
- **A value ruler is the same ruler on the other axis, and stands where the
  window reads it.** The audio editor stands its take's and its
  spectrogram's value rulers on the right of the views, beside the meter,
  whose decibel ladder stands on its right too;
  the views keep no strip of their own, so the take starts at the window's
  edge of the views and its first sample sits there. Each ruler draws its
  view's own unit, window and rows, at the heights of the view's rows -- a
  tick and the sample it names agree to the pixel -- and the take's rules
  the body in hand, a curve's `[min, max]` while the envelope is edited. To
  the hand it is the view's vertical: a drag pans it, the wheel zooms it, a
  press on a folded channel's name unfolds it, and a click on an open one's
  chooses the channel an edit acts on.
- **An edit of some channels never moves the others.** With channels chosen
  (a click on a channel's ruler, Ctrl to take one beside another, the Edit
  menu's Edit channel), a copy is as wide as they are, a cut and a delete
  leave silence in them, a paste goes over what they hold, and a process, a
  reverse, a mix and the gain curve act on them alone, heard as they will
  sound. The take keeps its length unless a paste or a mix runs past its end,
  its markers stay, and the channels left out are dimmed and outside the
  selection's band. Which are chosen is the window's and no edit, and the menu
  checks them. What a hand writes lands under it, so the pencil and a sample
  moved are refused over a channel left out; a selection, a region's or a
  brush's, says when and at which frequencies, over whichever row it is drawn,
  and the channels chosen say where.

- **How many channels a take is goes with its history.** Swapping them, making
  it mono and the channel matrix are edits of the whole take, whatever is
  selected or chosen, one entry each, and an undo brings back the channels
  there were, drawn again with a row and a meter for each. The rows folded and
  the channels chosen are let go of when the number changes, since they named
  others. Only an order that mixes nothing is made without a render.

- **A take's rate and its depth go with its history too, and a file's do
  not.** Resample and Convert bit depth are edits of the whole take, heard from
  then on and taken back by an undo; a Save As at another rate or depth writes
  the file so, leaves the take and its history as they are, and is what the
  saves after it repeat. At another rate everything placed stays at its instant:
  the cursor, the selection, the view, the region of the spectrum (unless the
  rate has no room for its band) and the markers. A save with no edit since a
  conversion writes the samples heard, bit for bit.

- **A dither is of 16 and 8 bits, and is asked for.** Every form with
  the field disables it while a depth that takes none is chosen, as the depth
  changes, and a script that names one with such a depth is refused. The same
  holds of every format of a file: a render that lands on the multitrack
  disables them and refuses them. Every form that writes sound offers all the
  kinds, rates and depths there are, from `kinds`. The
  default is none, so a file opened in 16 bits and saved with no edit is the
  file it was.

- **A region of the spectrum is the selection's second axis, and belongs to the
  view it was swept in.** The tool in hand (the keys 1 to 4, the toolbar, View >
  Spectrogram tool; a client's `spectral`) is a drag over the spectrogram and
  never over the waveform, which always sweeps time. A band goes with the span
  it was swept with: any other selection, in either view or from a script, has
  none. An edit of the region changes nothing further than one analysis window
  from it, nor any channel left out; Delete over it erases it and removes no
  time, and what takes whole stretches of time (reverse, a process) is refused
  with the reason rather than done over every frequency. A brush selects
  nothing. It is a circle, drawn at the pointer at its width while it is in
  hand, and a stroke is the area it has covered, filled evenly: a stroke that
  goes over the same place again covers it once, in the picture and in the
  edit, and another stroke is another edit. In a pane the layer whose axis the band is on draws it, and
  the pane draws no span of its own.

- **A region alone is one sound, whatever is done with it.** It is what a cut of
  the region takes out, rendered into a file: the take with the region cut and
  the region alone add up to the take. It sounds up to one analysis window past
  the region on each side. Hearing it alone (Process > Solo region) is the
  window's switch and no edit: the transport, the loop and the cursor do what
  they do over the take, the rest of which is silent, and a region selected while
  it is on is rendered as the hand lets go, the one before heard until then: what
  plays stays on its span, and goes to the start of the new one once it is there
  to be heard. The gain curve over it renders nothing again. With
  no region selected the take is heard as it is. A stretch of time with no band
  is edited and measured over every frequency; it is not heard alone, since it
  is heard as it is. Copy puts it on the clipboard,
  and Cut takes it out too and no time with it; mixed at the region's start it
  lands where it was, and a paste puts all of it at the cursor. Measured, its
  level and its energy are over the region's own time. What it measures is of that region and
  that take: another selection or an edit clears it.

- **A plain press on the roll is its tool's, and the modifiers are every
  tool's.** The window's tool (the keys 1 to 5, the toolbar's icons, the
  Edit menu's Tool; a client's `tool`) says what a press with no modifier
  does on the grid, the pointer until another is chosen; it is the window's,
  like the snap switch, and records nothing.

  | Gesture | Pointer (1) | Pencil (2) | Eraser (3) | Scissors (4) | Stretch (5) |
  |---|---|---|---|---|---|
  | Click on a note | selects it alone | as the pointer | takes it away | cuts it where clicked, the selection with it when it is in it | as the pointer |
  | Drag a note | moves it, or the selection it is in; by an edge, resizes them | as the pointer | erases every note crossed | | scales the selection (or the note) in time from its first onset, by how far its end moves |
  | Click or drag on empty grid | sweeps the notes in the rectangle | makes a note there, the drag its length | erases every note crossed | sweeps, as the pointer | sweeps, as the pointer |
  | Double click on empty grid | makes a note there, as long as the grid's step | as a click | | | |

  With any tool: **Ctrl** and a click adds a note to the selection or takes
  it out, and **Shift** and a click that moves no velocity selects the
  rectangle from the selection to it (the selection's rule, below);
  **Alt** on empty grid makes a note and on a note erases, the drag going on
  erasing; **Shift** and a vertical drag is the velocity. A note made is
  selected.
  Over a clip's body in the multitrack, empty grid is the clip's, so no tool
  makes a note there.

- **The roll's verbs, case by case.** A verb means one thing in each of the
  roll's four cases: events or notation mode, and monophonic or polyphonic
  editing. The option only decides what a gesture that places a note does to
  the notes of its line it covers, so it has its own column; a row with
  nothing there is the same either way. A key in the table is the default
  the key table gives, which a user changes. Each row names its tests.

  | Verb or gesture | Events mode | Notation mode | Monophonic | Refused | Tests |
  |---|---|---|---|---|---|
  | Draw: the pencil's press or the pointer's double click on empty grid, or Alt there with any tool; the drag sets the length | a note as long as drawn, its `sustain`; it holds no `dur`, since nobody wrote a length | onset on the reading's grid, length a written value, in the voice edited, its pitch spelled by the key, its sound derived | the notes it covers in its line are shortened or taken away | in notation, an overlap in a voice of a part that writes voices, but as a chord | `alt_adds_and_removes_a_note`, `a_new_note_and_a_new_velocity`, `a_note_in_notation_mode_lands_on_the_grid_and_a_written_value`, `notes_of_one_voice_overlap_only_as_a_chord_unless_written_with_ties`, `a_monophonic_gesture_shortens_what_it_covers_in_its_line` |
  | Move: drag a body, a selected one moving the selection | its time and its pitch, the pitch family kept coherent | onset on the grid, the pitch spelled again | as Draw | as Draw | `a_moved_note_writes_its_key_with_coherence`, `a_block_moves_together_and_an_unselected_note_alone`, `a_note_in_notation_mode_is_written_and_its_sound_derived` |
  | Resize: drag an edge, a selected one's resizing the selection | what it sounds (`sustain`) alone, a `dur` a pattern stated left as it is | the written value | as Draw | as Draw | `a_hand_in_midi_mode_changes_the_sounding_length_alone`, `a_length_is_written_as_its_value`, `an_edge_of_a_selected_note_resizes_the_selection` |
  | Level: Shift and a vertical drag | the velocity | the dynamic nearest it | | | `a_new_note_and_a_new_velocity`, `a_note_in_notation_mode_lands_on_the_grid_and_a_written_value` |
  | Select: a click, Ctrl or Shift and a click, a marquee, Ctrl+A | every note of the channel edited; another channel is drawn faint and not taken | the voice edited; another voice is drawn faint and not taken | | | `a_note_of_another_voice_is_drawn_faint_and_not_taken` |
  | Select by pitch, channel, voice or staff | every note of the channel edited sharing it with a selected one | among the voice edited | | nothing selected | `a_selection_by_data_marks_every_note_that_shares_it`, `a_selection_by_pitch_is_the_window_s_and_records_nothing` |
  | Delete, cut (Delete, Ctrl+X); erase (the eraser, or Alt on a note, and the drag on) | the notes go, and the joins naming them | the same, and the slurs of their lines follow | | | `removing_a_note_leaves_its_neighbours_theirs`, `an_alt_drag_from_a_note_erases_what_it_crosses`, `a_note_moved_before_the_one_it_went_on_from_is_joined_no_more` |
  | Paste (Ctrl+V) | at the cursor, as new notes | as new notes in the voice edited | as Draw | as Draw | `the_block_keys_quantize_delete_and_travel_through_the_clipboard` |
  | Split (E, or the scissors at the click) | each selected note across the cursor cut in two, with its keys and curves on both halves | the same, cut on its written length, both values written again | | the cursor inside no selected note | `a_split_note_keeps_its_keys_and_its_curves_on_both_halves`, `a_written_note_is_split_on_its_value_and_both_halves_are_written_again`, `a_split_is_the_documents_in_either_mode`, `a_roll_that_speaks_joins_asks_its_owner_to_split_the_selection` |
  | Join (J) | notes of one pitch that touch become one, with their curves; any other selection of a line goes on, each note into the next, with no new attack; in a MIDI format, notes of one pitch become one | the same, notes of one pitch that touch a tie, the line's slurs written again from its joins | | no line holds two of them one after the other; in a MIDI format, notes of different pitches | `joins_are_drawn_and_edited_by_the_notes_named`, `notes_of_one_pitch_that_touch_join_as_one_note_with_their_curves`, `a_roll_that_speaks_joins_asks_its_owner_to_join_the_selection`, `a_join_from_the_roll_in_midi_holds_one_pitch_on` |
  | Unjoin (Shift+J) | the joins among the selected notes go | the same, and the slurs that joined them | | nothing selected | `a_join_from_the_roll_is_an_edit_of_the_sequence` |
  | Transpose: Up, Down; Ctrl+Up, Ctrl+Down | a semitone, spelled in the key signature; an octave | a step of the key, with the sign the key writes there as on a page (`notation::stepped`); an octave, the sign kept | | no note to move | `a_transposition_in_midi_mode_moves_the_selection_or_every_note`, `a_step_in_notation_mode_is_a_step_of_the_key` |
  | Quantize (Q) | the selected onsets, or every one, onto the grid | | | no grid, or nothing off it | `a_verb_that_acts_on_nothing_says_why_rather_than_nothing` |
  | Slur, slur joined or attacked, tie, staccato, pedal (S, Shift+S, T, `.`, P) | refused: a mark is written on a page | written over the selection and heard at once; a tie makes two touching notes of one pitch one event | a slur is drawn joined, else attacked | in events mode; nothing selected | `the_pages_marks_are_written_over_the_selection`, `a_page_s_mark_waits_for_the_notation_mode` |
  | Tenuto, accent, marcato, breath (`-`, `>`, `^`, `,`) | refused: a mark is written on a page | on where a selected note lacks it, off where all have it, heard at once (a breath lets the note go before the next attack); drawn over the box, the breath at its end, with the engraver's symbols where the host holds one | | in events mode; nothing selected | `the_pages_marks_are_written_over_the_selection`, `a_page_s_marks_are_drawn_with_the_engraver_s_symbols` |
  | A dynamic, pp to ff, or none (the Notation menu's Dynamic) | refused | written on each selected note, or taken away; the level derived from it; drawn under the box | | in events mode; nothing selected | `the_pages_marks_are_written_over_the_selection` |
  | Display settings (View) | the panel beside the roll: how the slurs, a note's marks, the pitch line, the notes' curves, the velocities and the lanes offered are drawn, and how tall the lane is, the window's, recorded nowhere | the same; the slurs and the marks are drawn here alone | | a value none of the settings takes | `the_display_panel_sets_how_the_roll_draws_and_records_nothing` |
  | Color by voice, staff or part | refused: switch to notation first | the tint each note is drawn with, the window's, recorded nowhere | | | `a_notes_tint_is_its_voice_its_staff_or_its_part` |
  | The lanes: the tabs right over the lane, drawn by the roll | the velocities of the channel edited, a curve through each note's at its start as the other lanes are curves (or a bar per note, a display setting), or a curve of the sequence, one at a time with its value ruler; the window's, recorded nowhere | the same, the velocities of the voice edited | | | `the_lanes_are_chosen_by_their_tabs_and_a_curve_added_is_one_entry` |
  | The divider over the lane, dragged | the lane's height, the plane taking the rest, neither under a least one; kept as the roll is resized; the window's, recorded nowhere | the same | | | `the_divider_over_the_lane_sizes_it` |
  | Velocities: a point of their curve dragged (a bar, drawn so), or a drag across the lane | the velocity of every note that starts there at that value (a bar's one note), or the selection's together when it is selected; across the lane a ramp, each note taking its value at the note's start; with the pencil the stroke is drawn freehand and read the same; one entry | the same, over the voice edited | | | `a_point_of_the_velocity_curve_is_a_chord_s`, `a_velocity_bar_is_dragged_and_a_ramp_drawn_across_the_lane`, `the_pencil_draws_velocities_where_it_crosses_them` |
  | A curve's lane: a drag across it, off its points and its line | a ramp from the press to the pointer over the span between them; with the pencil the stroke freehand, in as few points as pass it within a pixel, and a click of it adds a point; the curve outside the span keeps its values; one entry; on its line the drag bends it and a point is moved | the same | | a press that does not move is no edit | `a_ramp_is_drawn_across_a_curve_s_lane`, `the_pencil_draws_a_curve_freehand`, `a_ramp_is_drawn_over_a_curve_stated_under_it` |
  | Add a curve: a channel's (CC 1, CC 11, bend, pressure) or the selected notes' (bend, pressure, timbre); remove the curve shown | one entry, one point at the parameter's resting value; a channel's on the channel edited, else the first selected note's | the same | | what the format cannot say, with why (under MPE a channel's bend); a note that has one of the kind; no curve shown | `under_mpe_a_notes_timbre_is_added_and_a_channel_bend_refused`, `a_curve_is_removed_by_its_name_and_not_added_twice`, `a_channel_curve_goes_on_the_channel_edited` |
  | The channel edited: all, or 1 to 16 (the Edit menu's Channel) | what a press, a selection and the velocity lane take, and what a note drawn or pasted and a channel's curve added land on; the window's, recorded nowhere; every channel at first | refused: a page is edited a voice at a time | | under MPE, where a channel is one note's | `a_roll_in_midi_mode_edits_the_channel_chosen`, `the_midi_mode_edits_the_channel_chosen` |
| Show system, part or staff; edit the staff above or below; voices 1 to 4 | refused: switch to notation mode first | what is shown and the voice edited, the window's, recorded nowhere | | past the top or the bottom staff | `the_notation_mode_shows_a_staff_and_edits_a_voice_of_it` |
  | Polyphony in voices or with ties | refused | every part written so, one entry; nothing heard changes | | | `a_note_in_notation_mode_is_written_and_its_sound_derived` |
  | The panel: the inspector and the list of events (View menu) | the selected notes' time, length, pitch, velocity and channel; every event, its time as bar and beat | the same, a row with its written value, staff and voice; a value typed lands as the mode writes it | as Draw, for a value typed | no note selected, for a value typed | `the_panel_follows_the_roll_and_edits_through_it`, `the_inspector_shows_what_the_selection_shares_and_a_change_of_what_it_does_not`, `a_change_moves_every_note_by_the_same`, `a_value_typed_is_reported_on_every_selected_note`, `a_roll_that_tells_its_marks_says_each_change_once` |
  | Keep to box (the Edit menu) | the notes that begin in what the box plays, or the whole sequence; the window's, recorded nowhere | the same | the notes out of the part are left as they are | a roll opened from no box | `the_box_switch_is_the_window_s_and_a_roll_of_no_box_refuses_it` |
  | Notation mode (the Notation menu's first entry) | asks what the page needs and the sequence does not say, and shows the page; no note changes | back to events mode | | a sequence written for MIDI; while it records; a meter that is not one | `the_notation_mode_shows_a_take_as_its_page_and_leaves_it`, `an_edit_in_notation_mode_leaves_the_rest_of_the_take_as_played`, `midi_has_no_notation_mode`, `the_notation_mode_asks_once_for_what_is_not_said`, `a_script_turns_the_notation_mode_on_with_what_it_says`, `a_meter_that_is_not_one_is_refused_in_the_dialog`, `a_roll_asks_what_its_page_needs_before_the_notation_mode` |
  | Convert to sequence, to MIDI 1.0, to MPE, to MIDI 2.0 (the File menu) | a copy, in a roll of its own; the sequence unchanged | the same | | what the roll edits already; a curve the spec cannot say | `midi_converts_to_a_sequence_and_a_sequence_is_one`, `converting_a_page_to_midi_opens_a_copy_and_leaves_the_page` |
- **A freed list leaves no pending picture request.** Closing or rebinding
  the last view of a file list retires its summaries and reads. A new window's
  clip waveforms can load immediately; requests to lists that no longer exist
  cannot occupy its fetch queue.
- **A render onto the multitrack touches what it took in, and is heard once.**
  What is muted or removed is the boxes rendered, or what of them is inside the
  time range, never the rest of their track; a mute curve that would undo it is
  put aside, kept; a new take lane holds a copy of what was not rendered. A
  render taken after a stage that does something is refused where it would land
  in front of that stage again. Checked by the tests of
  `clausters_document::multitrack::render`.
- **A track frozen sounds as it did.** What rings on past its last region (an
  effect's echo, a note's release) is in its render, up to the multitrack's end
  (`render::rings`). Checked by
  `a_frozen_track_plays_its_render_and_unfreezes_to_what_it_was`.
- **What reads a frozen track reads its render.** The render stands for its
  boxes and its effects together, so a send taken before the effects has them
  too while the track is frozen, and is as it was once it is not. The fader,
  the pan, the mute and the sends stay the hand's.
- **What a depth of integers cut is said, by every write.** A save and an
  export say by how much what passed full scale was cut
  (`kinds::cut_at_full_scale`). Checked by `a_render_says_what_its_depth_cut`.
- **A panel shown again is as it was left**, with its sizes and its places,
  for as long as its window is open. Checked by
  `a_panel_shown_again_is_as_it_was_left`.

## Checking a change

A change to an application is checked, by test where the host allows it and
by eye on the example pair where it does not, against:

1. two windows open over two objects: time, cursor and meter stay apart;
2. zooming out as far as the axis allows, on a take and on an empty file;
3. zooming and panning the vertical, with one channel, two, and enough to
   overflow, in every view the View menu offers and with each body in hand;
4. the behavior the change did not touch: play, stop, loop, the selection,
   save, undo.
