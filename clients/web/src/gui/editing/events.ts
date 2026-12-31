/**
 * Editing an event sequence on a roll: the notes editor (mirrors
 * `clausters/gui/editing/events.py`).
 *
 * What it opens is an `EventSequence` -- events as concrete data, each with an
 * id. `edit` opens a `Timeline` by rendering it first (`Timeline.renderEvents`):
 * the roll edits the events the timeline produced, never the timeline.
 *
 * **The roll is an application of the GUI host's**, as the audio editor and the
 * multitrack are: the window, what each gesture does to the sequence, the entry
 * it leaves, and the playback all run in the host's process, and this is its
 * handler ({@link HostedEditor}). The page's sequence is the window's while one
 * is open, and when the last window over it goes it holds what that window left
 * it as.
 *
 * **It sounds in the application**: the sequence is the data of an event lane on
 * a transport of the window's own, so playing it moves no multitrack and no other
 * window, and a pause, a stop and a locate are the transport's. An edit sends the
 * lane its new data, so a note moved ahead of the line is heard where it lands,
 * and what is sounding keeps its release. The space bar over the window plays and
 * pauses. A note names the def it plays with: the application's engine knows
 * `default`, and a def sent to a client's server is not there.
 *
 * @module
 */

import type { TempoMap } from "../../base/time.ts";
import { EventSequence, writingOf } from "../../seq/sequence.ts";
import type { SeqEvent, Writing } from "../../seq/sequence.ts";
import { MidiItem } from "../../seq/event.ts";
import { Timeline } from "../../seq/timeline.ts";
import type { PlayDestination } from "../../seq/timeline.ts";
import { Held, HostedEditor, HostedTransport } from "./hosted.ts";
import type { HostedEditorOptions, Leg, RulerUnit } from "./hosted.ts";
import { Counting, counting } from "./counting.ts";
import { Marking, marking } from "./marking.ts";
import type { End, Pass } from "./playback.ts";

/** Who has a sequence, and which of the window's the page's copy of it is. */
class HeldSequence extends Held {
    /**
     * The version of the windows whose sequence the page's copy is equal to,
     * or `null` while nothing says it is equal to any.
     */
    version: number | null = null;
    /** The page's changes the window has not answered. */
    unanswered = 0;
}

/** A change the window took, with the versions before and after it. */
interface Versioned {
    answer: unknown;
    from: number;
    version: number;
}

/** Who has each sequence. */
const heldSequences = new WeakMap<EventSequence, HeldSequence>();

/** Who has `sequence`: made once, per sequence. @internal */
export function heldOf(sequence: EventSequence): HeldSequence {
    let held = heldSequences.get(sequence);
    if (held === undefined) {
        held = new HeldSequence();
        heldSequences.set(sequence, held);
    }
    return held;
}

/**
 * **A window that shows a sequence**, a roll or a page over one: the sequence the
 * window's from when the first opens, and the changes the page makes through its
 * objects entries of the history the window walks.
 *
 * @internal
 */
export abstract class SequenceHandler extends HostedEditor {
    /** Whether a hand has changed the data since this was last cleared. */
    dirty = false;

    protected override changedByHand(): void {
        this.dirty = true;
    }

    /** The sequence the window shows, or `null`. */
    protected abstract readonly shown: EventSequence | null;

    protected override heldBy(): Held {
        return heldOf(this.shown as EventSequence);
    }

    protected override taken(): void {
        (this.shown as EventSequence).window = this;
    }

    /** A window over the sequence went: another answers for it, or, the last gone, it holds what that window left it as. */
    protected letGo(left: Record<string, unknown> | null): void {
        const sequence = this.shown as EventSequence;
        sequence.window = heldOf(sequence).live() as SequenceHandler | null;
        if (sequence.window !== null) return;
        const written = left?.sequence;
        if (written !== null && typeof written === "object") {
            sequence.holdWritten(written as Record<string, unknown>);
        }
    }

    protected override async readBack(held: Record<string, unknown>): Promise<unknown> {
        const written = held.sequence;
        return written !== null && typeof written === "object" ? EventSequence.fromData(written) : null;
    }

    /**
     * A change the page's sequence made, `taken` its answer: an edit of the
     * window's under `label`, sent after the ones before it -- or, inside an
     * {@link WindowHistory.entry}, kept for the entry's end as the edits that
     * make it again and put it back.
     *
     * @internal
     */
    forward(intent: Record<string, unknown>, label: string, taken: { forward?: unknown; current?: unknown }): void {
        const call = { verb: "apply", intent, inverse: false };
        if (this.legs === null) {
            this.change({ label, call });
            return;
        }
        this.change({ record: false, call });
        this.legs.push({ forward: taken.forward, backward: taken.current });
    }

    /** @internal */
    protected override recordLegs(legs: Leg[], label: string): void {
        this.change({ label, call: { verb: "record", legs } });
    }

    /**
     * A change of the page's the window makes too, by the function the page
     * made it by: made on the version the page's copy is at, both hold the
     * same sequence after it, and the copy is not read again.
     */
    private change(args: Record<string, unknown>): void {
        const held = heldOf(this.shown as EventSequence);
        held.unanswered += 1;
        this.send("handle", { ...args, versioned: true }, (taken: Versioned | null) => {
            held.unanswered -= 1;
            const refused = (taken?.answer as { applied?: boolean } | null | undefined)?.applied === false;
            if (taken === null || refused || taken.from !== held.version) return false;
            held.version = taken.version;
            this.sequenceChanged();
            return true;
        });
    }

    /** The window's sequence took a change of the page's, and the page's copy of it is the window's still. */
    protected sequenceChanged(): void {}

    protected override strayed(): void {
        super.strayed();
        if (this.shown !== null) heldOf(this.shown).version = null;
    }

    /** Brings the sequence the page holds to the window's, where it may be other. */
    protected async followSequence(): Promise<void> {
        const sequence = this.shown;
        if (sequence === null) return;
        const held = heldOf(sequence);
        if (held.version !== null) return;
        const read = (await this.asked("handle", { call: { verb: "state" }, versioned: true })) as Versioned;
        // a change the page made meanwhile is not in what was read, and the
        // sequence is read again after it: it lands on a version this copy is not at
        if (held.unanswered > 0 || read.answer === null || typeof read.answer !== "object") return;
        sequence.holdWritten(read.answer as Record<string, unknown>);
        held.version = read.version;
    }
}

export interface NotesEditor extends Marking<SeqEvent[], Iterable<SeqEvent>>, Counting {}

/**
 * **An event sequence on a roll, in the GUI host's application, and this page its
 * handler.**
 *
 * **What is marked** (`selected`, `select`, `unselect`) is the events on the
 * roll -- by a click, Shift+click or a marquee -- as the `SeqEvent` objects
 * they are, in beat order. The window's, not the sequence's: it enters no
 * history and each window has its own, and it is empty with no window open.
 * (The time range a sweep leaves is the transport's `span`.)
 */
export class NotesEditor extends SequenceHandler {
    protected override readonly app = "notes";
    /** The sequence the roll edits, the one the editor was opened over. */
    readonly structure: EventSequence;
    protected override readonly shown: EventSequence;
    /** Whether a hand may edit the notes (`false` for a rendering). */
    readonly editable: boolean;
    /** Whether the roll paints incoming MIDI into the sequence. */
    readonly midiIn: boolean;
    /** The roll's vertical axis, `"midi"` or `"hz"`. */
    readonly yAxis: "midi" | "hz";
    /** The timeline a play to a destination of its own (a MIDI port) runs. */
    #elsewhere: Timeline | null = null;

    constructor(sequence: EventSequence, options: NotesEditorOptions = {}) {
        super("Notes", options);
        this.structure = sequence;
        this.shown = sequence;
        this.editable = options.editable ?? true;
        this.midiIn = options.midiIn ?? false;
        this.yAxis = options.yAxis ?? "midi";
    }

    protected override openingOptions(beside: HostedEditor | null): Record<string, unknown> {
        const options: Record<string, unknown> = {
            domain: this.yAxis,
            editable: this.editable,
            midi_in: this.midiIn,
        };
        if (beside === null) options.sequence = this.structure.data();
        return options;
    }

    protected override settle(left: Record<string, unknown> | null, last: boolean): void {
        void last;
        this.letGo(left);
    }

    protected override catchUp(): Promise<void> {
        return this.followSequence();
    }

    /** The sequence the roll edits -- the one the editor was opened over. */
    get sequence(): EventSequence {
        return this.structure;
    }

    /** The sequence's own tempo map, which the roll's axis is drawn through. */
    tempoMap(): TempoMap | null {
        return this.structure.tempoMap;
    }

    // ---- playing it ----

    /**
     * **The transport the window plays on** ({@link HostedTransport}), as the
     * object a page plays, its verbs about this window's pass and in the
     * sequence's beats -- the span is the band a Shift+drag sweeps on the roll's
     * ruler, the loop switch is `L`, and each side reads what the other set. Each window
     * over the sequence has its own, given back with it.
     */
    get transport(): HostedTransport {
        return new HostedTransport(this);
    }

    /**
     * **Where a pass ends**, as on a multitrack's transport: `null` by default --
     * the transport rolls on past the last note until it is stopped -- or
     * `"contents"`, where the last note ends, or a beat, an **end marker**.
     */
    async setEnd(end: End): Promise<void> {
        this.#end = end;
        await this.act("end", { end });
    }

    /** Where a pass ends, as {@link NotesEditor.setEnd} last set it. */
    async end(): Promise<End> {
        return this.#end;
    }

    #end: End = null;

    /**
     * **A new, empty sequence in the window**, as its File > New puts one
     * there. The document is another one, not an edit: the window lets go of
     * the sequence it was opened over, which holds what the window left it as,
     * as a close leaves it, and the window goes on as the host's own. A roll
     * over another window's sequence has no file of its own, and this rejects.
     */
    async newFile(): Promise<void> {
        await this.act("new_file");
    }

    /**
     * **The sequence in the file at `path` in the window** (a Standard MIDI
     * File, a Clip File, a sequence's own, MEI), as its File > Open opens one, letting go of the
     * sequence it was opened over as {@link NotesEditor.newFile} does. A file
     * that does not read rejects and leaves everything as it was.
     */
    async openFile(path: string): Promise<void> {
        await this.act("open_file", { path: this.sent(path) });
    }

    /**
     * **No sequence in the window**, as its File > Close File leaves it,
     * letting go of the one it was opened over as {@link NotesEditor.newFile}
     * does.
     */
    async closeFile(): Promise<void> {
        await this.act("close_file");
    }

    /**
     * **Write the window's sequence to its file** -- `path`, which is then the
     * window's, or the one it was opened from or last saved to -- and answer
     * the path. The File menu's Save, as a method: the application writes it,
     * so the window's unsaved mark goes and its Save goes on naming this file.
     * With no `path`, a window with no file rejects, and so does a file
     * another program changed since it was read: naming the path, this one
     * included, writes it. ({@link EventSequence.save} writes the script's
     * sequence, not the window's.)
     */
    async save(path: string | null = null): Promise<string> {
        const answer = (await this.act("save", path === null ? {} : { path: this.sent(path) })) ?? {};
        return String(answer.destination);
    }

    /**
     * **Play the sequence** from `beat` -- or from the position cursor, or the
     * start -- on its window's transport.
     *
     * It is the audio editor's pass: `range` -- `[start, end]` in beats, a time
     * range a sweep left -- plays from its start to its end, going back to
     * `beat`; `looping` loops the range, or with none every note; with neither
     * the pass ends where {@link NotesEditor.setEnd} says.
     *
     * `destination` is a MIDI port of this client's, apart from the
     * application's ({@link NotesEditor.setMidiOutput}): the sequence is played
     * on this client's clock to that destination instead of on the window's
     * transport, as the MIDI messages a file of it holds, and an edit is heard from the next
     * play.
     */
    async play(beat?: number, destination?: PlayDestination, pass: Pass = {}): Promise<this> {
        if (destination !== undefined) {
            const played = new Timeline(
                this.structure.midiMessages().map(([at, message]) => [at, MidiItem(message)] as const),
            );
            const map = this.structure.tempoMap;
            if (map !== null) played.map = map;
            played.play({ at: beat ?? 0, destination });
            this.#elsewhere = played;
            return this;
        }
        const args: Record<string, unknown> = { looping: Boolean(pass.looping) };
        if (beat !== undefined) args.beat = Number(beat);
        if (pass.range !== undefined && pass.range !== null) args.range = [Number(pass.range[0]), Number(pass.range[1])];
        await this.act("play", args);
        return this;
    }

    /** Pause where it stands: a `resume` carries the notes on. */
    async pause(): Promise<this> {
        if (this.#elsewhere !== null) {
            this.#elsewhere.pause();
            return this;
        }
        await this.act("pause");
        return this;
    }

    /** Roll again from where it paused. */
    async resume(): Promise<this> {
        if (this.#elsewhere !== null) {
            await this.#elsewhere.play();
            return this;
        }
        await this.act("resume");
        return this;
    }

    /** Stop, free what sounds, and go back to where it started. */
    async stop(): Promise<this> {
        if (this.#elsewhere !== null) {
            this.#elsewhere.stop();
            this.#elsewhere = null;
            return this;
        }
        await this.act("stop");
        return this;
    }

    /** Whether the sequence is sounding, as the engine answers. */
    async playing(): Promise<boolean> {
        if (this.closed) return false;
        return Boolean(await this.act("playing"));
    }

    /** The position cursor to beat `at`: the next play starts from the mark. */
    async locate(at: number): Promise<void> {
        await this.act("locate", { at: Number(at) });
    }

    /** Split what is held at the cursor: the window's `split`. */
    split(): Promise<boolean> {
        return this.verb("split");
    }

    /**
     * Join what is selected: the window's `join`. Notes of one pitch that
     * touch become one note, as a split's two halves do, and any other
     * selection of a line is joined, each note going on into the next without
     * a new attack ({@link EventSequence.join}).
     */
    join(): Promise<boolean> {
        return this.verb("join");
    }

    /** Switch whether a pass stops where the notes end, or rolls on past them: the window's `stop_at_end` (Shift+L). */
    stopAtEnd(): Promise<boolean> {
        return this.verb("stop_at_end");
    }

    /**
     * Turn the metronome on or off: a click on every beat of the meter while
     * the transport rolls, a higher one where a bar starts -- the window's
     * `metronome` (K). It goes straight to the device, so no meter shows it
     * and no render has it.
     */
    metronome(): Promise<boolean> {
        return this.verb("metronome");
    }

    /**
     * **Record what is played at the MIDI input into the sequence**, or end
     * the recording under way: the window's `record` (Ctrl+R). It begins where
     * the pass does, or where a rolling one is, and arms the roll
     * ({@link NotesEditor.arm}), so what is played is heard through what the
     * sequence's notes play. Any move of the transport ends it.
     *
     * Each note lands at the beat it was heard over, beside what was there,
     * and over a loop each pass adds to the ones before. Landing is one edit.
     * A sequence written as notation is refused.
     */
    record(): Promise<boolean> {
        return this.verb("record");
    }

    /** **Whether a recording is being written**. */
    async recording(): Promise<boolean> {
        return (await this.coreCall("recording")).recording === true;
    }

    /**
     * **Arm the roll for recording**, or let it go; the other state when `on`
     * is not given: the window's `arm` (Alt+A). Armed, what comes in at the
     * MIDI input is heard. The window's state, so no edit. Rejects with a
     * `RangeError` where the sequence is written as notation.
     */
    async arm(on?: boolean): Promise<void> {
        const armed = on ?? !(await this.armed());
        const answer = (await this.act("set", { call: { verb: "sync", armed } })) as
            | { refused?: string }
            | null;
        if (answer?.refused) throw new RangeError(answer.refused);
    }

    /** **Whether the roll is armed** ({@link NotesEditor.arm}). */
    async armed(): Promise<boolean> {
        return (await this.coreCall("recording")).armed === true;
    }

    /**
     * **The MIDI input the roll records, hears and paints from**, by its name
     * (`GuiHost.midiInputs`), or every one when `name` is not given
     * (Transport > MIDI input). The window's state, so no edit.
     */
    async setMidiInput(name?: string): Promise<void> {
        await this.act("set", { call: { verb: "sync", midi_input: name ?? "" } });
    }

    /** **The MIDI input the roll takes** ({@link NotesEditor.setMidiInput}), `undefined` for every one. */
    async midiInput(): Promise<string | undefined> {
        return ((await this.coreCall("recording")).midi_input as string | null) ?? undefined;
    }

    /**
     * **The MIDI output the roll's notes go out of**, by its name
     * (`GuiHost.midiOutputs`), in place of their instruments, or the
     * instruments again when `name` is not given (Transport > MIDI output).
     * What the armed roll hears goes out of it too. The window's state, so no
     * edit.
     */
    async setMidiOutput(name?: string): Promise<void> {
        await this.act("set", { call: { verb: "sync", midi_output: name ?? "" } });
    }

    /** **The MIDI output the roll plays out of** ({@link NotesEditor.setMidiOutput}), `undefined` for the notes' instruments. */
    async midiOutput(): Promise<string | undefined> {
        return ((await this.coreCall("recording")).midi_output as string | null) ?? undefined;
    }

    /**
     * Take the joins among what is selected away -- the window's `unjoin`
     * (Shift+J), {@link EventSequence.unjoin} over the roll's selection.
     */
    unjoin(): Promise<boolean> {
        return this.verb("unjoin");
    }

    /**
     * Move what is selected up -- every note the roll takes when nothing is:
     * a semitone in events mode, a step of the key in notation mode, the letter
     * after with the sign the key writes on it. The window's `step_up` (Up);
     * one entry of the history.
     */
    stepUp(): Promise<boolean> {
        return this.verb("step_up");
    }

    /** Move what is selected down, as {@link stepUp} moves it up: the window's `step_down` (Down). */
    stepDown(): Promise<boolean> {
        return this.verb("step_down");
    }

    /**
     * Move what is selected up an octave, every note the roll takes when
     * nothing is, its letters kept: the window's `octave_up` (Ctrl+Up).
     */
    octaveUp(): Promise<boolean> {
        return this.verb("octave_up");
    }

    /** Move what is selected down an octave: the window's `octave_down` (Ctrl+Down). */
    octaveDown(): Promise<boolean> {
        return this.verb("octave_down");
    }

    /**
     * Select every note the roll takes that shares its pitch with a
     * selected one: the window's `select_pitch`; it edits nothing.
     */
    selectPitch(): Promise<boolean> {
        return this.verb("select_pitch");
    }

    /**
     * Select every note the roll takes that shares its channel with a
     * selected one: the window's `select_channel`; it edits nothing.
     */
    selectChannel(): Promise<boolean> {
        return this.verb("select_channel");
    }

    /**
     * Select every note the roll takes that shares its staff and voice with a
     * selected one: the window's `select_voice`; it edits nothing.
     */
    selectVoice(): Promise<boolean> {
        return this.verb("select_voice");
    }

    /**
     * Select every note the roll takes that shares its staff with a
     * selected one: the window's `select_staff`; it edits nothing.
     */
    selectStaff(): Promise<boolean> {
        return this.verb("select_staff");
    }

    /** Quantize what is selected to the grid: the window's `quantize`. */
    quantize(): Promise<boolean> {
        return this.verb("quantize");
    }

    /**
     * **The grid a note lands on, in beats** -- `0.25` for a sixteenth, its
     * default, and `0` for none: what a drag snaps to and `quantize` writes into
     * the sequence. The window's own, like its zoom.
     */
    async grid(): Promise<number> {
        return Number((await this.coreCall("grid")).grid ?? 0);
    }

    /** Sets the grid, in beats: no edit. */
    async setGrid(beats: number): Promise<void> {
        await this.setting({ grid: Number(beats) });
    }

    /** **Whether a hand snaps to the grid**: G in the window and the View menu flip it. */
    async snapToGrid(): Promise<boolean> {
        return Boolean((await this.coreCall("grid")).snap ?? true);
    }

    /** Sets whether a hand snaps to the grid: no edit. */
    async setSnapToGrid(on: boolean): Promise<void> {
        await this.setting({ snap: Boolean(on) });
    }

    /**
     * **Whether the roll edits one note at a time in a line** -- off until it
     * is turned on. On, a gesture never leaves two notes of one line (a staff
     * and voice, else a channel) overlapping: a note lengthened or moved over
     * the next shortens it from its start, removes it where it covers it
     * whole, and shortens the one before it to its onset, all in the gesture's
     * one edit. A length that reaches the next note does not join them. The
     * window's own, like its grid: M in the window and the Edit menu flip it.
     */
    async monophonic(): Promise<boolean> {
        return Boolean((await this.coreCall("editing")).monophonic ?? false);
    }

    /** Sets whether the roll edits monophonically: no edit. */
    async setMonophonic(on: boolean): Promise<void> {
        await this.setting({ monophonic: Boolean(on) });
    }

    /**
     * **Whether the roll keeps to the box it was opened from**, on until it is
     * turned off, and `null` for a roll opened from no box of a multitrack.
     * On, the roll edits the notes that begin in what the box plays of its
     * sequence -- one pass of a recording under a loop, one half of a box
     * split -- marks where that part starts and ends, and draws the rest
     * faint: no gesture takes them, and a verb with nothing selected leaves
     * them. Off, it edits the whole sequence. The window's own, like its grid:
     * the Edit menu flips it.
     */
    async keepToBox(): Promise<boolean | null> {
        return ((await this.coreCall("editing")).keep_to_box ?? null) as boolean | null;
    }

    /** Sets whether the roll keeps to its box: no edit; rejects for a roll of
     * no box. */
    async setKeepToBox(on: boolean): Promise<void> {
        await this.setting({ keep_to_box: Boolean(on) });
    }

    /**
     * **What the window's time ruler counts in**: `"beats"` (bars and beats,
     * through the tempo map), `"time"` (minutes and seconds), `"samples"`, or a
     * timecode at a standard frame rate, `"timecode_"` and its rate
     * (`"timecode_25"`, `"timecode_29_97_drop"`; `timecode` writes one)
     * -- the View menu's Ruler, the window's own and no edit. The roll's ruler is over it, bars and beats until another
     * is chosen.
     */
    async ruler(): Promise<string> {
        return this.rulerUnit();
    }

    /** Sets what the window's time ruler counts in: no edit. */
    setRuler(unit: RulerUnit): Promise<void> {
        return this.chooseRuler(unit);
    }

    /**
     * **How the window's views follow the playing cursor**: `"off"` (they
     * stay where they were left), `"page"` (a page at a time, turned when the
     * cursor reaches the view's end) or `"continuous"` (the cursor still at
     * the middle, the views moving under it). It is the View menu's Follow,
     * the window's own and no edit, `"off"` until another is chosen. The host
     * moves the views from the transport, so no message crosses a frame; a
     * hand down on them while they play holds them until it lets go, and
     * nothing else does: a zoom keeps the play cursor where it stands.
     */
    async follow(): Promise<string> {
        return this.followMode();
    }

    /** Sets how the window's views follow the playing cursor: no edit. */
    setFollow(mode: "off" | "page" | "continuous"): Promise<void> {
        return this.chooseFollow(mode);
    }

    /**
     * **What a plain press on the roll's grid does**, the `"select"` pointer
     * until another is chosen: with it a click selects a note, a drag moves
     * it or, by an edge, resizes it, a drag over empty grid sweeps a
     * selection and a double click there makes a note. `"draw"` makes a note
     * where it is pressed, the drag its length; `"erase"` takes away every
     * note pressed or crossed; `"split"` cuts the note clicked where it is
     * clicked; `"stretch"` scales the selection in time from its first
     * onset. Every tool keeps the modifiers: Ctrl adds or erases, Alt and
     * Shift with a click add a note to the selection or take it out, Shift
     * and a vertical drag is the velocity. The keys 1 to 5, the toolbar and
     * the Edit menu's Tool choose it.
     */
    async tool(): Promise<string> {
        return String((await this.coreCall("editing")).tool ?? "select");
    }

    /**
     * Sets what a plain press does: no edit. Rejects with a `RangeError`,
     * changing nothing, for a name no tool has.
     */
    async setTool(tool: "select" | "draw" | "erase" | "split" | "stretch"): Promise<void> {
        const answer = (await this.act("set", { call: { verb: "sync", tool: String(tool) } })) as
            | { refused?: string }
            | null;
        if (answer?.refused) throw new RangeError(answer.refused);
    }

    /**
     * **How the roll draws what the sequence holds beyond its boxes**, the
     * window's own and no edit: `slurs` (`"none"`, `"arc"`, `"dashed"` -- an
     * arc dashed where the slur attacks its notes -- `"bracket"` or `"band"`),
     * `marks` (a note's articulations: `"none"`, `"stacked"` at its start or
     * in a `"row"` along it) and `marks_place` (`"above"` the box or
     * `"inside"` it) -- the two a page's, drawn in notation mode alone --
     * `pitch_line` (the line between the boxes), `note_curves` (the notes'
     * own curves), `velocities` (their lane drawn as a `"curve"`, as every other
     * lane is, or as `"bars"`, one a note), `lane_height` (the lane's, in
     * pixels, which the divider over it sets; `0` for its share of the roll)
     * and `hidden_lanes` (the lanes not offered as tabs, by name).
     */
    async display(): Promise<Record<string, unknown>> {
        return { ...(((await this.coreCall("editing")).display ?? {}) as Record<string, unknown>) };
    }

    /**
     * Changes the display settings named ({@link display}), the others kept;
     * `lanes: { velocity: false }` takes a lane off the tabs and `true` puts
     * it back. Rejects with a `RangeError` for a value none of them takes,
     * which changes nothing.
     */
    async setDisplay(settings: Record<string, unknown>): Promise<void> {
        const answer = (await this.act("set", { call: { verb: "sync", display: settings } })) as
            | { refused?: string }
            | null;
        if (answer?.refused) throw new RangeError(answer.refused);
    }

    // ---- the roll's mode ----

    /**
     * **The roll's mode**: `"events"`, the notes as they are played -- on and
     * off, velocities, channels, curves, joins -- or `"notation"`, the page the
     * sequence reads as: each note on a staff and a voice, as long as it is
     * written with what it sounds inside it, a velocity shown and edited as a
     * dynamic. It is the window's, and nothing of the sequence: a sequence
     * written as a page opens in notation mode and any other in the events
     * mode, and {@link NotesEditor.notationMode} goes from one to the other.
     * One written for MIDI has the events mode alone
     * ({@link NotesEditor.toEvents} makes a sequence of it).
     */
    async mode(): Promise<"events" | "notation"> {
        return ((await this.coreCall("editing")).mode ?? "events") as "events" | "notation";
    }

    /**
     * **Turn the notation mode on or off**, as the Notation menu's *Notation
     * mode* does. It changes no note: an edit there writes back to the sequence
     * what it changed on the page and nothing else.
     *
     * What a page needs and a sequence may not say is said here, and kept in
     * the sequence as one edit; what is left out is read from the notes, and no
     * dialog asks for it, as the menu's does. `meter` is `"3/4"`; `key` the
     * tonic of the major key whose signature it is, `"Bb"` for two flats;
     * `division` the shortest value, `16` for a sixteenth; `tuplets` the parts a
     * beat may be divided in, `[3]` for triplets; and `writing` how each part
     * writes its polyphony, `"voices"` or `"ties"`, or the part's `writing`
     * object.
     *
     * Answers whether the roll is now in the mode asked for: a sequence written
     * for MIDI has no notation mode, and where what is said does not read, as a
     * meter that is none, the roll stays as it was.
     */
    async notationMode(
        on = true,
        options: {
            meter?: string;
            key?: string;
            division?: number;
            tuplets?: number[];
            writing?: Writing;
        } = {},
    ): Promise<boolean> {
        const { meter, key, division, tuplets, writing } = options;
        await this.verbWith("notation_mode", {
            on,
            meter,
            key,
            division,
            tuplets,
            writing: writing === undefined ? undefined : writingOf(writing),
        });
        return (await this.mode()) === (on ? "notation" : "events");
    }

    /**
     * **A copy of the sequence as its performance, written for `spec`**
     * ({@link EventSequence.asMidi}): `"1.0"`, `"mpe"` or `"2.0"`. The sequence
     * the roll edits is not changed. The window's *Convert to MIDI 1.0*, *to
     * MPE* and *to MIDI 2.0* are the same conversions, and open the copy
     * themselves.
     */
    toMidi(spec = "1.0", options: { upper?: boolean; members?: number } = {}): EventSequence {
        return this.structure.asMidi(spec, options);
    }

    /**
     * **A copy of the sequence as its performance for the server**
     * ({@link EventSequence.asEvents}). The sequence the roll edits is not
     * changed. The window's *Convert to sequence* is the same conversion, and
     * opens the copy itself.
     */
    toEvents(): EventSequence {
        return this.structure.asEvents();
    }

    /**
     * **What the roll shows in notation mode**: `"system"`, every staff;
     * `["part", n]`, the staves of part `n`; or `["staff", n]`. The window's,
     * like its zoom: no edit.
     */
    async scope(): Promise<"system" | ["part" | "staff", number]> {
        const said = ((await this.coreCall("editing")).scope ?? { show: "system" }) as { show: string; index?: number };
        if (said.show === "system") return "system";
        return [said.show as "part" | "staff", Number(said.index ?? 0)];
    }

    /** Sets what the roll shows in notation mode: no edit. */
    async setScope(scope: "system" | ["part" | "staff", number]): Promise<void> {
        if (scope === "system") {
            await this.setting({ scope: { show: "system" } });
            return;
        }
        const [kind, index] = scope;
        if (kind !== "part" && kind !== "staff") {
            throw new Error(`a roll shows the "system", a "part" or a "staff", not ${JSON.stringify(kind)}`);
        }
        await this.setting({ scope: { show: kind, index } });
    }

    /**
     * **The lane shown under the roll**, chosen by the tabs there:
     * `"velocity"` for the notes' velocities, or a curve of the sequence by
     * its id. The window's, like its zoom: setting it is no edit.
     */
    async lane(): Promise<string> {
        return String((await this.coreCall("editing")).lane ?? "velocity");
    }

    /** Shows the lane `lane` under the roll: no edit. */
    async setLane(lane: string): Promise<void> {
        await this.setting({ lane: String(lane) });
    }

    /**
     * **A curve of the channel edited** ({@link channel}), else of the
     * channel of the first selected note (the first channel with none
     * selected): `"cc1"` the modulation wheel, `"cc11"` the
     * expression, `"bend"` or `"pressure"` -- the window's `curve_cc1`,
     * `curve_cc11`, `curve_bend` and `curve_pressure`, the Edit menu's
     * Curves. One point at the parameter's resting value; refused, with why,
     * where the sequence's format cannot say it (under MPE a channel says its
     * controllers alone). Throws for another name.
     */
    addCurve(name: "cc1" | "cc11" | "bend" | "pressure"): Promise<boolean> {
        if (!["cc1", "cc11", "bend", "pressure"].includes(name)) {
            throw new Error(`no channel curve ${JSON.stringify(name)}: cc1, cc11, bend or pressure`);
        }
        return this.verb(`curve_${name}`);
    }

    /**
     * **A curve of each selected note** that has none of its kind: `"bend"`,
     * `"pressure"` or `"timbre"` -- the window's `note_bend`, `note_pressure`
     * and `note_timbre`. Refused, with why, where the sequence's format
     * cannot say it of one note. Throws for another name.
     */
    addNoteCurve(name: "bend" | "pressure" | "timbre"): Promise<boolean> {
        if (!["bend", "pressure", "timbre"].includes(name)) {
            throw new Error(`no note curve ${JSON.stringify(name)}: bend, pressure or timbre`);
        }
        return this.verb(`note_${name}`);
    }

    /** **The curve of the lane shown taken away** -- `curve_remove`; refused with the velocities shown. */
    removeCurve(): Promise<boolean> {
        return this.verb("curve_remove");
    }

    /**
     * **What a note's tint tells apart in notation mode**: `"voice"`,
     * `"staff"` or `"part"` -- the first of each untinted. The window's, like
     * its zoom: setting it is no edit. The Notation menu has it as Color by
     * voice, staff or part.
     */
    async colorBy(): Promise<"voice" | "staff" | "part"> {
        const said = (await this.coreCall("editing")).color_by;
        return said === "staff" || said === "part" ? said : "voice";
    }

    /** Sets what a note's tint tells apart in notation mode: no edit. */
    async setColorBy(colorBy: "voice" | "staff" | "part"): Promise<void> {
        if (colorBy !== "voice" && colorBy !== "staff" && colorBy !== "part") {
            throw new Error(`a roll colors by "voice", "staff" or "part", not ${JSON.stringify(colorBy)}`);
        }
        await this.setting({ color_by: colorBy });
    }

    /**
     * **The voice the roll edits in notation mode**, `[staff, voice]` counted
     * from 0: what a note drawn is written in, and the one voice a press takes
     * -- the others are drawn faint. No edit.
     */
    async voice(): Promise<[number, number]> {
        const [staff, voice] = ((await this.coreCall("editing")).voice ?? [0, 0]) as [number, number];
        return [Number(staff), Number(voice)];
    }

    /** Sets the voice the roll edits: no edit. */
    async setVoice(voice: [number, number]): Promise<void> {
        await this.setting({ voice: [Math.trunc(voice[0]), Math.trunc(voice[1])] });
    }

    /**
     * **The channel the roll edits in events mode**, counted from 0 as a
     * note's `channel` is, or `null` for every channel (the default): what a
     * note drawn or pasted and a channel's curve added land on, and the one
     * channel a press, a selection and the velocity lane take -- the others
     * are drawn faint. The Edit menu's Channel chooses it. No edit.
     */
    async channel(): Promise<number | null> {
        const said = (await this.coreCall("editing")).channel;
        return said === null || said === undefined ? null : Number(said);
    }

    /**
     * Sets the channel the roll edits, `null` for every one: no edit.
     * Rejects with a `RangeError`, changing nothing, where none is chosen:
     * in notation mode (a page is edited a voice at a time) and under MPE (a
     * channel is one note's).
     */
    async setChannel(channel: number | null): Promise<void> {
        const said = channel === null ? null : Math.trunc(channel);
        const answer = (await this.act("set", { call: { verb: "sync", channel: said } })) as
            | { refused?: string }
            | null;
        if (answer?.refused) throw new RangeError(answer.refused);
    }

    /**
     * **How the sequence's parts write their polyphony**: `"voices"` or
     * `"ties"` -- the same music, written two ways.
     */
    writing(): "voices" | "ties" {
        const parts = this.structure.parts;
        const writing = (parts[0]?.writing ?? {}) as { polyphony?: string };
        return writing.polyphony === "ties" ? "ties" : "voices";
    }

    /** Writes every part so: one edit of the parts that changes no event and nothing heard. */
    setWriting(writing: "voices" | "ties"): Promise<boolean> {
        if (writing !== "voices" && writing !== "ties") {
            throw new Error(`a writing is "voices" or "ties", not ${JSON.stringify(writing)}`);
        }
        return this.verb(`write_${writing}`);
    }

    /**
     * A slur over what is selected, from its first note to its last -- the
     * window's `slur` (S), in notation mode; joined where the roll edits
     * monophonically, attacked otherwise. Again over the same notes, it is
     * taken away.
     */
    slur(): Promise<boolean> {
        return this.verb("slur");
    }

    /** Turn the slurs on what is selected from joined to attacked, or back -- `slur_join` (Shift+S). */
    slurJoin(): Promise<boolean> {
        return this.verb("slur_join");
    }

    /**
     * Tie the selected notes of one pitch that touch into one -- the window's
     * `tie` (T): a tied note is one event, which the page writes with ties.
     */
    tie(): Promise<boolean> {
        return this.verb("tie");
    }

    /** A staccato on each selected note, or none where all have one -- `staccato` (.). */
    staccato(): Promise<boolean> {
        return this.verb("staccato");
    }

    /** A tenuto on each selected note, or none where all have one -- `tenuto` (-). */
    tenuto(): Promise<boolean> {
        return this.verb("tenuto");
    }

    /** An accent on each selected note, or none where all have one -- `accent` (>). */
    accent(): Promise<boolean> {
        return this.verb("accent");
    }

    /** A marcato on each selected note, or none where all have one -- `marcato` (^). */
    marcato(): Promise<boolean> {
        return this.verb("marcato");
    }

    /**
     * A breath after each selected note, or none where all have one -- the
     * window's `breath` (,): the note is let go a little before the next
     * attack, and heard so.
     */
    breath(): Promise<boolean> {
        return this.verb("breath");
    }

    /**
     * **The dynamic `name` written on each selected note** -- `"pp"`, `"p"`,
     * `"mp"`, `"mf"`, `"f"` or `"ff"` -- or taken away with `null`: the
     * window's `dynamic_pp` to `dynamic_ff` and `dynamic_none`, the Notation
     * menu's. The level the notes are heard at is derived from it. Throws for
     * another name.
     */
    dynamic(name: "pp" | "p" | "mp" | "mf" | "f" | "ff" | null): Promise<boolean> {
        if (name !== null && !["pp", "p", "mp", "mf", "f", "ff"].includes(name)) {
            throw new Error(`no dynamic ${JSON.stringify(name)}: pp, p, mp, mf, f or ff`);
        }
        return this.verb(`dynamic_${name ?? "none"}`);
    }

    /** The pedal down from the first selected note to the last -- `pedal` (P). */
    pedal(): Promise<boolean> {
        return this.verb("pedal");
    }

    // ---- the roll's two selections ----

    /** Draw `span` -- `[start, end]` in beats, or `null` -- as the roll's time range, and play it on the space bar. */
    async showSpan(span: readonly [number, number] | null): Promise<void> {
        const written = span === null ? null : [Number(span[0]), Number(span[1])];
        await this.act("set", { call: { verb: "span", span: written } });
    }

    /** The events marked on the roll, by the ids the host holds. @internal */
    async marked(): Promise<SeqEvent[]> {
        if (this.closed) return [];
        const held = ((await this.query("selected")).selected ?? []) as unknown[];
        const events = new Map([...this.structure.events].map((event) => [event.id, event]));
        return held.map((id) => events.get(Number(id))).filter((event): event is SeqEvent => event !== undefined);
    }

    /** Mark `events` -- those of this sequence -- on the roll. @internal */
    async mark(events: Iterable<SeqEvent> | null): Promise<void> {
        if (this.closed) return;
        const regions = [...(events ?? [])].filter((event) => event.sequence === this.structure).map((event) => event.id);
        await this.act("select", { regions });
    }
}
marking(NotesEditor);
counting(NotesEditor);

/** How a {@link NotesEditor} opens. */
export interface NotesEditorOptions extends HostedEditorOptions {
    /** `false` for a roll a hand may look at and not edit: the notes of a rendering. */
    editable?: boolean;
    /**
     * What the roll's vertical axis is: `"midi"`, MIDI notes on the keys,
     * snapped to semitones; or `"hz"`, frequency on a log scale, ruled in
     * hertz, where a note moves continuously and writes its `freq`.
     */
    yAxis?: "midi" | "hz";
    /**
     * `true` for a roll that **paints what is played**: the host opens its
     * MIDI input and writes each incoming note into the roll -- at the play
     * cursor while the transport rolls, held as long as the key, or on the
     * step cursor while it is stopped. Each one is an edit of the sequence,
     * like a note a hand drew: recorded, and undone with the rest.
     *
     * A native host listens to every device connected and to its own input
     * ports, which other programs play into. The host in a page listens to
     * every MIDI input the browser has, which the browser asks the person's permission for the first time a
     * roll that listens is opened.
     */
    midiIn?: boolean;
}

/**
 * Whether `edit` opens this in the notes editor: an event sequence, or a
 * timeline, which it renders into one.
 */
export function isEvents(structure: unknown): structure is EventSequence | Timeline {
    return structure instanceof EventSequence || structure instanceof Timeline;
}
