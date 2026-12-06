"""The project a program is in: how it is found and made, what reaches the
processes a script launches, and the host told one while it runs."""

import json
import os
import subprocess
import sys
from pathlib import Path

import pytest

import clausters.config as config
from clausters import Project
from clausters.launch import GuiProcess, ServerProcess

FILE = "clausters-project.json"


@pytest.fixture(autouse=True)
def _in_none(tmp_path, monkeypatch):
    """Each test starts in an empty folder that is in no project."""
    monkeypatch.delenv("CLAUSTERS_PROJECT", raising=False)
    monkeypatch.chdir(tmp_path)
    config._cache = None
    yield
    config._cache = None


def test_making_one_writes_its_file_and_nothing_else(tmp_path):
    song = tmp_path / "song"
    song.mkdir()
    (song / "piece.py").write_text("x = 1\n")
    project = Project.create(song)
    assert project.root == song
    assert sorted(p.name for p in song.iterdir()) == [FILE, "piece.py"]
    assert json.loads((song / FILE).read_text()) == {"format": 1}
    # one that is there is answered as it is, its own keys kept
    (song / FILE).write_text('{"format": 1, "mine": 2}')
    assert Project.create(song) == project
    assert json.loads((song / FILE).read_text())["mine"] == 2
    assert project.path("takes", "a.wav") == song / "takes" / "a.wav"


def test_the_nearest_is_found_and_the_variable_goes_first(tmp_path, monkeypatch):
    assert Project.find(tmp_path) is None
    (tmp_path / "clausters.toml").write_text("[server]\n")
    assert Project.find(tmp_path) is None, "configuration makes no project"
    outer = Project.create(tmp_path / "outer")
    inner = Project.create(tmp_path / "outer" / "inner")
    deep = inner.path("a", "b")
    deep.mkdir(parents=True)
    assert Project.find(deep) == inner
    assert Project.find(outer.root) == outer
    monkeypatch.setenv("CLAUSTERS_PROJECT", str(outer.root))
    assert Project.find(deep) == outer
    monkeypatch.setenv("CLAUSTERS_PROJECT", str(tmp_path))
    with pytest.raises(ValueError, match="CLAUSTERS_PROJECT"):
        Project.find(deep)


def test_a_script_is_in_the_project_of_its_folder(tmp_path):
    """Wherever it is run from; and its configuration is the project's."""
    project = Project.create(tmp_path / "song")
    (project.root / "clausters.toml").write_text("[client]\nport = 5123\n")
    script = project.path("src", "piece.py")
    script.parent.mkdir()
    script.write_text(
        "import clausters, clausters.config\n"
        "print(clausters.Project.find().root)\n"
        "print(clausters.config.client_config()['port'])\n")
    env = {**os.environ, "PYTHONPATH": str(Path(config.__file__).parents[1])}
    out = subprocess.run([sys.executable, str(script)], cwd=tmp_path, env=env,
                         capture_output=True, text=True, check=True).stdout.split()
    assert out == [str(project.root), "5123"]


def test_what_a_script_launches_is_told_its_project(tmp_path, monkeypatch):
    def told(process):
        argv = process._argv()
        if "--no-project" in argv:
            return False
        return argv[argv.index("--project") + 1] if "--project" in argv else None

    for process in (lambda **k: ServerProcess(binary="x", **k),
                    lambda **k: GuiProcess(binary="x", **k)):
        monkeypatch.chdir(tmp_path)
        assert told(process()) is None
        project = Project.create(tmp_path / "song")
        assert told(process(project=project)) == str(project.root)
        assert told(process(project=project.root)) == str(project.root)
        with pytest.raises(ValueError, match="no project"):
            process(project=tmp_path)._argv()
        monkeypatch.chdir(project.root)
        assert told(process()) == str(project.root)
        assert told(process(project=False)) is False


def test_a_running_host_is_told_its_project(tmp_path):
    from clausters.errors import CommandError
    from clausters.gui import GuiHost

    one, two = Project.create(tmp_path / "one"), Project.create(tmp_path / "two")
    host = GuiHost(port=57947)
    host.boot(project=one, extra_args=["--headless"], adopt_ambient=False)
    try:
        assert host.current_project() == one
        assert host.open_project(two.root) == two
        assert host.current_project() == two
        with pytest.raises(ValueError, match="no project"):
            host.open_project(tmp_path)
        assert host.project_entry("sketch") is None
        host.keep_project_entry("sketch", {"open": ["a.py"]})
        assert host.project_entry("sketch") == {"open": ["a.py"]}
        host.keep_project_entry("sketch", None)
        assert host.project_entry("sketch") is None
        assert host.close_project() is None
        assert host.current_project() is None
        with pytest.raises(CommandError, match="no project"):
            host.project_entry("sketch")
    finally:
        host.stop()
