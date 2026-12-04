"""Tests del formato de horas compartido por el detector y el colector."""

import re

from nids import live
from nids.timefmt import ts_iso

PATTERN = r"^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}\.\d{3}Z$"


def test_ts_iso_format_and_shared_with_live():
    assert ts_iso(1796408405123) == "2026-12-04T18:20:05.123Z"
    assert ts_iso(1796408405123.9) == "2026-12-04T18:20:05.123Z"
    assert re.match(PATTERN, ts_iso(0))
    assert live._ts_iso is ts_iso
