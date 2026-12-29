/**
 * **A window's verbs, as members**: what every editor's handle calls, whether
 * the application is the host's or this page's.
 *
 * @module
 */

/** **The verbs every window answers**, each one call to {@link WindowVerbs.verb}. */
export abstract class WindowVerbs {
    /** Perform the window's verb `name`, as its key, its menu entry or its tool would. */
    abstract verb(name: string): Promise<boolean>;

    /** The whole of what the window's view holds, in view: its `view_all`. */
    viewAll(): Promise<boolean> {
        return this.verb("view_all");
    }

    /**
     * The time selection, in view, every view with one zoomed to it: the window's
     * `view_selection`. Rejects with a `RangeError` where nothing is selected.
     */
    viewSelection(): Promise<boolean> {
        return this.verb("view_selection");
    }

    /**
     * Every view a step closer in time, about the position cursor where it is
     * in view: the window's `zoom_time_in`.
     */
    zoomTimeIn(): Promise<boolean> {
        return this.verb("zoom_time_in");
    }

    /** Every view a step farther in time: the window's `zoom_time_out`. */
    zoomTimeOut(): Promise<boolean> {
        return this.verb("zoom_time_out");
    }

    /**
     * Every view's vertical a step closer, with taller tracks, a larger
     * amplitude, fewer pitches: the window's `zoom_height_in`.
     */
    zoomHeightIn(): Promise<boolean> {
        return this.verb("zoom_height_in");
    }

    /** Every view's vertical a step farther: the window's `zoom_height_out`. */
    zoomHeightOut(): Promise<boolean> {
        return this.verb("zoom_height_out");
    }

    /** Cut what is selected: the window's `cut`. */
    cut(): Promise<boolean> {
        return this.verb("cut");
    }

    /** Copy what is selected: the window's `copy`. */
    copy(): Promise<boolean> {
        return this.verb("copy");
    }

    /** Paste at the cursor: the window's `paste`. */
    paste(): Promise<boolean> {
        return this.verb("paste");
    }

    /** Delete what is selected: the window's `delete`. */
    delete(): Promise<boolean> {
        return this.verb("delete");
    }

    /** Select everything the view holds: the window's `select_all`. */
    selectAll(): Promise<boolean> {
        return this.verb("select_all");
    }

    /** The position cursor to the start: the window's `to_start`. */
    toStart(): Promise<boolean> {
        return this.verb("to_start");
    }

    /** The position cursor to the end: the window's `to_end`. */
    toEnd(): Promise<boolean> {
        return this.verb("to_end");
    }

    /**
     * The position cursor a step back: a pixel, or a sample where samples are
     * drawn. The window's `cursor_back`.
     */
    cursorBack(): Promise<boolean> {
        return this.verb("cursor_back");
    }

    /** The position cursor a step forward: the window's `cursor_forward`. */
    cursorForward(): Promise<boolean> {
        return this.verb("cursor_forward");
    }

    /**
     * The selection's moving edge a step back, from the position cursor with
     * nothing selected: the window's `select_back`.
     */
    selectBack(): Promise<boolean> {
        return this.verb("select_back");
    }

    /** The selection's moving edge a step forward: the window's `select_forward`. */
    selectForward(): Promise<boolean> {
        return this.verb("select_forward");
    }

    /** The loop switch, on or off: the window's `loop`. */
    loop(): Promise<boolean> {
        return this.verb("loop");
    }
}
