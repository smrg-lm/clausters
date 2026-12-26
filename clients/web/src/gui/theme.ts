// A theme: a look of the GUI host as one file, which a script reads, builds and
// hands to a host (mirrors `clausters/gui/theme.py`).
//
// The file is TOML:
//
//     name = "Harbor"         # what a menu calls it; without it, the file's name
//     look = "dark"           # the look it is built on
//
//     [theme]                 # colors, in either look
//     accent = "#4cc7f2"
//     [theme.multitrack]      # one application's
//     lane = "#102a43"
//
//     [metrics]               # sizes, by the same rules
//     scale = 0.95
//
//     [dark]                  # what differs by look, an application's
//     playhead = "#ffd166"    # as [dark.multitrack]
//     [light]
//     playhead = "#b45309"
//
// A flat table of colors reads too, as one of `[theme]`. The roles are the ones
// `GuiHost.theme` and `GuiHost.metrics` take.
//
// `GuiHost.layTheme` puts one in force on a host, and `GuiHost.style` reads the
// tables in force back. A file in the `themes` folder of the page's storage is
// listed by the host in the Theme menu of every window.

import { door, requireCore } from "../base/core.ts";
import { readFileAt, writeFileAt } from "../base/files.ts";
import { theme_file } from "../core/clausters_core_web.js";
import type { StyleTable } from "./host.ts";

/** A theme's tables, of the shape of its file. */
export interface ThemeData {
    name?: string | null;
    look?: "dark" | "light" | null;
    theme?: StyleTable<string>;
    metrics?: StyleTable<number>;
    dark?: StyleTable<string>;
    light?: StyleTable<string>;
}

/**
 * A theme: a `name`, the `look` it is built on (`"dark"`, `"light"`, or `null`
 * for one that holds in both), its colors (`theme`) and sizes (`metrics`) by
 * role, and the colors that hold in one look alone (`dark`, `light`). In each
 * table an application's own are a table under its name.
 */
export class Theme {
    name: string | null;
    look: "dark" | "light" | null;
    theme: StyleTable<string>;
    metrics: StyleTable<number>;
    dark: StyleTable<string>;
    light: StyleTable<string>;

    constructor(data: ThemeData = {}) {
        this.name = data.name ?? null;
        this.look = data.look ?? null;
        this.theme = data.theme ?? {};
        this.metrics = data.metrics ?? {};
        this.dark = data.dark ?? {};
        this.light = data.light ?? {};
    }

    /** The theme a file's `text` says; throws with the reason it says none. */
    static parse(text: string): Theme {
        requireCore("a theme");
        return new Theme(door(theme_file, { parse: text }) as ThemeData);
    }

    /**
     * The theme of the file at `path`: in the page's storage, or on the disk
     * under node.
     */
    static async read(path: string): Promise<Theme> {
        return Theme.parse(new TextDecoder().decode(await readFileAt(path)));
    }

    /**
     * The theme as a plain table, of the shape of its file: what
     * `GuiHost.layTheme` sends.
     */
    data(): ThemeData {
        const { theme, metrics, dark, light } = this;
        const tables = Object.entries({ theme, metrics, dark, light });
        return {
            ...(this.name === null ? {} : { name: this.name }),
            ...(this.look === null ? {} : { look: this.look }),
            ...Object.fromEntries(tables.filter(([, table]) => Object.keys(table).length > 0)),
        };
    }

    /** The text of its file; throws for a theme that cannot be written as one. */
    text(): string {
        requireCore("a theme");
        return door(theme_file, { text: this.data() }).text as string;
    }

    /** Writes its file at `path`, over what was there. */
    async write(path: string): Promise<void> {
        await writeFileAt(path, new TextEncoder().encode(this.text()));
    }
}
