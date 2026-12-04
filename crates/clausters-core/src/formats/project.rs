//! **A project: a work folder**, with what one work uses: its defs, its
//! files, its scripts. A folder is one because it holds a
//! `clausters-project.json` ([`FILE`]), which a program makes
//! ([`Project::create`]); a `clausters.toml` is the user's configuration and
//! makes nothing a project.
//!
//! A project repeats part of the user's data folder and goes first
//! ([`Data::layers`]), and it is the base of the relative paths of what is in it.
//! Only the folders programs write have fixed names: `defs/` with a folder
//! for each family, `audio/`, `sequences/` and `peaks/`. Everything else is
//! the user's to arrange. What is the user's and not the work's (the recent
//! files, the window sizes, the working folders) is never in it.
//!
//! **Which project a program is in** has one rule, [`Place::find`]: the
//! folder it was told (`--project`, a client's argument), else
//! `$CLAUSTERS_PROJECT`, else the nearest project walking up from where it
//! starts, which is the folder of the file it is launched over, else its
//! working directory. `--no-project` is none. The configuration's
//! `clausters.toml` is searched from the same start
//! ([`super::config::Config::load_from`]), so the two agree about where a
//! program is.
//!
//! The files are read and written through [`crate::platform::files`], so a
//! page's worker finds a project in its storage by the same code. A page's
//! own thread cannot wait for its storage: it reads the files itself, with
//! what is here saying which ([`candidates`]) and what they hold ([`text`],
//! [`problem`]).

use std::path::{Component, Path, PathBuf};

use serde_json::{Map, Value, json};

use crate::platform::{files, folders};

/// The file that makes a folder a project.
pub const FILE: &str = "clausters-project.json";

/// The variable that names the project of a program and of what it launches.
pub const ENV: &str = "CLAUSTERS_PROJECT";

/// The format of [`FILE`] this build writes.
pub const FORMAT: u64 = 1;

/// **A project**: its folder, and what its file says.
#[derive(Debug, Clone, PartialEq)]
pub struct Project {
    root: PathBuf,
    problem: Option<String>,
}

impl Project {
    /// The project at `folder`, or `None` when the folder is none. A
    /// [`FILE`] that cannot be read makes a project all the same, with the
    /// reason in [`Project::problem`].
    pub fn at(folder: &Path) -> Option<Project> {
        let root = absolute(folder);
        let file = root.join(FILE);
        files::metadata(&file).ok().filter(|m| !m.is_dir)?;
        let problem = match files::read(&file) {
            Ok(bytes) => problem(&bytes),
            Err(e) => Some(e.to_string()),
        }
        .map(|why| format!("project {}: {why}", root.display()));
        Some(Project { root, problem })
    }

    /// **Makes `folder` a project**: the folder where there is none, its
    /// [`FILE`], and nothing else. One that is a project already is answered
    /// as it is.
    pub fn create(folder: &Path) -> std::io::Result<Project> {
        if let Some(project) = Project::at(folder) {
            return Ok(project);
        }
        let root = absolute(folder);
        files::create_dir_all(&root)?;
        files::write(root.join(FILE), text())?;
        Ok(Project {
            root,
            problem: None,
        })
    }

    /// **The project `file` is in**: the nearest at or above the file's
    /// folder, whichever project its program is in. Where a document's own
    /// files go is a fact of the document, so every program that writes it
    /// writes them in one place.
    pub fn of_file(file: &Path) -> Option<Project> {
        Project::at(nearest(absolute(file).parent()?, FILE)?.parent()?)
    }

    /// **The project at `root`, as its program was told it**: for a page's
    /// own thread, whose client read the folder before naming it.
    pub fn told(root: PathBuf) -> Project {
        Project {
            root: absolute(&root),
            problem: None,
        }
    }

    /// The project's folder, absolute.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Why its file could not be read, naming the folder, for the program to
    /// say.
    pub fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }

    /// Whether `path` is in the project.
    pub fn holds(&self, path: &Path) -> bool {
        absolute(path).starts_with(&self.root)
    }
}

/// The text of a new [`FILE`].
pub fn text() -> String {
    format!(
        "{}\n",
        serde_json::to_string_pretty(&json!({ "format": FORMAT })).unwrap_or_default()
    )
}

/// What is wrong with the contents of a [`FILE`], or `None`: the folder is a
/// project either way, and a key this build does not know is let be.
pub fn problem(bytes: &[u8]) -> Option<String> {
    let read: Map<String, Value> = match serde_json::from_slice(bytes) {
        Ok(read) => read,
        Err(e) => return Some(format!("{FILE} cannot be read: {e}")),
    };
    match read.get("format").and_then(Value::as_u64) {
        Some(format) if format <= FORMAT => None,
        Some(format) => Some(format!(
            "{FILE} is of format {format}, and this build reads up to {FORMAT}"
        )),
        None => Some(format!("{FILE} names no format")),
    }
}

/// **`start` and every folder above it, with `name` in each**: where a file
/// that belongs to a folder and what is under it is looked for, the nearest
/// first. The one walk a project and a `clausters.toml` are found by.
pub fn candidates(start: &Path, name: &str) -> Vec<PathBuf> {
    start.ancestors().map(|dir| dir.join(name)).collect()
}

/// The nearest file called `name` at or above `start`.
pub fn nearest(start: &Path, name: &str) -> Option<PathBuf> {
    candidates(&absolute(start), name)
        .into_iter()
        .find(|path| files::metadata(path).is_ok_and(|m| !m.is_dir))
}

/// `path` made absolute against the working directory, with its `.` and its
/// `..` taken out as they are written: the folder a link leads to keeps the
/// link's name, which is the one a person typed.
pub fn absolute(path: &Path) -> PathBuf {
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let mut plain = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            // above the root there is nothing: `/..` is `/`
            Component::ParentDir => {
                plain.pop();
            }
            part => plain.push(part),
        }
    }
    plain
}

/// **What a program was told about its project.**
#[derive(Debug, Clone, Default, PartialEq)]
pub enum Choice {
    /// Nothing: the nearest one is its.
    #[default]
    Nearest,
    /// That it has none (`--no-project`).
    None,
    /// This folder (`--project`, a client's argument).
    Folder(PathBuf),
}

/// **Where a program is**: the folder its configuration is searched from, and
/// its project.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Place {
    /// The folder a `clausters.toml` is searched from; none when the platform
    /// names no working directory.
    pub start: Option<PathBuf>,
    /// The project, when there is one.
    pub project: Option<Project>,
}

impl Place {
    /// **The one rule**: the folder `choice` names, else
    /// [`ENV`]'s, else the nearest project walking up from each of `starts`,
    /// in order. A folder that is named and is no project is refused, since a
    /// def sent there would go to another store without saying so.
    pub fn find(choice: &Choice, starts: &[PathBuf]) -> Result<Place, String> {
        let named = std::env::var_os(ENV)
            .filter(|name| !name.is_empty())
            .map(PathBuf::from);
        Place::find_with(choice, named.as_deref(), starts)
    }

    /// [`Place::find`], with what [`ENV`] names given.
    pub fn find_with(
        choice: &Choice,
        named: Option<&Path>,
        starts: &[PathBuf],
    ) -> Result<Place, String> {
        let starts: Vec<PathBuf> = starts.iter().map(|start| absolute(start)).collect();
        let start = starts.first().cloned();
        let folder = match (choice, named) {
            (Choice::None, _) => {
                return Ok(Place {
                    start,
                    project: None,
                });
            }
            (Choice::Folder(folder), _) => Some((folder.as_path(), String::new())),
            (Choice::Nearest, Some(folder)) => Some((folder, format!("${ENV}: "))),
            (Choice::Nearest, None) => None,
        };
        if let Some((folder, says)) = folder {
            let project = Project::at(folder).ok_or_else(|| {
                format!(
                    "{says}{} is no project: it holds no {FILE}",
                    folder.display()
                )
            })?;
            return Ok(Place {
                start: Some(project.root.clone()),
                project: Some(project),
            });
        }
        for start in &starts {
            let project = nearest(start, FILE)
                .as_deref()
                .and_then(Path::parent)
                .and_then(Project::at);
            if project.is_some() {
                return Ok(Place {
                    start: Some(start.clone()),
                    project,
                });
            }
        }
        Ok(Place {
            start,
            project: None,
        })
    }

    /// The place of a program launched over `file`, or over nothing: its
    /// folder, else the working directory.
    pub fn over(choice: &Choice, file: Option<&Path>) -> Result<Place, String> {
        let folder = file
            .map(absolute)
            .and_then(|file| file.parent().map(Path::to_path_buf))
            .or_else(|| std::env::current_dir().ok());
        Place::find(choice, folder.as_slice())
    }
}

/// **What a program was told of where its data is kept.** With a folder named
/// for it alone (`--data-dir`), that one is all there is. Otherwise a project's
/// goes over the user's, and the configuration names the user's alone.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Data {
    /// The only folder: `--data-dir`, or a bundle's.
    pub only: Option<String>,
    /// The user's, as the configuration names it; unnamed, it is where
    /// [`folders::data_dir`] finds it.
    pub user: Option<String>,
}

impl Data {
    /// **The folders read**, the first one first, which is also the one
    /// written. Empty when there is none, which is no persistence.
    pub fn layers(&self, project: Option<&Project>) -> Vec<PathBuf> {
        let project = project.filter(|_| self.only.is_none());
        project
            .map(|project| project.root.clone())
            .into_iter()
            .chain(self.user())
            .collect()
    }

    /// The folder of what is the user's and no project's: the recent files,
    /// what is known of the machine.
    pub fn user(&self) -> Option<PathBuf> {
        match &self.only {
            Some(only) => Some(PathBuf::from(only)),
            None => folders::data_dir(self.user.as_deref()),
        }
    }
}

/// **The project, asked by a client**, as one JSON document in and one out,
/// `{"error": why}` when it is refused:
///
/// - `{"find": {"project": null | false | folder, "starts": [folder...]}}`
///   answers [`Place::find`]: `{"root", "start", "problem"}`, each a string or
///   null. `project` is what the program was told: nothing, that it has none,
///   or the folder.
/// - `{"of_file": path}` answers [`Project::of_file`]: `{"root"}`, a string or
///   null.
/// - `{"create": folder}` answers [`Project::create`]: `{"root"}`.
/// - `{"config": folder}` answers the nearest `clausters.toml` at or above it:
///   `{"path"}`, a string or null.
pub fn answer(request: &Value) -> Value {
    match asked(request) {
        Ok(answer) => answer,
        Err(why) => json!({ "error": why }),
    }
}

fn asked(request: &Value) -> Result<Value, String> {
    let text = |path: &Path| path.to_string_lossy().into_owned();
    if let Some(find) = request.get("find") {
        let choice = match &find["project"] {
            Value::Null => Choice::Nearest,
            Value::Bool(false) => Choice::None,
            named => Choice::Folder(folder_of(named).ok_or("a project is named by its folder")?),
        };
        let starts: Vec<PathBuf> = find["starts"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(folder_of)
            .collect();
        let place = Place::find(&choice, &starts)?;
        let project = place.project.as_ref();
        return Ok(json!({
            "root": project.map(|p| text(p.root())),
            "start": place.start.as_deref().map(text),
            "problem": project.and_then(Project::problem),
        }));
    }
    if let Some(file) = request.get("of_file").and_then(folder_of) {
        let project = Project::of_file(&file);
        return Ok(json!({ "root": project.as_ref().map(|p| text(p.root())) }));
    }
    if let Some(create) = request.get("create").and_then(folder_of) {
        let made = Project::create(&create).map_err(|e| format!("{}: {e}", create.display()))?;
        return Ok(json!({ "root": text(made.root()) }));
    }
    if let Some(start) = request.get("config").and_then(folder_of) {
        let path = nearest(&start, super::config::FILE);
        return Ok(json!({ "path": path.as_deref().map(text) }));
    }
    Err("a project is asked to find, of_file, create or config".into())
}

fn folder_of(value: &Value) -> Option<PathBuf> {
    value.as_str().map(PathBuf::from)
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use std::slice::from_ref;

    /// A folder of this test's own, with the folders `inside` it.
    fn folder(tag: &str, inside: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("clausters-project-{tag}-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(dir.join(inside)).unwrap();
        dir
    }

    fn found(choice: &Choice, named: Option<&Path>, starts: &[PathBuf]) -> Option<PathBuf> {
        let place = Place::find_with(choice, named, starts).unwrap();
        place.project.map(|p| p.root().to_path_buf())
    }

    /// The folder told wins over the variable's, and that over the nearest
    /// one walking up; none is none whatever there is.
    #[test]
    fn the_project_is_the_one_told_then_the_variable_s_then_the_nearest() {
        let dir = folder("rule", "a/inner/deep");
        let (a, inner) = (dir.join("a"), dir.join("a/inner"));
        let other = dir.join("other");
        assert_eq!(found(&Choice::Nearest, None, from_ref(&inner)), None);
        for made in [&a, &inner, &other] {
            Project::create(made).unwrap();
        }
        let deep = [inner.join("deep")];
        assert_eq!(found(&Choice::Nearest, None, &deep), Some(inner.clone()));
        assert_eq!(found(&Choice::Nearest, None, from_ref(&a)), Some(a.clone()));
        assert_eq!(
            found(&Choice::Nearest, Some(&other), &deep),
            Some(other.clone())
        );
        let told = Choice::Folder(a.clone());
        assert_eq!(found(&told, Some(&other), &deep), Some(a.clone()));
        assert_eq!(found(&Choice::None, Some(&other), &deep), None);
        // the second start is looked from when the first is in none
        let starts = [dir.clone(), a.join("inner")];
        assert_eq!(found(&Choice::Nearest, None, &starts), Some(inner));
        std::fs::remove_dir_all(dir).ok();
    }

    /// A folder that is named and is no project is refused, by name, and a
    /// `clausters.toml` makes none.
    #[test]
    fn a_folder_named_that_is_no_project_is_refused() {
        let dir = folder("refused", "plain");
        let plain = dir.join("plain");
        std::fs::write(plain.join("clausters.toml"), "[server]\n").unwrap();
        assert_eq!(found(&Choice::Nearest, None, from_ref(&plain)), None);
        let refused = Place::find_with(&Choice::Folder(plain.clone()), None, &[]).unwrap_err();
        assert!(
            refused.contains("plain") && refused.contains(FILE),
            "{refused}"
        );
        let refused = Place::find_with(&Choice::Nearest, Some(&plain), &[]).unwrap_err();
        assert!(refused.starts_with("$CLAUSTERS_PROJECT"), "{refused}");
        std::fs::remove_dir_all(dir).ok();
    }

    /// Making one writes its file and nothing else, and one that is there is
    /// answered with every byte of it as it was.
    #[test]
    fn making_a_project_changes_no_file_that_was_there() {
        let dir = folder("make", "");
        std::fs::write(dir.join("piece.py"), "pass\n").unwrap();
        let project = Project::create(&dir).unwrap();
        assert_eq!((project.root(), project.problem()), (dir.as_path(), None));
        let mut names: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        assert_eq!(names, [FILE, "piece.py"]);
        // a key this build does not know stays
        let own = "{\"format\": 1, \"later\": [1]}";
        std::fs::write(dir.join(FILE), own).unwrap();
        assert_eq!(Project::create(&dir).unwrap().problem(), None);
        assert_eq!(std::fs::read_to_string(dir.join(FILE)).unwrap(), own);
        std::fs::remove_dir_all(dir).ok();
    }

    /// One whose file cannot be read is a project all the same, and says why.
    #[test]
    fn a_file_that_cannot_be_read_is_said_and_is_a_project() {
        let dir = folder("broken", "");
        for (file, says) in [
            ("{", "cannot be read"),
            ("{}", "no format"),
            ("{\"format\": 9}", "format 9"),
        ] {
            std::fs::write(dir.join(FILE), file).unwrap();
            let project = Project::at(&dir).unwrap();
            assert!(project.problem().unwrap().contains(says), "{file}");
        }
        std::fs::remove_dir_all(dir).ok();
    }

    /// A path is absolute with no `.` and no `..`, and the root has nothing
    /// above it.
    #[test]
    fn a_path_is_absolute_as_it_is_written() {
        let plain = absolute(Path::new("/a/./b/../c"));
        assert!(plain.ends_with("a/c"), "{plain:?}");
        assert_eq!(absolute(Path::new("/..")), absolute(Path::new("/")));
    }

    /// The data folder told is the only one; a project's goes over the
    /// user's.
    #[test]
    fn the_project_goes_over_the_user_s_and_a_data_folder_told_is_alone() {
        let dir = folder("layers", "");
        let data = |only: Option<&str>, user: Option<&str>| Data {
            only: only.map(str::to_string),
            user: user.map(str::to_string),
        };
        let project = Project::create(&dir).unwrap();
        assert_eq!(
            data(Some("/d"), Some("/u")).layers(Some(&project)),
            [PathBuf::from("/d")]
        );
        assert_eq!(
            data(None, Some("/u")).layers(Some(&project)),
            [dir.clone(), PathBuf::from("/u")]
        );
        assert_eq!(data(None, Some("/u")).layers(None), [PathBuf::from("/u")]);
        std::fs::remove_dir_all(dir).ok();
    }

    /// A client's door answers what the rule does, and says why it refused.
    #[test]
    fn a_client_asks_by_one_document() {
        let dir = folder("asked", "in/deep");
        let root = dir.join("in");
        let made = answer(&json!({ "create": root }));
        assert_eq!(made, json!({ "root": root }));
        let none = answer(&json!({"find": {"project": false, "starts": [root.join("deep")]}}));
        assert_eq!(none["root"], Value::Null);
        assert_eq!(none["start"], json!(root.join("deep")));
        let told = answer(&json!({"find": {"project": root, "starts": []}}));
        assert_eq!(told, json!({"root": root, "start": root, "problem": null}));
        std::fs::write(root.join("clausters.toml"), "").unwrap();
        let config = answer(&json!({ "config": root.join("deep") }));
        assert_eq!(config["path"], json!(root.join("clausters.toml")));
        assert!(answer(&json!({"find": {"project": dir}}))["error"].is_string());
        assert!(answer(&json!({}))["error"].is_string());
        std::fs::remove_dir_all(dir).ok();
    }
}
