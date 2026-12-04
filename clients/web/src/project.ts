// A project: a work folder, with what one work uses in it.
//
// The reference client's `clausters.project`, over the disk under node and
// over the page's own storage in a tab. Which folder is one, what its file
// says and where it is looked for are the core's; what is here reads the
// files, since a page's own thread cannot wait for its storage inside it.

import { loadCore } from "./base/core.ts";
import { makeDirectoryAt, readFileAt, statAt, underNode, writeFileAt } from "./base/files.ts";
import { project_candidates, project_problem, project_text } from "./core/clausters_core_web.js";

/**
 * A project's folder. Get one with {@link Project.find} or
 * {@link Project.create}.
 *
 * A folder is a project because it holds a `clausters-project.json`, which
 * `create` writes. It repeats part of the user's data folder and goes first:
 * the defs sent from a script of the project are kept in the project's
 * `defs/`, and they are the ones its names mean. It is also the base of the
 * relative paths of what is in it. Everything in it but the folders programs
 * write (`defs/`, `audio/`, `sequences/`, `peaks/`) is arranged as you like: a
 * project may be one script and nothing else.
 *
 * ```ts
 * const project = await Project.find("/songs/first");
 * const take = await SoundFile.open(project!.path("takes", "voice.wav"));
 * ```
 */
export class Project {
    private readonly root_: string;

    /** @internal */
    constructor(root: string) {
        this.root_ = root;
    }

    /**
     * The project a program is in, or `null`: the nearest folder with a
     * `clausters-project.json` walking up from `start`. The server, the GUI
     * host and the code editor follow the same rule.
     *
     * Under node the folder `$CLAUSTERS_PROJECT` names goes first, when it is
     * set, and with no `start` it is looked for from the folder of the script
     * that is running and then from the working directory. A page has neither,
     * so there `start` is always given: a folder of the page's storage.
     *
     * Rejects with a `RangeError` when `$CLAUSTERS_PROJECT` names a folder
     * that is no project, and in a page when no `start` is given.
     */
    static async find(start?: string): Promise<Project | null> {
        await loadCore();
        const named = underNode() ? process.env["CLAUSTERS_PROJECT"] : undefined;
        if (named) return _projectAt(named, "$CLAUSTERS_PROJECT: ");
        for (const from of start === undefined ? await starts() : [start]) {
            for (const file of project_candidates(await absolute(from))) {
                const found = await read(file);
                if (found !== null) return found;
            }
        }
        return null;
    }

    /**
     * Make `folder` a project, and answer it.
     *
     * The folder is made when it is not there, and what it holds is left as it
     * is: only a `clausters-project.json` is written. A folder that is a
     * project already is answered unchanged.
     */
    static async create(folder: string): Promise<Project> {
        await loadCore();
        const root = await absolute(folder);
        const file = markerOf(root);
        const there = await read(file);
        if (there !== null) return there;
        if (root !== "/") await makeDirectoryAt(root);
        await writeFileAt(file, new TextEncoder().encode(project_text()));
        return new Project(root);
    }

    /** The project's folder, absolute. */
    get root(): string {
        return this.root_;
    }

    /**
     * A path in the project, from wherever the script runs:
     * `project.path("takes", "voice.wav")`. Nothing is read or made.
     */
    path(...parts: string[]): string {
        return parts.reduce(
            (at, part) => (isAbsolute(part) ? part : `${at.replace(/\/+$/, "")}/${part}`),
            this.root_,
        );
    }
}

/**
 * The project at `folder`, refused by name when it is none: what a caller that
 * names one is answered.
 *
 * @internal
 */
export async function _projectAt(folder: string, says = ""): Promise<Project> {
    await loadCore();
    const root = await absolute(folder);
    const found = await read(markerOf(root));
    if (found === null) {
        throw new RangeError(`${says}${folder} is no project: it holds no clausters-project.json`);
    }
    return found;
}

/** The project's file in `root`, the nearest of those the core looks for. */
function markerOf(root: string): string {
    return project_candidates(root)[0]!;
}

/** The project whose file is `file`, or `null` when it is not there. One that
 * cannot be read is said and is a project all the same. */
async function read(file: string): Promise<Project | null> {
    if ((await statAt(file)) === null) return null;
    const root = file.slice(0, file.lastIndexOf("/")) || "/";
    let problem: string | undefined;
    try {
        problem = project_problem(await readFileAt(file));
    } catch (e) {
        problem = String(e);
    }
    if (problem !== undefined) console.warn(`clausters: project ${root}: ${problem}`);
    return new Project(root);
}

function isAbsolute(path: string): boolean {
    return path.startsWith("/") || /^[A-Za-z]:[\\/]/.test(path);
}

/** `folder` made absolute, its separators `/`: against the working directory
 * under node, and against the storage's root in a page. */
async function absolute(folder: string): Promise<string> {
    if (underNode()) {
        const { resolve } = await import("node:path");
        return resolve(folder).replaceAll("\\", "/");
    }
    const parts: string[] = [];
    for (const part of folder.split("/")) {
        if (part === "..") parts.pop();
        else if (part !== "" && part !== ".") parts.push(part);
    }
    return `/${parts.join("/")}`;
}

/** Where a program is: the folder of the script node runs, and then the
 * working directory. A page is in neither. */
async function starts(): Promise<string[]> {
    if (!underNode()) {
        throw new RangeError("a page has no working directory: name the folder to look from");
    }
    const { dirname } = await import("node:path");
    const script = process.argv[1];
    return [...(script === undefined ? [] : [dirname(script)]), process.cwd()];
}
