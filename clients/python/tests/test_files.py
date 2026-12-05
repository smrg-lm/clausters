"""A file written whole or not at all (`clausters.base._files`)."""

import os
import stat
import sys

import pytest

from clausters.base._files import write_file


def test_a_write_replaces_the_file_and_leaves_nothing_beside_it(tmp_path):
    path = tmp_path / "take.mid"
    write_file(path, b"one")
    write_file(str(path), b"two")
    assert path.read_bytes() == b"two"
    assert os.listdir(tmp_path) == ["take.mid"]
    with pytest.raises(FileNotFoundError, match="nowhere"):
        write_file(tmp_path / "nowhere" / "a", b"")


def test_a_write_that_fails_leaves_the_file_as_it_was(tmp_path, monkeypatch):
    path = tmp_path / "take.mid"
    path.write_bytes(b"the take")

    def full(*_):
        raise OSError("no space left")

    monkeypatch.setattr(os, "fsync", full)
    with pytest.raises(OSError, match="no space"):
        write_file(path, b"half")
    assert path.read_bytes() == b"the take"
    assert os.listdir(tmp_path) == ["take.mid"]


@pytest.mark.skipif(sys.platform == "win32", reason="links and modes of a disk of unix")
def test_a_link_and_the_permissions_stay(tmp_path):
    real, link = tmp_path / "real", tmp_path / "link"
    real.write_bytes(b"old")
    real.chmod(0o640)
    link.symlink_to("real")
    write_file(link, b"new")
    assert link.is_symlink() and real.read_bytes() == b"new"
    assert stat.S_IMODE(real.stat().st_mode) == 0o640
    real.chmod(0o440)
    if not os.access(real, os.W_OK):
        with pytest.raises(PermissionError):
            write_file(link, b"over")
        assert real.read_bytes() == b"new"
    write_file("/dev/null", b"nowhere")
