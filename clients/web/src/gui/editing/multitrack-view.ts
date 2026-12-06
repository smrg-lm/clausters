/**
 * The multitrack's window state: what a window shows of a multitrack, saved
 * in the multitrack's file beside it (mirrors `clausters/gui/editing/multitrack_view.py`).
 *
 * Presentation, parallel to the model and never inside it: nothing here can
 * change what plays, and a multitrack round trips the same whether a view of it
 * exists or not. It is the multitrack application's, so it lives with it.
 *
 * @module
 */

import { type Extra, num, readWhole, unknownFields, writeValue } from "../../document/format.ts";
import { Span } from "../../document/timeline.ts";
import type { Multitrack, TakeLane, Track } from "../../document/multitrack.ts";

/** How one track is drawn. */
export class TrackView {
    /**
     * How tall its row is, in the window's own units. Absent is the window's
     * default, which is what a track nobody resized has.
     */
    height?: number;
    /** Whether the row is collapsed to its header. */
    collapsed = false;
    /**
     * Whether the track's other take lanes are shown under the one that plays --
     * comping open, in a word. Closed by default: a track with six takes on it
     * is one row until somebody asks to see them.
     */
    takeLanesShown = false;
    /** The colour the track is drawn in, carried and never read. */
    color?: string;
    extra: Extra = {};

    /** Its fields, for the crate to write. @internal */
    fields(): Extra {
        return {
            ...this.extra,
            height: this.height,
            collapsed: this.collapsed,
            take_lanes_shown: this.takeLanesShown,
            color: this.color,
        };
    }

    write(): Extra {
        return writeValue("track_view", this.fields());
    }

    static read(written: Extra): TrackView {
        return TrackView.ofWhole(readWhole("track_view", written));
    }

    /** A track's view from what the crate read, whole. @internal */
    static ofWhole(whole: Extra): TrackView {
        const view = new TrackView();
        if (whole.height !== undefined) view.height = num(whole.height);
        view.collapsed = whole.collapsed === true;
        view.takeLanesShown = whole.take_lanes_shown === true;
        if (whole.color !== undefined) view.color = String(whole.color);
        view.extra = unknownFields(whole, "height", "collapsed", "take_lanes_shown", "color");
        return view;
    }
}

/** How one lane is drawn. */
export class TakeLaneView {
    /** How tall its row is when the track's lanes are shown. */
    height?: number;
    extra: Extra = {};

    /** Its fields, for the crate to write. @internal */
    fields(): Extra {
        return { ...this.extra, height: this.height };
    }

    write(): Extra {
        return writeValue("take_lane_view", this.fields());
    }

    static read(written: Extra): TakeLaneView {
        return TakeLaneView.ofWhole(readWhole("take_lane_view", written));
    }

    /** A take lane's view from what the crate read, whole. @internal */
    static ofWhole(whole: Extra): TakeLaneView {
        const view = new TakeLaneView();
        if (whole.height !== undefined) view.height = num(whole.height);
        view.extra = unknownFields(whole, "height");
        return view;
    }
}

/**
 * One window's picture of one multitrack: where it is looking, how far it is zoomed,
 * what the hand is holding, how tall each track is drawn.
 *
 * None of that is what the multitrack *is* -- a selection and a zoom are each
 * window's and never the multitrack's -- and all of it is state a person loses
 * on a reopen unless something writes it down. A file carries a **list** of
 * these, because a multitrack drawn in two windows has two views and they disagree
 * on purpose.
 *
 * Nothing here ever reaches the document or the history: a view is not edited
 * through an intent, and an undo never puts a scroll back.
 */
export class MultitrackView {
    /** What the window is called, when a person named it. */
    name?: string;
    /**
     * The stretch of the timeline on screen, in seconds -- the zoom and the
     * horizontal scroll, which are one fact and not two. Absent shows the whole
     * multitrack.
     */
    visible?: Span;
    /** How far down the tracks the window is scrolled, in its own units. */
    scroll = 0;
    /**
     * The grid this window snaps to, in beats. Zero snaps nothing. It is here
     * rather than in the multitrack because two windows over one multitrack may snap
     * differently -- the arranger to a bar, the editor below it to a sixteenth.
     * A musical grid over a multitrack in seconds, taken through its tempo map by
     * the window: the ruler's configuration, not a unit of the placement.
     */
    quant = 0;
    /**
     * Whether the window follows its content. `false` says the window is the
     * reader's, and nothing moves it, which is what an editor wants.
     */
    autofit = true;
    /** The time range the hand swept, in seconds, when it swept one. */
    selection?: Span;
    /**
     * What the hand is holding: regions, take lanes or tracks, by id. One list
     * rather than one per kind, because the multitrack has one id space.
     */
    selected: number[] = [];
    /** What a keystroke is aimed at, which is not the same as what is selected. */
    focused?: number;
    /** The region the detail editor below is showing, when the window has one. */
    detail?: number;
    /** How each track is drawn, by the track's id. */
    tracks = new Map<number, TrackView>();
    /** How each lane is drawn, by the lane's id. */
    takeLanes = new Map<number, TakeLaneView>();
    /**
     * What the window's widgets that keep with the document were left as, by
     * the names they keep it under: carried and never read, so a widget the
     * window adds later is kept with nothing written here.
     */
    kept: Extra = {};
    extra: Extra = {};

    /** How `track` is drawn, or the default when nobody touched it. */
    track(track: Track): TrackView {
        return this.tracks.get(track.ident) ?? new TrackView();
    }

    /**
     * How `track` is drawn, to be edited -- created on first use, which is
     * what makes "nobody has touched it" cost nothing to store.
     */
    trackView(track: Track): TrackView {
        let view = this.tracks.get(track.ident);
        if (!view) {
            view = new TrackView();
            this.tracks.set(track.ident, view);
        }
        return view;
    }

    /** How `lane` is drawn, or the default. */
    takeLane(lane: TakeLane): TakeLaneView {
        return this.takeLanes.get(lane.ident) ?? new TakeLaneView();
    }

    /** How `lane` is drawn, to be edited. See {@link MultitrackView.trackView}. */
    takeLaneView(lane: TakeLane): TakeLaneView {
        const id = lane.ident;
        let view = this.takeLanes.get(id);
        if (!view) {
            view = new TakeLaneView();
            this.takeLanes.set(id, view);
        }
        return view;
    }

    /**
     * Drops everything this view says about objects the multitrack no longer holds,
     * and answers whether anything went.
     *
     * **State goes when the thing goes.** Keeping it is worse than losing it: a
     * height kept for a track that is not the same track is a defect that looks
     * like a feature.
     */
    prune(multitrack: Multitrack): boolean {
        const held = new Set<number>();
        for (const track of multitrack.tracksWritten()) {
            held.add(num(track.id));
            for (const lane of (track.take_lanes as Extra[] | undefined) ?? []) {
                held.add(num(lane.id));
                for (const region of (lane.regions as Extra[] | undefined) ?? []) held.add(num(region.id));
            }
            for (const curve of (track.automation as Extra[] | undefined) ?? []) held.add(num(curve.id));
        }
        const before = [this.tracks.size, this.takeLanes.size, this.selected.length,
                        this.focused, this.detail].join(",");
        for (const id of [...this.tracks.keys()]) {
            if (!held.has(id)) this.tracks.delete(id);
        }
        for (const id of [...this.takeLanes.keys()]) {
            if (!held.has(id)) this.takeLanes.delete(id);
        }
        this.selected = this.selected.filter((id) => held.has(id));
        if (this.focused !== undefined && !held.has(this.focused)) {
            this.focused = undefined;
        }
        if (this.detail !== undefined && !held.has(this.detail)) {
            this.detail = undefined;
        }
        return before !== [this.tracks.size, this.takeLanes.size,
                           this.selected.length, this.focused,
                           this.detail].join(",");
    }

    /** The view as the crate's JSON. Nothing said is nothing written. */
    write(): Extra {
        const span = (v: Span | undefined) => (v === undefined ? undefined : { start: v.start, end: v.end });
        const table = (views: Map<number, TrackView | TakeLaneView>) =>
            Object.fromEntries([...views].map(([id, v]) => [String(id), v.fields()]));
        return writeValue("multitrack_view", {
            ...this.extra,
            name: this.name,
            visible: span(this.visible),
            scroll: this.scroll,
            quant: this.quant,
            autofit: this.autofit,
            selection: span(this.selection),
            selected: [...this.selected],
            focused: this.focused,
            detail: this.detail,
            tracks: table(this.tracks),
            take_lanes: table(this.takeLanes),
            kept: { ...this.kept },
        });
    }

    static read(written: Extra): MultitrackView {
        const whole = readWhole("multitrack_view", written);
        const span = (v: unknown) => {
            const s = v as Extra | undefined;
            return s === undefined ? undefined : new Span(num(s.start), num(s.end));
        };
        const view = new MultitrackView();
        if (whole.name !== undefined) view.name = String(whole.name);
        view.visible = span(whole.visible);
        view.scroll = num(whole.scroll);
        view.quant = num(whole.quant);
        view.autofit = whole.autofit === true;
        view.selection = span(whole.selection);
        view.selected = (whole.selected as number[]).map(Number);
        if (whole.focused !== undefined) view.focused = num(whole.focused);
        if (whole.detail !== undefined) view.detail = num(whole.detail);
        for (const [id, entry] of Object.entries(whole.tracks as Extra)) {
            view.tracks.set(Number(id), TrackView.ofWhole(entry as Extra));
        }
        for (const [id, entry] of Object.entries(whole.take_lanes as Extra)) {
            view.takeLanes.set(Number(id), TakeLaneView.ofWhole(entry as Extra));
        }
        view.kept = { ...((whole.kept as Extra | undefined) ?? {}) };
        view.extra = unknownFields(whole, "name", "visible", "scroll", "quant",
                          "autofit", "selection", "selected", "focused",
                          "detail", "tracks", "take_lanes", "kept");
        return view;
    }
}

