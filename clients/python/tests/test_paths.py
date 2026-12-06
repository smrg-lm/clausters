"""A relative path a script types is the script's, whatever folder the server
or the GUI host it talks to was started in."""

import os

import pytest

from clausters import Buffer, Server, Session, SoundFile
from clausters._paths import loopback, same, sent
from clausters.errors import CaptureError
from clausters.base._oscinterface import OscNrtInterface, OscTcpInterface


def test_what_a_process_is_sent():
    """Absolute over this machine's files, as typed elsewhere."""
    tcp, score = OscTcpInterface("127.0.0.1", 1), OscNrtInterface()
    here = os.path.join(os.getcwd(), "takes", "a.wav")
    assert sent("takes/a.wav", tcp, "127.0.0.1") == here
    assert sent("takes/a.wav", tcp, "localhost") == here
    assert sent("/takes/a.wav", tcp, "127.0.0.1") == os.path.abspath("/takes/a.wav")
    assert sent("takes/a.wav", tcp, "studio.local") == "takes/a.wav"
    assert sent("takes/a.wav", score, "127.0.0.1") == "takes/a.wav"
    assert loopback("::1") and loopback("127.0.1.1") and not loopback("10.0.0.2")
    assert same("a.wav", "./x/../a.wav") and not same(None, None)


def test_an_offline_session_carries_no_folder_of_this_machine():
    session = Session.nrt()
    assert Buffer.read("takes/a.wav", server=session.server).path == "takes/a.wav"


def test_a_server_started_elsewhere_reads_the_script_s_files(tmp_path, monkeypatch):
    from clausters._cli import server_path

    try:
        server_path()
    except (OSError, RuntimeError):
        pytest.skip("no server built")
    away, here = tmp_path / "away", tmp_path / "here"
    away.mkdir()
    here.mkdir()
    monkeypatch.chdir(away)
    server = Server(port=57_951)
    server.boot(project=False, server_args=["--no-persist"], adopt_default=False)
    try:
        monkeypatch.chdir(here)
        SoundFile.write("take.wav", [0.25] * 480, channels=1, sample_rate=48_000.0)
        take = Buffer.read("take.wav", server=server)
        assert (take.path, take.frames) == (str(here / "take.wav"), 480)
        assert Buffer.read_channels("take.wav", [0], server=server).frames == 480
        take.read_into("take.wav")
        written = take.write("copy.wav")
        assert written.path == str(here / "copy.wav")
        assert (here / "copy.wav").exists()
        assert not list(away.iterdir())
    finally:
        server.quit()


def test_a_host_started_elsewhere_opens_and_saves_in_the_script_s_folder(
        gui_host, tmp_path, monkeypatch):
    """Every application's File verbs, and the picture of a window."""
    from clausters.document import Multitrack
    from clausters.gui.editing import AudioEditor, MultitrackEditor

    monkeypatch.chdir(tmp_path)
    SoundFile.write("take.wav", [0.25] * 480, channels=1, sample_rate=48_000.0)
    audio = AudioEditor(SoundFile.open("take.wav"))
    audio.open(gui_host)
    try:
        assert audio.file.path == str(tmp_path / "take.wav")
        assert audio.save("louder.wav") == str(tmp_path / "louder.wav")
        audio.open_file(["take.wav"])
        assert audio.file.path == str(tmp_path / "take.wav")
        # A machine with no adapter (CI's) runs the front that draws nothing,
        # which refuses the picture; the path it names is still the one sent.
        try:
            picture = audio.capture("window.png")
        except CaptureError as refused:
            assert "this front draws nothing" in str(refused)
            assert f": {tmp_path / 'window.png'}: " in str(refused)
        else:
            assert picture == str(tmp_path / "window.png")
            assert (tmp_path / "window.png").exists()
    finally:
        audio.close()
    multitrack = MultitrackEditor(Multitrack())
    multitrack.open(gui_host)
    try:
        assert multitrack.save("piece.json") == str(tmp_path / "piece.json")
        multitrack.import_audio("take.wav")
        multitrack.save()
        multitrack.open_file("piece.json")
        assert (tmp_path / "piece.json").exists()
    finally:
        multitrack.close()


def test_a_score_is_saved_in_the_script_s_folder(gui_host, tmp_path, monkeypatch):
    from clausters.gui.editing import ScoreEditor
    from clausters.notation import _abi

    try:
        _abi._engraver()
    except RuntimeError:
        pytest.skip("no engraver staged")
    monkeypatch.chdir(tmp_path)
    score = ScoreEditor(None)
    score.open(gui_host)
    score.new_file()
    try:
        assert score.save("page.mei") == str(tmp_path / "page.mei")
    finally:
        score.close()
