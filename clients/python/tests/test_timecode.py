"""The timecode a ruler counts in, through the core every client binds: the
same values the web client's tests read."""

import pytest

from clausters import timecode, timecode_secs


def test_a_whole_rate_counts_its_frames_by_the_clock():
    assert timecode(3723.2, 25) == "01:02:03:05"
    assert timecode(-1, 25) == "-00:00:01:00"
    assert timecode_secs("00:00:01:12", 25) == 1.48


def test_a_drop_frame_count_keeps_with_the_clock():
    assert timecode(3600, 29.97, True) == "01:00:00;00"
    assert timecode(3600, 29.97) == "00:59:56:12"
    assert timecode_secs("01:00:00;00", 29.97, True) == 107892 / (30000 / 1001)


def test_a_rate_that_is_none_or_text_that_is_no_timecode_is_refused():
    with pytest.raises(ValueError):
        timecode(1, 30, True)
    with pytest.raises(ValueError):
        timecode(1, 29.5)
    with pytest.raises(ValueError):
        timecode_secs("00:00:00:25", 25)
    with pytest.raises(ValueError):
        timecode_secs("ab", 25)
