"""Modelos del NIDS.

Por ahora solo la línea base (Random Forest). Las redes de PyTorch se añaden
después y se comparan con ella usando `nids.evaluate`.
"""

import numpy as np
from sklearn.ensemble import RandomForestClassifier


def train_random_forest(
    X: np.ndarray, y: np.ndarray, random_state: int = 0
) -> RandomForestClassifier:
    """Entrena la línea base Random Forest.

    `class_weight="balanced"` pesa cada clase en proporción inversa a su
    frecuencia, para que las clases raras (p. ej. fuerza bruta) no queden
    ahogadas por el tráfico benigno. `y` puede ser de cadenas (nombres de clase).
    """
    model = RandomForestClassifier(
        n_estimators=200,
        class_weight="balanced",
        n_jobs=-1,
        random_state=random_state,
    )
    model.fit(X, y)
    return model
