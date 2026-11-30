from nids import config
from nids.config import feature_columns

FORBIDDEN_SUBSTRINGS = ("src_ip", "dst_ip", "src_port", "src_mac", "timestamp", "_seen_ms")


def test_feature_columns_exclude_topology():
    cols = feature_columns()
    for col in cols:
        for bad in FORBIDDEN_SUBSTRINGS:
            assert bad not in col, f"{col} contiene {bad}"
    assert "id" not in cols
    assert "expiration_id" not in cols
    assert "dst_port" not in feature_columns()
    assert "dst_port" in feature_columns(use_dst_port=True)


def test_feature_columns_are_unique_and_not_aliased():
    cols = feature_columns()
    assert len(cols) == len(set(cols))
    # La función devuelve una copia: modificarla no altera la lista global.
    cols.append("x")
    assert "x" not in config.FEATURE_COLUMNS


def test_classes_order():
    assert config.CLASSES == ["Benigno", "PortScan", "DoS", "DDoS", "FuerzaBruta"]


def test_timeouts_are_positive_ints():
    assert isinstance(config.IDLE_TIMEOUT_S, int)
    assert isinstance(config.ACTIVE_TIMEOUT_S, int)
    assert 0 < config.IDLE_TIMEOUT_S < config.ACTIVE_TIMEOUT_S
