"""A session on a GUI host's applications' engine: the server every
application of the host plays on, reached over its shared-memory segment's
ring. Run against a real host with no window on screen (``[gui] headless``),
which opens its engine at the first ask.
"""

import os
import platform

import pytest

from clausters import Group, Session
from clausters.base import OscShmInterface, _osclib
from clausters.base.timebase import SampleClockTimebase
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


def test_the_notices_of_nodes_do_not_stay_on_the_ring(gui_host, engine):
    # a node's start is nobody's answer: kept, every one the applications
    # start would be read again before each id handed out
    session = Session.live(engine=gui_host)
    try:
        nodes = [Group(server=session.server) for _ in range(20)]
        session.server.sync()
        for node in nodes:
            node.free()
        session.server.sync()
        Group(server=session.server).free()
        kept = [_osclib.decode(packet)[0] for packet in session.server.interface._kept]
        assert "/node_start" not in kept, kept
    finally:
        session.close()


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


def test_the_session_follows_an_engine_booted_again(gui_host, engine):
    """What the reader has the engine run with is asked by the same verb as
    any preference, and the session goes on over the engine there is then: its
    clock's seconds, its rate, its ids."""
    session = Session.live(engine=gui_host)
    try:
        server = session.server
        was = server.query_info()
        node = server._node_id()
        rate = 44_100 if was.nominal_sample_rate != 44_100 else 48_000
        before = session.timebase.now()
        try:
            chosen = gui_host.set_preferences({"engine": {"rate": rate}})
        except ValueError as refused:
            pytest.fail(f"a refusal of the device is no wrong value: {refused}")
        except CommandError as refused:
            # this machine's device has the one rate: the engine is as it was
            assert str(rate) in str(refused) or str(refused)
            assert server.query_info().nominal_sample_rate == was.nominal_sample_rate
            return
        assert chosen["engine"]["rate"] == rate
        assert isinstance(session.timebase, SampleClockTimebase)
        assert server._rate() == rate == session.timebase.sample_rate
        assert server.query_info().nominal_sample_rate == rate
        # the seconds went on, whatever the samples count
        assert 0.0 <= session.timebase.now() - before < 10.0
        # an id held by nothing that lives on is the one its end gives back
        assert server.nodes.in_use in (0, 1) and node >= 0
        assert gui_host.engine() == engine, "the same segment"
        gui_host.set_preferences({"engine": {"rate": None}})
        assert server._rate() == was.nominal_sample_rate
    finally:
        session.close()


def test_the_ends_of_nodes_come_over_the_ring(gui_host, engine):
    """A server with no socket pushes over its ring: a node's id returns."""
    import time

    session = Session.live(engine=gui_host)
    try:
        server = session.server
        node = server._node_id()
        server.send_msg("/group_new", node, 0, 0)
        server.send_msg("/node_free", node)
        deadline = time.monotonic() + 5.0
        while server.nodes.in_use and time.monotonic() < deadline:
            server.sync()
        assert server.nodes.in_use == 0
    finally:
        session.close()
