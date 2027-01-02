"""What a server sounds, recorded: the verbs of `ServerRecording` against a
real server, whose output may be a card that discards it."""

import array
import time

import pytest

from clausters import Server, Session
from clausters.defs import AddAction, Synth, SynthDef, dc, out


@pytest.fixture(scope="module")
def server():
    from clausters._cli import server_path

    try:
        server_path()
    except (OSError, RuntimeError):
        pytest.skip("no server built")
    server = Server(port=57_953)
    server.boot(project=False, server_args=["--no-persist"], adopt_default=False)
    # far below what is heard, and no wave to hear
    SynthDef("low", out(0.0, dc(0.001))).send(server)
    SynthDef("lower", out(0.0, dc(0.0005))).send(server)
    yield server
    server.quit()


def samples(path):
    """The float samples of a WAV, and its channels."""
    data = open(path, "rb").read()
    assert data[:4] == b"RIFF"
    fmt = data.index(b"fmt ")
    channels = int.from_bytes(data[fmt + 10:fmt + 12], "little")
    at = data.index(b"data")
    size = int.from_bytes(data[at + 4:at + 8], "little")
    assert len(data) >= at + 8 + size, "the file is whole"
    return array.array("f", data[at + 8:at + 8 + size]), channels


def wait_for(path):
    """Until something is in the file, which the writer fills by itself."""
    until = time.monotonic() + 5.0
    while not (path.exists() and path.stat().st_size > 20_000):
        assert time.monotonic() < until, "nothing was written"
        time.sleep(0.01)


def test_everything_that_sounds_is_recorded_wherever_it_is(server, tmp_path):
    path = tmp_path / "take.wav"
    assert server.prepare_for_record(path) == str(path)
    # one before the recorder and one after, both made later than it
    Synth("low", action=AddAction.HEAD, server=server)
    Synth("lower", server=server)
    server.sync()
    assert not path.exists(), "prepared, it writes nothing"
    assert server.record() == str(path)
    wait_for(path)
    assert server.stop_recording() == str(path)
    read, channels = samples(path)
    assert channels == server.query_info().channels
    assert abs(read[-channels] - 0.0015) < 1e-6
    assert server.stop_recording() is None
    server.free_all()


def test_one_at_a_time_and_a_free_all_ends_it(server, tmp_path):
    path = tmp_path / "one.wav"
    server.record(path, channels=1)
    with pytest.raises(RuntimeError, match="already recording"):
        server.record(tmp_path / "other.wav")
    with pytest.raises(RuntimeError, match="already recording"):
        server.prepare_for_record()
    wait_for(path)
    server.free_all()
    assert server.stop_recording() == str(path)
    assert samples(path)[1] == 1
    # the next one finds nothing of it in the way
    for k in range(3):
        again = tmp_path / f"again{k}.wav"
        server.record(again)
        wait_for(again)
        assert server.stop_recording() == str(again)


def test_prepared_and_never_begun_leaves_no_file(server, tmp_path, monkeypatch):
    monkeypatch.chdir(tmp_path)
    path = server.prepare_for_record()
    assert path.startswith(str(tmp_path / "clausters-")) and path.endswith(".wav")
    assert server.stop_recording() is None
    assert not list(tmp_path.iterdir())


def test_an_offline_score_is_rendered_and_not_recorded():
    with pytest.raises(RuntimeError, match="render"):
        Session.nrt().server.record()
