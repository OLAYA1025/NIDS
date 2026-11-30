import numpy as np
import pandas as pd

from nids.train import split_train_val

DAY_MS = 86_400_000


def _benign_day(day: str, offset_ms: int, n: int = 200) -> pd.DataFrame:
    return pd.DataFrame(
        {
            "bidirectional_first_seen_ms": offset_ms + np.arange(n, dtype=np.int64) * 10_000,
            "label": "Benigno",
            "day": day,
        }
    )


def test_validation_split_is_per_day():
    # El viernes empieza 4 días después del lunes: un corte único sobre la
    # línea de tiempo concatenada dejaría toda la validación en el viernes.
    train_all = pd.concat(
        [_benign_day("monday", 0), _benign_day("friday", 4 * DAY_MS)], ignore_index=True
    )
    train, val = split_train_val(train_all, train_frac=0.85, gap_s=120)
    assert set(val["day"]) == {"monday", "friday"}
    assert set(train["day"]) == {"monday", "friday"}
    # Dentro de cada día, la validación es posterior al train (corte temporal).
    for day in ("monday", "friday"):
        t_tr = train.loc[train["day"] == day, "bidirectional_first_seen_ms"]
        t_va = val.loc[val["day"] == day, "bidirectional_first_seen_ms"]
        assert t_tr.max() < t_va.min()


def test_validation_split_without_day_column_falls_back_to_single_split():
    df = _benign_day("monday", 0).drop(columns="day")
    train, val = split_train_val(df, train_frac=0.85, gap_s=120)
    assert len(train) > 0 and len(val) > 0

