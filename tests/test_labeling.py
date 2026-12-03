from datetime import datetime
from pathlib import Path
from zoneinfo import ZoneInfo

import pandas as pd
import pytest

from nids.config import CLASSES
from nids.labeling import EXCLUDE_LABEL, AttackWindow, label_flows, load_schedule

TZ = "America/Moncton"
ADT = ZoneInfo(TZ)
ATK = "172.16.0.1"
VIC = "192.168.10.50"
REAL_SCHEDULE = Path(__file__).resolve().parents[1] / "data" / "attack_schedule.yaml"


def _ms(dt: datetime) -> int:
    return int(dt.timestamp() * 1000)


def _local(h, m, s=0, day=4):
    return datetime(2017, 7, day, h, m, s, tzinfo=ADT)


def _df(rows):
    """rows: (src_ip, dst_ip, datetime aware)."""
    return pd.DataFrame(
        {
            "src_ip": [r[0] for r in rows],
            "dst_ip": [r[1] for r in rows],
            "bidirectional_first_seen_ms": [_ms(r[2]) for r in rows],
        }
    )


@pytest.fixture
def schedule():
    return [
        AttackWindow("FuerzaBruta", ATK, VIC, _local(9, 17), _local(10, 30)),
        AttackWindow("PortScan", ATK, VIC, _local(12, 30, day=7), _local(15, 40, day=7)),
        AttackWindow(EXCLUDE_LABEL, ATK, "192.168.10.51", _local(15, 11, day=5), _local(15, 33, day=5)),
    ]


def test_flow_in_window_from_attacker_is_labeled_attack(schedule):
    labels = label_flows(_df([(ATK, VIC, _local(9, 30))]), schedule, TZ)
    assert labels.tolist() == ["FuerzaBruta"]


def test_flow_outside_window_is_benign(schedule):
    labels = label_flows(_df([(ATK, VIC, _local(11, 0)), (ATK, VIC, _local(9, 16, 59))]), schedule, TZ)
    assert labels.tolist() == ["Benigno", "Benigno"]


def test_window_bounds_are_inclusive(schedule):
    labels = label_flows(_df([(ATK, VIC, _local(9, 17)), (ATK, VIC, _local(10, 30))]), schedule, TZ)
    assert labels.tolist() == ["FuerzaBruta", "FuerzaBruta"]


def test_window_end_covers_the_whole_last_second(schedule):
    # El fin de ventana tiene resolución de segundo: 10:30:00 cubre hasta 10:30:00.999.
    end_ms = _ms(_local(10, 30))
    df = pd.DataFrame(
        {
            "src_ip": [ATK, ATK],
            "dst_ip": [VIC, VIC],
            "bidirectional_first_seen_ms": [end_ms + 500, end_ms + 1000],
        }
    )
    assert label_flows(df, schedule, TZ).tolist() == ["FuerzaBruta", "Benigno"]


def test_real_schedule_portscan_ddos_boundary():
    # Viernes: PortScan termina 15:40:00 y DDoS empieza 15:40:00. Con el fin
    # "hasta el final del segundo" y la regla de que gana la primera ventana,
    # todo el segundo 15:40:00 es PortScan y 15:40:01 ya es DDoS.
    sched = load_schedule(str(REAL_SCHEDULE))
    t0 = _ms(_local(15, 40, day=7))
    df = pd.DataFrame(
        {
            "src_ip": [ATK] * 4,
            "dst_ip": [VIC] * 4,
            "bidirectional_first_seen_ms": [t0 - 1, t0, t0 + 999, t0 + 1000],
        }
    )
    assert label_flows(df, sched, TZ).tolist() == ["PortScan", "PortScan", "PortScan", "DDoS"]


def test_flow_in_window_wrong_ip_is_benign(schedule):
    df = _df([("10.0.0.1", VIC, _local(9, 30)), (ATK, "192.168.10.3", _local(9, 30))])
    assert label_flows(df, schedule, TZ).tolist() == ["Benigno", "Benigno"]


def test_flow_matches_either_direction(schedule):
    labels = label_flows(_df([(VIC, ATK, _local(9, 30))]), schedule, TZ)
    assert labels.tolist() == ["FuerzaBruta"]


def test_labels_are_subset_of_classes(schedule):
    df = _df(
        [
            (ATK, VIC, _local(9, 30)),
            (ATK, VIC, _local(13, 0, day=7)),
            ("1.2.3.4", "5.6.7.8", _local(9, 30)),
        ]
    )
    labels = label_flows(df, schedule, TZ)
    assert set(labels) <= set(CLASSES)
    assert labels.index.equals(df.index)


def test_out_of_scope_attack_is_excluded_not_benign(schedule):
    labels = label_flows(_df([("192.168.10.51", ATK, _local(15, 20, day=5))]), schedule, TZ)
    assert labels.tolist() == [EXCLUDE_LABEL]


def test_timezone_conversion_adt(schedule):
    utc = ZoneInfo("UTC")
    df = _df(
        [
            (ATK, VIC, datetime(2017, 7, 4, 12, 20, tzinfo=utc)),  # 09:20 ADT
            (ATK, VIC, datetime(2017, 7, 4, 9, 20, tzinfo=utc)),  # 06:20 ADT
        ]
    )
    assert label_flows(df, schedule, TZ).tolist() == ["FuerzaBruta", "Benigno"]


def test_first_matching_window_wins():
    sched = [
        AttackWindow("PortScan", ATK, VIC, _local(9, 0), _local(10, 0)),
        AttackWindow("DDoS", ATK, VIC, _local(9, 30), _local(11, 0)),
    ]
    labels = label_flows(_df([(ATK, VIC, _local(9, 45)), (ATK, VIC, _local(10, 30))]), sched, TZ)
    assert labels.tolist() == ["PortScan", "DDoS"]


def test_naive_window_is_localized_with_tz():
    sched = [AttackWindow("DoS", ATK, VIC, datetime(2017, 7, 4, 9, 0), datetime(2017, 7, 4, 10, 0))]
    utc = ZoneInfo("UTC")
    df = _df([(ATK, VIC, datetime(2017, 7, 4, 12, 30, tzinfo=utc))])
    assert label_flows(df, sched, TZ).tolist() == ["DoS"]


def test_empty_dataframe_returns_empty_series(schedule):
    labels = label_flows(_df([]), schedule, TZ)
    assert len(labels) == 0


def _write(tmp_path, body: str) -> str:
    p = tmp_path / "s.yaml"
    p.write_text(body)
    return str(p)


def test_load_schedule_expands_ip_lists(tmp_path):
    path = _write(
        tmp_path,
        """
timezone: America/Moncton
attacks:
  - name: x
    label: Excluir
    date: "2017-07-07"
    start: "09:30:00"
    end: "12:59:59"
    attacker_ip: 205.174.165.73
    victim_ip: [192.168.10.15, 192.168.10.9]
""",
    )
    sched = load_schedule(path)
    assert [(w.attacker_ip, w.victim_ip) for w in sched] == [
        ("205.174.165.73", "192.168.10.15"),
        ("205.174.165.73", "192.168.10.9"),
    ]
    w = sched[0]
    assert w.label == EXCLUDE_LABEL
    assert w.start == datetime(2017, 7, 7, 9, 30, tzinfo=ADT)
    assert w.end == datetime(2017, 7, 7, 12, 59, 59, tzinfo=ADT)
    assert w.start.utcoffset() is not None


def test_load_schedule_rejects_unknown_label(tmp_path):
    path = _write(
        tmp_path,
        """
timezone: America/Moncton
attacks:
  - name: x
    label: Infiltration
    date: "2017-07-06"
    start: "09:00:00"
    end: "10:00:00"
    attacker_ip: 1.1.1.1
    victim_ip: 2.2.2.2
""",
    )
    with pytest.raises(ValueError):
        load_schedule(path)


def test_real_schedule_covers_every_attack_class():
    sched = load_schedule(str(REAL_SCHEDULE))
    labels = {w.label for w in sched}
    assert labels <= set(CLASSES) | {EXCLUDE_LABEL}
    assert set(CLASSES) - {"Benigno"} <= labels
    assert EXCLUDE_LABEL in labels
    for w in sched:
        assert w.start.tzinfo is not None and w.start <= w.end


def test_real_schedule_labels_tuesday_ftp_patator():
    sched = load_schedule(str(REAL_SCHEDULE))
    utc = ZoneInfo("UTC")
    df = _df(
        [
            (ATK, VIC, datetime(2017, 7, 4, 12, 20, tzinfo=utc)),
            (ATK, VIC, datetime(2017, 7, 4, 9, 20, tzinfo=utc)),
        ]
    )
    assert label_flows(df, sched, TZ).tolist() == ["FuerzaBruta", "Benigno"]


def test_attack_names_matches_label_windows():
    from nids.labeling import attack_names

    sched = [
        AttackWindow("FuerzaBruta", ATK, VIC, _local(9, 0), _local(10, 0), "FTP-Patator"),
        AttackWindow("FuerzaBruta", ATK, VIC, _local(9, 30), _local(11, 0), "SSH-Patator"),
        AttackWindow("FuerzaBruta", ATK, "192.168.10.9", _local(9, 0), _local(11, 0), "FTP-Patator"),
    ]
    df = _df(
        [
            (ATK, VIC, _local(9, 45)),  # encajan dos: gana la primera
            (VIC, ATK, _local(10, 0)),  # fin de la primera, otra dirección
            (ATK, VIC, _local(10, 30)),  # solo la segunda
            (ATK, "192.168.10.9", _local(10, 30)),  # mismo nombre en otro par
            ("1.2.3.4", VIC, _local(9, 45)),  # benigno
        ]
    )
    names = attack_names(df, sched, TZ)
    assert names.tolist() == ["FTP-Patator", "FTP-Patator", "SSH-Patator", "FTP-Patator", ""]
    assert names.index.equals(df.index)
    labels = label_flows(df, sched, TZ)
    assert ((names == "") == (labels == "Benigno")).all()
    assert attack_names(_df([]), sched, TZ).tolist() == []


def test_load_schedule_fills_window_name():
    sched = load_schedule(str(REAL_SCHEDULE))
    names = {w.name for w in sched}
    assert {"FTP-Patator", "SSH-Patator"} <= names
    assert "" not in names
