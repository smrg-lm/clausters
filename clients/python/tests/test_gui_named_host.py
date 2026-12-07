"""The host an editor names for its session: read from the environment, and
pointed at the session's server with ``/gui_server``."""

from clausters.base.ids import IdShare
from clausters.gui.host import HOST_VARIABLE, GuiHost, named_host


def test_the_environment_names_the_host_by_carrier(monkeypatch):
    monkeypatch.delenv(HOST_VARIABLE, raising=False)
    assert named_host() is None
    monkeypatch.setenv(HOST_VARIABLE, "udp://127.0.0.1:40001 ws://127.0.0.1:40002")
    assert named_host() == ("127.0.0.1", 40001), "the udp:// one, whose port takes TCP"
    monkeypatch.setenv(HOST_VARIABLE, "ws://127.0.0.1:40002")
    assert named_host() is None, "nothing this client speaks"
    monkeypatch.setenv(HOST_VARIABLE, "localhost:40003")
    assert named_host() == ("localhost", 40003), "a bare address is UDP's"


def test_a_host_is_pointed_at_a_server():
    host = GuiHost()
    sent = []
    host._send = lambda addr, *args: sent.append((addr, *args))
    host.server("127.0.0.1:57110", shm="/clausters", id_share=IdShare(1, 2))
    host.server("127.0.0.1:57110")
    assert sent == [
        ("/gui_server", "127.0.0.1:57110", "/clausters", "1/2"),
        ("/gui_server", "127.0.0.1:57110", "", ""),
    ]


def test_a_named_host_busy_when_first_asked_is_waited_for(monkeypatch):
    """The host an editor names is there: one that answers only after a
    while (an editor still starting) is attached to, not found missing."""
    import socket
    import threading
    import time

    import importlib

    plot = importlib.import_module("clausters.plot")

    host = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    host.bind(("127.0.0.1", 0))
    host.settimeout(5)

    def answer_late():
        try:
            _, sender = host.recvfrom(1024)
        except OSError:
            return
        time.sleep(0.6)  # past what an attach waits for a host nobody named
        host.sendto(b"/gui_info\x00\x00\x00,\x00\x00\x00", sender)

    threading.Thread(target=answer_late, daemon=True).start()
    monkeypatch.setenv(HOST_VARIABLE, f"udp://127.0.0.1:{host.getsockname()[1]}")
    monkeypatch.setattr(GuiHost, "start", lambda self: self)
    monkeypatch.setattr(plot, "_own_host", None)
    monkeypatch.setattr(plot, "_own_host_server", None)
    try:
        attached = plot._ambient_host()
        assert attached.target == ("127.0.0.1", host.getsockname()[1])
    finally:
        host.close()
