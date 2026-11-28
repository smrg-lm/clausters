"""The menu builders: an entry of each kind as the wire reads it
(mirrored by clients/web/tests/gui-menu.test.ts)."""

from clausters.gui import guidef


def test_an_open_recent_names_the_kinds_it_lists():
    entry = guidef.entry("Open Recent", recent=["wav", "flac"])
    assert entry == {"label": "Open Recent", "recent": ["wav", "flac"]}
    assert guidef.entry("Open Recent", recent=[]) == {"label": "Open Recent", "recent": []}
