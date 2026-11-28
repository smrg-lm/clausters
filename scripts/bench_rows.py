"""The server's benchmark output, read once.

`crates/clausters-server/examples/bench.rs --json` writes one record per row,
`{name, x_real_time, peak_block, gated}`. Two programs read it and answer two
different questions over it, so they stay two comparisons with one reader:

* `scripts/bench-gate.py`, CI's cost gate: an A/B of two builds on one
  runner, back to back, the best reading of each side against a threshold
  per metric;
* the audit harness's `bench` parser (`audit/scripts/audit.py`): the rows as
  metrics of a sealed record, whose medians `compare` and `baseline.py` hold
  to a tolerance calibrated from same-code records.

What both need of the format is here: how the records are written, which
metrics a row has, their units and which way is better, and whether a row
may fail anything.
"""

import json

#: The metrics a row may carry, as `(key, unit, direction)`: `higher` when a
#: larger number is better, `lower` when a smaller one is.
METRICS = (
    ("x_real_time", "ratio", "higher"),
    ("peak_block", "microseconds", "lower"),
)


def rows(text):
    """The records of one run: a JSON array, one object, or JSON lines."""
    try:
        records = json.loads(text)
        if isinstance(records, dict):
            records = [records]
    except ValueError:
        records = [json.loads(line) for line in text.splitlines() if line.startswith("{")]
    if not isinstance(records, list) or any(not isinstance(r, dict) for r in records):
        raise ValueError("Benchmark must emit an array of records or JSONL records")
    if not records:
        raise ValueError("Benchmark produced no JSON records")
    return records


def gated(row):
    """Whether a row may fail a comparison. The bench says so of every row;
    one that says nothing is not stable enough to say it of."""
    return row.get("gated") is True
