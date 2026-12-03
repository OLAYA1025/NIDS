import numpy as np
import pandas as pd
import pytest

from nids import config
from nids.config import feature_columns
from nids.features import extract_flows, in_scope, iter_flows, to_feature_matrix


@pytest.fixture(scope="module")
def flows(tiny_pcap) -> pd.DataFrame:
    return extract_flows(tiny_pcap)


def test_extract_flows_returns_expected_columns(flows):
    assert "bidirectional_packets" in flows.columns
    assert "src_ip" in flows.columns
    assert "dst_ip" in flows.columns
    assert "bidirectional_first_seen_ms" in flows.columns


def test_feature_columns_exist_in_real_nfstream_output(flows):
    missing = [c for c in config.FEATURE_COLUMNS + ["dst_port"] if c not in flows.columns]
    assert missing == []


def test_flow_count_for_tiny_pcap(flows):
    assert len(flows) >= 22


def test_feature_matrix_shape_and_dtype(flows):
    X = to_feature_matrix(flows)
    assert X.shape == (len(flows), len(feature_columns()))
    assert X.dtype == np.float32


def test_feature_matrix_with_dst_port(flows):
    X = to_feature_matrix(flows, use_dst_port=True)
    assert X.shape[1] == len(feature_columns(use_dst_port=True))
    np.testing.assert_array_equal(X[:, -1], flows["dst_port"].to_numpy(dtype=np.float32))


def test_feature_matrix_column_order(flows):
    X = to_feature_matrix(flows)
    cols = feature_columns()
    for i in (0, len(cols) // 2, len(cols) - 1):
        np.testing.assert_array_equal(X[:, i], flows[cols[i]].to_numpy(dtype=np.float32))


def test_feature_matrix_has_no_nan_or_inf(flows):
    df = flows.copy()
    cols = feature_columns()
    df[cols[3:6]] = df[cols[3:6]].astype("float64")
    df.loc[df.index[0], cols[3]] = np.nan
    df.loc[df.index[1], cols[4]] = np.inf
    df.loc[df.index[2], cols[5]] = -np.inf
    X = to_feature_matrix(df)
    assert np.isfinite(X).all()
    assert X[0, 3] == 0 and X[1, 4] == 0 and X[2, 5] == 0


def test_feature_matrix_missing_column_raises(flows):
    df = flows.drop(columns=["bidirectional_packets"])
    with pytest.raises(KeyError, match="bidirectional_packets"):
        to_feature_matrix(df)


def test_icmp_and_single_packet_flows_do_not_crash(flows):
    icmp = flows[flows["protocol"] == 1]
    single = flows[flows["bidirectional_packets"] == 1]
    assert len(icmp) >= 1
    assert len(single) >= 20
    X = to_feature_matrix(pd.concat([icmp, single]))
    assert np.isfinite(X).all()


def test_empty_pcap_returns_empty_dataframe(empty_pcap):
    df = extract_flows(empty_pcap)
    assert isinstance(df, pd.DataFrame)
    assert len(df) == 0


def test_iter_flows_matches_extract_flows(tiny_pcap, flows):
    rows = [dict(zip(f.keys(), f.values())) for f in iter_flows(tiny_pcap)]
    assert len(rows) == len(flows)
    X_live = np.vstack([to_feature_matrix(pd.DataFrame([r])) for r in rows])
    X_batch = to_feature_matrix(flows)
    key = lambda X: X[np.lexsort(X.T[::-1])]  # noqa: E731 - orden independiente
    np.testing.assert_array_equal(key(X_live), key(X_batch))


def test_iter_flow_frames_chunks_concat_to_extract_flows(tiny_pcap, flows):
    from nids.features import iter_flow_frames

    chunks = list(iter_flow_frames(tiny_pcap, chunk_size=5))
    assert len(chunks) >= 5
    assert all(0 < len(c) <= 5 for c in chunks)
    joined = pd.concat(chunks, ignore_index=True)
    assert list(joined.columns) == list(flows.columns)
    pd.testing.assert_frame_equal(joined, flows)


def test_iter_flow_frames_empty_pcap_yields_nothing(empty_pcap):
    from nids.features import iter_flow_frames

    assert list(iter_flow_frames(empty_pcap)) == []


# --- in_scope -------------------------------------------------------------------


def test_in_scope_drops_igmp_multicast_broadcast():
    cases = [
        (2, "192.168.50.1", False),  # IGMP
        (17, "224.0.0.251", False),  # mDNS IPv4
        (17, "ff02::fb", False),  # mDNS IPv6
        (17, "255.255.255.255", False),  # broadcast
        (17, "8.8.8.8", True),
        (6, "192.168.50.1", True),
        (6, "2001:db8::1", True),
        (6, "", True),  # IP vacía: en alcance
        (6, "nan", True),
        (6, None, True),
        (6, np.nan, True),
        (6, "no-es-una-ip", True),
        (17, "224.0.0.251", False),  # repetida: misma respuesta
    ]
    df = pd.DataFrame({"protocol": [c[0] for c in cases], "dst_ip": [c[1] for c in cases]})
    mask = in_scope(df)
    assert mask.dtype == bool and mask.shape == (len(cases),)
    assert mask.tolist() == [c[2] for c in cases]


def test_in_scope_empty_and_missing_columns():
    empty = in_scope(pd.DataFrame({"protocol": [], "dst_ip": []}))
    assert empty.dtype == bool and empty.shape == (0,)
    with pytest.raises(KeyError):
        in_scope(pd.DataFrame({"dst_ip": ["8.8.8.8"]}))
