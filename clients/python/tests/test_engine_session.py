"""A session on a GUI host's applications' engine: the server every
application of the host plays on, reached over its shared-memory segment's
ring. Run against a real host with no window on screen (``[gui] headless``),
which opens its engine at the first ask.
"""

import os
import platform

import pytest

from clausters import Session
from clausters.base import OscShmInterface
from clausters.errors import CommandError


@pytest.fixture
def engine(gui_host):
    try:
        return gui_host.engine()
    except CommandError as e:
        pytest.skip(f"the host has no engine here: {e}")


def test_the_host_says_where_its_engine_is_served(gui_host, engine):
    assert os.path.exists(engine["shm"])
    # the applications keep the other half of the engine's ids
    assert engine["share"] == [0, 2]
    assert gui_host.engine() == engine, "asked again, the same engine"


def test_a_session_plays_on_the_hosts_engine(gui_host, engine):
    session = Session.live(engine=gui_host)
    try:
        server = session.server
        assert isinstance(server.interface, OscShmInterface)
        assert server.on_engine and server.shm == engine["shm"]
        assert session.gui() is gui_host, "the host is the session's"
        assert server.sync() >= 0
        assert server.status() is not None
        # sized from the engine, not from the defaults: a panic stops every
        # transport it has, the applications' among them
        assert server.options.transports == server.query_info().transports
        # its clock reads the engine's sample counter in the segment
        assert type(session.timebase).__name__ == "SampleClockTimebase"
        # one client on a segment's ring: a second is refused, not corrupted
        with pytest.raises(RuntimeError, match="one client"):
            OscShmInterface(engine["shm"])
    finally:
        session.close()
    # a host the session was given is the giver's, and stays
    assert gui_host.engine() == engine
    OscShmInterface(engine["shm"]).close()


def test_the_environment_names_the_engine(gui_host, engine, monkeypatch):
    monkeypatch.setenv("CLAUSTERS_ENGINE_SHM", engine["shm"])
    monkeypatch.setenv("CLAUSTERS_ENGINE_SHARE", "0/2")
    session = Session.live()
    try:
        assert session.server.on_engine
        assert session.server.shm == engine["shm"]
    finally:
        session.close()


def test_an_editors_session_asks_its_host_for_the_engine(gui_host, engine, monkeypatch):
    # what clausters-editor tells the session it runs: its host, and that the
    # host's engine is the session's default -- the host is asked, so a
    # headless editor's engine is opened by the asking
    monkeypatch.setenv("CLAUSTERS_GUI_HOST", f"udp://127.0.0.1:{gui_host.target[1]}")
    monkeypatch.setenv("CLAUSTERS_ENGINE_SHM", engine["shm"])
    session = Session.live()
    try:
        assert session.server.on_engine
        assert session.server.shm == engine["shm"]
        attached = session.gui()
        assert attached is not gui_host and attached.target[1] == gui_host.target[1]
    finally:
        session.close()
    assert gui_host.engine() == engine, "the editor's host stays"


def test_a_session_cannot_stop_the_hosts_engine(gui_host, engine):
    # the engine runs as long as its host: a quit is refused with the reason,
    # and the engine and the handle go on as they were
    session = Session.live(engine=gui_host)
    try:
        server = session.server
        with pytest.raises(CommandError, match="an application holds this engine"):
            server.quit()
        assert server.status() is not None
        assert server.boot() is server, "an engine is up: nothing to start"
        # a handle closed on it says so, rather than a boot that seems to work
        server.close()
        with pytest.raises(OSError, match="was closed"):
            server.boot()
        with pytest.raises(OSError, match="was closed"):
            server.status()
    finally:
        session.close()
    assert gui_host.engine() == engine


@pytest.mark.skipif(platform.system() != "Linux", reason="plugins are hosted on Linux alone")
def test_the_hosts_engine_hosts_plugins(gui_host, engine, tmp_path):
    # a binary that is no plugin comes back as a row that says so, which takes
    # a host built with the formats and the helper found beside it: what is
    # packaged has both
    (tmp_path / "broken.clap").write_bytes(b"not a plugin")
    session = Session.live(engine=gui_host)
    try:
        rows = session.server.scan_plugins(str(tmp_path), timeout=30.0)
    finally:
        session.close()
    assert [os.path.basename(row["path"]) for row in rows] == ["broken.clap"], rows
    assert "helper not found" not in str(rows)
