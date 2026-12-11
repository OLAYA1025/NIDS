"""Modelos del NIDS.

- Línea base: Random Forest (scikit-learn).
- Redes de PyTorch: `ResidualMLP` (perceptrón multicapa con conexiones
  residuales) y `CNN1D` (convolución 1D sobre el vector de features).
- `train_model` entrena una red; `save_artifact` / `load_artifact` guardan y
  cargan el modelo junto con todo lo necesario para usarlo en vivo
  (normalización, clases y columnas de features).

Todos se comparan con `nids.evaluate`.
"""

from __future__ import annotations

import copy
import time
from collections.abc import Callable
from dataclasses import dataclass

import numpy as np
import torch
from sklearn.ensemble import RandomForestClassifier
from torch import nn
from torch.utils.data import DataLoader, TensorDataset

from nids import config
from nids.evaluate import evaluate

FORMAT_VERSION = 2
SUPPORTED_FORMAT_VERSIONS = (1, 2)  # v1: artefactos anteriores, sin tope de paquetes
# Tope de tamaño de paquete (bytes). Las capturas de CIC-IDS2017 se hicieron con
# las descargas de la tarjeta de red activadas (TSO/GRO) y contienen
# "super-paquetes" de más de 1514 bytes (el máximo de una trama Ethernet), sobre
# todo en DoS/DDoS. En vivo esas descargas están desactivadas y esos tamaños no
# aparecen. Topar las features de tamaño las hace comparables.
PS_CAP_BYTES = 1514
# La desviación de valores en [0, c] no puede pasar de c/2.
PS_STDDEV_CAP = PS_CAP_BYTES / 2
# Suelo de la desviación, en la escala sign·log1p. Una feature casi constante
# en train (p. ej. siempre 0) tendría desviación ~0, y cualquier valor distinto
# en vivo daría un z-score enorme. 1e-2 en escala logarítmica es muy pequeño
# frente a la variación real de las features, pero evita esa explosión.
STD_FLOOR = 1e-2
# Recorte del z-score: ningún valor estandarizado sale de [-Z_CLIP, Z_CLIP].
Z_CLIP = 10.0
MAX_CLASS_WEIGHT = 50.0
PREDICT_BATCH = 65536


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


# --- Preprocesado (único, compartido por entrenamiento y predicción) -----------


def _signed_log(X: np.ndarray) -> np.ndarray:
    X = np.asarray(X, dtype=np.float64)
    return np.sign(X) * np.log1p(np.abs(X))


def fit_scaler(X: np.ndarray) -> tuple[np.ndarray, np.ndarray]:
    """Media y desviación (con suelo) de `_signed_log(X)`; solo con el train."""
    L = _signed_log(X)
    mean = L.mean(axis=0)
    std = np.maximum(L.std(axis=0), STD_FLOOR)
    return mean.astype(np.float32), std.astype(np.float32)


def preprocess(X: np.ndarray, mean: np.ndarray, std: np.ndarray) -> np.ndarray:
    """`sign(x)·log1p(|x|)` y después estandarización (z-score) por columna.

    Las features de red (bytes, duraciones) abarcan muchos órdenes de magnitud;
    el logaritmo las comprime y el z-score las deja con media 0 y desviación 1,
    que es lo que mejor entrenan las redes. Al final se recorta a
    [-Z_CLIP, Z_CLIP], para que un valor en vivo muy alejado de lo visto en
    train no dispare la salida de la red. Es la ÚNICA transformación: la usan
    `train_model` y `Artifact.predict_proba`.
    """
    mean = np.asarray(mean, dtype=np.float64)
    std = np.asarray(std, dtype=np.float64)
    Z = (_signed_log(X) - mean) / std
    return np.clip(Z, -Z_CLIP, Z_CLIP).astype(np.float32)


def cap_packet_sizes(X: np.ndarray, feature_columns) -> np.ndarray:
    """Copia float32 de `X` con las features de tamaño de paquete topadas.

    Columnas `*_min_ps`, `*_mean_ps` y `*_max_ps` a `PS_CAP_BYTES` (1514) y
    `*_stddev_ps` a `PS_STDDEV_CAP` (757); las columnas se identifican por el
    sufijo de su nombre en `feature_columns`. No modifica `X`. Es la ÚNICA
    implementación: la usan `train.py` y `Artifact.predict_proba`.
    """
    out = np.array(X, dtype=np.float32, copy=True)
    for j, c in enumerate(feature_columns):
        if c.endswith(("_min_ps", "_mean_ps", "_max_ps")):
            np.minimum(out[:, j], PS_CAP_BYTES, out=out[:, j])
        elif c.endswith("_stddev_ps"):
            np.minimum(out[:, j], PS_STDDEV_CAP, out=out[:, j])
    return out


# Aumento de latencia: retardo de ida y vuelta (RTT) simulado, en ms.
LAT_MIN_RTT_MS = 0.1
_LAT_COLUMNS = (
    "bidirectional_packets",
    "src2dst_packets",
    "dst2src_packets",
    "bidirectional_duration_ms",
    "src2dst_duration_ms",
    "bidirectional_min_piat_ms",
    "bidirectional_mean_piat_ms",
    "bidirectional_stddev_piat_ms",
    "bidirectional_max_piat_ms",
)


def augment_latency(
    X: np.ndarray,
    feature_columns,
    rng: np.random.Generator,
    max_rtt_ms: float = 300.0,
    p: float = 0.5,
) -> np.ndarray:
    """Copia float32 de `X` con un retardo de red simulado en algunos flujos.

    "Aumento de datos" (data augmentation) es modificar los ejemplos de
    entrenamiento para que el modelo vea variantes que no están en el dataset.
    En CIC-IDS2017 las víctimas responden en ~0 ms; un móvil por Wi-Fi tarda
    100-240 ms. Aquí cada fila se elige con probabilidad `p` y, si el flujo
    tiene respuesta (al menos un paquete en cada sentido), se sortea un RTT `r`
    log-uniforme en [0.1, max_rtt_ms] ms y se ajustan solo las features de
    tiempo: duración bidireccional (+r), duración src2dst (+r si tiene 2 o más
    paquetes), mean del tiempo entre paquetes y max = max(max, r, mean); en
    flujos de 2 paquetes (un solo hueco) min = mean = max = nueva duración y
    stddev = 0. El resto de columnas no cambia. Solo para el train.
    """
    cols = list(feature_columns)
    missing = [c for c in _LAT_COLUMNS if c not in cols]
    if missing:
        raise ValueError(f"faltan columnas para el aumento de latencia: {missing}")
    j = {c: cols.index(c) for c in _LAT_COLUMNS}
    out = np.array(X, dtype=np.float32, copy=True)
    n = len(out)
    chosen = rng.random(n) < p
    r_all = np.exp(rng.uniform(np.log(LAT_MIN_RTT_MS), np.log(max_rtt_ms), size=n)).astype(np.float32)
    s2d = out[:, j["src2dst_packets"]]
    d2s = out[:, j["dst2src_packets"]]
    rows = np.flatnonzero(chosen & (s2d >= 1) & (d2s >= 1))
    if len(rows) == 0:
        return out
    r = r_all[rows]
    bp = out[rows, j["bidirectional_packets"]]

    dur = out[rows, j["bidirectional_duration_ms"]] + r
    out[rows, j["bidirectional_duration_ms"]] = dur
    s2d_rows = rows[s2d[rows] >= 2]
    out[s2d_rows, j["src2dst_duration_ms"]] += r_all[s2d_rows]
    mean = dur / np.maximum(bp - 1, 1)
    out[rows, j["bidirectional_mean_piat_ms"]] = mean
    many = bp > 2
    m_rows = rows[many]
    out[m_rows, j["bidirectional_max_piat_ms"]] = np.maximum.reduce(
        [out[m_rows, j["bidirectional_max_piat_ms"]], r[many], mean[many]]
    )
    # 2 paquetes = un solo hueco: min = mean = max = duración, stddev = 0.
    is_two = bp == 2
    two = rows[is_two]
    for k in ("bidirectional_min_piat_ms", "bidirectional_mean_piat_ms", "bidirectional_max_piat_ms"):
        out[two, j[k]] = dur[is_two]
    out[two, j["bidirectional_stddev_piat_ms"]] = 0.0
    return out


# --- Arquitecturas ------------------------------------------------------------


class _ResidualBlock(nn.Module):
    def __init__(self, width: int, dropout: float, residual: bool = True, batchnorm: bool = True):
        super().__init__()
        layers: list[nn.Module] = [nn.Linear(width, width)]
        if batchnorm:
            layers.append(nn.BatchNorm1d(width))
        layers += [nn.ReLU(), nn.Dropout(dropout)]
        self.body = nn.Sequential(*layers)
        self.residual = residual

    def forward(self, x: torch.Tensor) -> torch.Tensor:
        # Conexión residual (atajo): la salida del bloque se suma a su entrada.
        # Sin atajo (ablación) el bloque devuelve solo `body(x)`.
        return x + self.body(x) if self.residual else self.body(x)


class ResidualMLP(nn.Module):
    """Red densa con bloques residuales. Entrada (batch, n_features) → logits.

    `residual` y `batchnorm` sirven para las *ablaciones*: una ablación es
    quitar una pieza de la red cada vez (aquí el atajo residual o la capa
    BatchNorm) y ver cuánto empeora el resultado; así se mide qué aporta cada
    pieza. Por defecto están las dos (la red completa).
    """

    def __init__(
        self,
        n_features: int,
        n_classes: int,
        width: int = 128,
        n_blocks: int = 3,
        dropout: float = 0.2,
        residual: bool = True,
        batchnorm: bool = True,
    ):
        super().__init__()
        self.init_kwargs = {
            "n_features": n_features,
            "n_classes": n_classes,
            "width": width,
            "n_blocks": n_blocks,
            "dropout": dropout,
            "residual": residual,
            "batchnorm": batchnorm,
        }
        self.n_classes = n_classes
        self.input = nn.Linear(n_features, width)
        self.blocks = nn.Sequential(*[_ResidualBlock(width, dropout, residual, batchnorm) for _ in range(n_blocks)])
        self.head = nn.Linear(width, n_classes)

    def forward(self, x: torch.Tensor) -> torch.Tensor:
        return self.head(self.blocks(self.input(x)))


class CNN1D(nn.Module):
    """Convolución 1D que recorre el vector de features como una secuencia."""

    def __init__(self, n_features: int, n_classes: int):
        super().__init__()
        self.init_kwargs = {"n_features": n_features, "n_classes": n_classes}
        self.n_classes = n_classes
        self.features = nn.Sequential(
            nn.Conv1d(1, 32, kernel_size=3, padding=1),
            nn.BatchNorm1d(32),
            nn.ReLU(),
            nn.Conv1d(32, 64, kernel_size=3, padding=1),
            nn.BatchNorm1d(64),
            nn.ReLU(),
            nn.AdaptiveAvgPool1d(1),
        )
        self.head = nn.Linear(64, n_classes)

    def forward(self, x: torch.Tensor) -> torch.Tensor:
        z = self.features(x.unsqueeze(1))  # (batch, 1, n_features) -> (batch, 64, 1)
        return self.head(z.squeeze(-1))


class _FTBlock(nn.Module):
    """Bloque pre-norm del FT-Transformer: atención y FFN, cada una con atajo."""

    def __init__(self, d_token: int, n_heads: int, attn_dropout: float, ffn_dropout: float,
                 ffn_factor: float, first: bool):
        super().__init__()
        # En el primer bloque no hay LayerNorm antes de la atención (como en el artículo).
        self.norm_attn = None if first else nn.LayerNorm(d_token)
        self.attn = nn.MultiheadAttention(d_token, n_heads, dropout=attn_dropout, batch_first=True)
        self.norm_ffn = nn.LayerNorm(d_token)
        hidden = int(d_token * ffn_factor)
        self.ffn_in = nn.Linear(d_token, 2 * hidden)
        self.ffn_drop = nn.Dropout(ffn_dropout)
        self.ffn_out = nn.Linear(hidden, d_token)

    def forward(self, x: torch.Tensor, return_weights: bool = False):
        h = x if self.norm_attn is None else self.norm_attn(x)
        # Con need_weights=True y average_attn_weights=True se devuelve la
        # atención promediada sobre las cabezas: (batch, secuencia, secuencia).
        a, w = self.attn(h, h, h, need_weights=return_weights, average_attn_weights=True)
        x = x + a
        # ReGLU: se parte la salida en dos mitades (a, b) y se calcula a * relu(b).
        a_, b_ = self.ffn_in(self.norm_ffn(x)).chunk(2, dim=-1)
        x = x + self.ffn_out(self.ffn_drop(a_ * torch.relu(b_)))
        return (x, w) if return_weights else x


class FTTransformer(nn.Module):
    """FT-Transformer (Gorishniy y otros, 2021): un Transformer para datos tabulares.

    Entrada (batch, n_features) -> logits (batch, n_classes).

    Conceptos:
    - *Token*: un vector de `d_token` números que representa una pieza de la
      entrada. En un texto, un token es una palabra; aquí cada feature numérica
      es un token. El tokenizador convierte la feature `x_j` en el vector
      `x_j * W_j + b_j`, con `W_j` y `b_j` propios de esa feature.
    - *Atención*: cada token mira a todos los demás y se reescribe como una
      mezcla ponderada de ellos. Los pesos (qué tanto mira a cada uno) se
      calculan a partir de los propios tokens y suman 1; así la red aprende qué
      features conviene combinar. Con varias *cabezas* (`n_heads`) hace esto en
      paralelo con distintos criterios.
    - *CLS*: un token extra, aprendido, que se añade al final de la secuencia.
      No corresponde a ninguna feature: al atender a todas, su salida resume el
      flujo entero, y es la única que se clasifica.
    - *Pre-norm*: la LayerNorm (normalizar cada token) va ANTES de la atención y
      de la FFN, dentro de la rama residual (`x = x + f(LN(x))`). Así el atajo
      deja pasar la señal y el gradiente sin tocarlos, y entrenar es más
      estable que con la LayerNorm después. En el primer bloque se omite la de
      la atención, porque los tokens recién creados ya vienen a escala útil.
    - La FFN (red densa por token) usa ReGLU: `a * relu(b)` sobre dos mitades.

    Con `d_token=48` y 4 cabezas (el artículo usa 192 y 8) tiene ~63.000
    parámetros con 59 features: el mismo tamaño que `ResidualMLP`, para que la
    comparación sea de arquitectura y no de tamaño.
    """

    # Lote de predicción (ver `_predict_logits`): la atención de un lote grande no cabe en memoria.
    predict_batch = 2048

    def __init__(
        self,
        n_features: int,
        n_classes: int,
        d_token: int = 48,
        n_blocks: int = 3,
        n_heads: int = 4,
        attn_dropout: float = 0.2,
        ffn_dropout: float = 0.1,
        ffn_factor: float = 4 / 3,
    ):
        super().__init__()
        self.init_kwargs = {
            "n_features": n_features,
            "n_classes": n_classes,
            "d_token": d_token,
            "n_blocks": n_blocks,
            "n_heads": n_heads,
            "attn_dropout": attn_dropout,
            "ffn_dropout": ffn_dropout,
            "ffn_factor": ffn_factor,
        }
        self.n_classes = n_classes
        self.n_features = n_features
        bound = 1.0 / d_token**0.5
        self.weight = nn.Parameter(torch.empty(n_features, d_token).uniform_(-bound, bound))
        self.bias = nn.Parameter(torch.empty(n_features, d_token).uniform_(-bound, bound))
        self.cls = nn.Parameter(torch.empty(d_token).uniform_(-bound, bound))
        self.blocks = nn.ModuleList(
            [_FTBlock(d_token, n_heads, attn_dropout, ffn_dropout, ffn_factor, first=(i == 0))
             for i in range(n_blocks)]
        )
        self.head_norm = nn.LayerNorm(d_token)
        self.head = nn.Linear(d_token, n_classes)

    def _tokens(self, x: torch.Tensor) -> torch.Tensor:
        t = x.unsqueeze(-1) * self.weight + self.bias  # (batch, n_features, d_token)
        cls = self.cls.expand(len(x), 1, -1)  # el CLS va al final
        return torch.cat([t, cls], dim=1)

    def forward(self, x: torch.Tensor) -> torch.Tensor:
        z = self._tokens(x)
        for block in self.blocks:
            z = block(z)
        return self.head(torch.relu(self.head_norm(z[:, -1])))

    def attention_maps(self, Z) -> torch.Tensor:
        """Atención del token CLS hacia cada feature, por bloque.

        `Z` son features ya preprocesadas (batch, n_features). Devuelve un
        tensor (n_blocks, n_features): la atención media sobre cabezas y
        ejemplos de la fila del CLS, sin su atención a sí mismo (por eso cada
        fila suma como mucho 1). Se calcula en modo `eval` y sin gradientes.
        OJO: la atención no es una explicación causal. Dice dónde mira el CLS,
        no cuánto influye cada feature en la decisión.
        """
        was_training = self.training
        self.eval()
        try:
            with torch.no_grad():
                Z = torch.as_tensor(Z, dtype=self.weight.dtype, device=self.weight.device)
                z = self._tokens(Z)
                maps = []
                for block in self.blocks:
                    z, w = block(z, return_weights=True)
                    maps.append(w[:, -1, : self.n_features].mean(dim=0))
                return torch.stack(maps)
        finally:
            self.train(was_training)


ARCHS: dict[str, type[nn.Module]] = {
    "residual_mlp": ResidualMLP,
    "cnn1d": CNN1D,
    "ft_transformer": FTTransformer,
}


# --- Entrenamiento ------------------------------------------------------------


def _class_names(n_classes: int) -> list[str]:
    return [config.CLASSES[i] if i < len(config.CLASSES) else str(i) for i in range(n_classes)]


def class_weights(y: np.ndarray, n_classes: int) -> np.ndarray:
    """Pesos 'balanced' N / (K · n_c) para las K clases presentes, tope 50.

    Una clase rara pesa más en la pérdida, para que el modelo no la ignore. El
    tope evita que una clase con poquísimos ejemplos domine el entrenamiento.
    Las clases ausentes reciben peso 1 (no influye: no hay ejemplos suyos).
    """
    counts = np.bincount(np.asarray(y, dtype=np.int64), minlength=n_classes)
    present = counts > 0
    w = np.ones(n_classes, dtype=np.float64)
    w[present] = len(y) / (present.sum() * counts[present])
    return np.minimum(w, MAX_CLASS_WEIGHT).astype(np.float32)


def _predict_logits(model: nn.Module, Z: np.ndarray, device: str = "cpu") -> torch.Tensor:
    """Logits de `model` sobre `Z`, por lotes. El modelo debe estar en `device`
    y el resultado queda en `device` (por defecto CPU: es lo que usa el detector
    en vivo)."""
    model.eval()
    # Algunas redes (FT-Transformer) fijan un lote menor: su matriz de atención
    # crece con el cuadrado de la secuencia y no cabe con 65536 ejemplos.
    batch = getattr(model, "predict_batch", PREDICT_BATCH)
    outs = []
    with torch.no_grad():
        for i in range(0, len(Z), batch):
            outs.append(model(torch.from_numpy(Z[i : i + batch]).to(device)))
    if not outs:
        return torch.empty(0, model.n_classes, device=device)
    return torch.cat(outs)


def train_model(
    model: nn.Module,
    X_train: np.ndarray,
    y_train: np.ndarray,
    X_val: np.ndarray,
    y_val: np.ndarray,
    epochs: int = 30,
    lr: float = 1e-3,
    batch_size: int = 1024,
    patience: int = 5,
    seed: int = 0,
    augment: Callable[[np.ndarray, np.random.Generator], np.ndarray] | None = None,
    device: str = "cpu",
    weight_decay: float = 1e-4,
    class_weighted: bool = True,
) -> dict:
    """Entrena `model` y lo deja con los pesos de la mejor época.

    - Preprocesado con `preprocess`; media/desviación calculadas solo con el train.
    - Optimizador AdamW (Adam con decaimiento de pesos, una regularización):
      tasa de aprendizaje `lr` y decaimiento `weight_decay`.
    - Pérdida de entropía cruzada con pesos por clase (`class_weights`); con
      `class_weighted=False` es la entropía cruzada normal, sin pesos (ablación).
    - `device` ("cpu" o "cuda"): el modelo y cada lote (también en la
      validación) se mueven a ese dispositivo. Al terminar el modelo vuelve a
      CPU, que es donde trabajan `Artifact` y `save_artifact`.
    - Parada temprana (early stopping): tras cada época se mide el macro-F1 en
      validación; si no mejora en `patience` épocas seguidas se para, y se
      restauran los pesos de la mejor época.
    - Cada entrada de `history` trae `train_loss`, `val_macro_f1`, `val_loss`
      (entropía cruzada media en validación, con los mismos pesos por clase que
      la de entrenamiento) y `epoch_seconds` (duración de la época). Ojo:
      `train_loss` se mide en modo `train` (con dropout y con el aumento de
      datos activos, mientras los pesos aún cambian) y `val_loss` en modo
      `eval` (sin dropout, sobre datos sin aumentar), así que no son del todo
      comparables. Una curva de aprendizaje con `val_loss` que sube mientras
      `train_loss` baja indica sobreajuste.

    - Si hay `augment`, al empezar cada época se aplica al train crudo con
      `np.random.default_rng(seed + época)` y se preprocesa con la media/
      desviación del train SIN aumentar. La validación nunca se aumenta.

    `y_*` son índices de `config.CLASSES`.
    """
    torch.manual_seed(seed)
    model.to(device)
    n_classes = model.n_classes
    names = np.array(_class_names(n_classes))

    mean, std = fit_scaler(X_train)
    Z_val = preprocess(X_val, mean, std)
    y_train = np.asarray(y_train, dtype=np.int64)
    y_val = np.asarray(y_val, dtype=np.int64)
    y_train_t = torch.from_numpy(y_train)
    shuffle_gen = torch.Generator().manual_seed(seed)

    def make_loader(Z: np.ndarray) -> DataLoader:
        return DataLoader(
            TensorDataset(torch.from_numpy(Z), y_train_t),
            batch_size=batch_size,
            shuffle=True,
            generator=shuffle_gen,
        )

    loader = None if augment is not None else make_loader(preprocess(X_train, mean, std))
    weight = torch.from_numpy(class_weights(y_train, n_classes)).to(device) if class_weighted else None
    loss_fn = nn.CrossEntropyLoss(weight=weight)
    y_val_t = torch.from_numpy(y_val).to(device)
    opt = torch.optim.AdamW(model.parameters(), lr=lr, weight_decay=weight_decay)

    best_f1, best_epoch, best_state = -1.0, 0, copy.deepcopy(model.state_dict())
    history: list[dict] = []
    stale = 0
    for epoch in range(1, epochs + 1):
        t_epoch = time.perf_counter()
        if augment is not None:
            loader = None  # libera la copia aumentada de la época anterior
            X_aug = augment(X_train, np.random.default_rng(seed + epoch))
            Z_aug = preprocess(X_aug, mean, std)
            del X_aug
            loader = make_loader(Z_aug)
            del Z_aug
        model.train()
        total, seen = 0.0, 0
        for xb, yb in loader:
            xb, yb = xb.to(device), yb.to(device)
            if len(xb) < 2:  # BatchNorm no admite lotes de un solo ejemplo
                continue
            opt.zero_grad()
            loss = loss_fn(model(xb), yb)
            loss.backward()
            opt.step()
            total += loss.item() * len(xb)
            seen += len(xb)

        logits_val = _predict_logits(model, Z_val, device)
        pred = logits_val.argmax(dim=1).cpu().numpy()
        val_loss = loss_fn(logits_val, y_val_t).item() if len(y_val) else float("nan")
        val_f1 = evaluate(names[y_val], names[pred], list(names))["macro_f1"]
        history.append({
            "epoch": epoch,
            "train_loss": total / seen if seen else float("nan"),
            "val_macro_f1": val_f1,
            "val_loss": val_loss,
            "epoch_seconds": time.perf_counter() - t_epoch,
        })
        if val_f1 > best_f1:
            best_f1, best_epoch, stale = val_f1, epoch, 0
            best_state = copy.deepcopy(model.state_dict())
        else:
            stale += 1
            if stale >= patience:
                break

    model.load_state_dict(best_state)
    model.to("cpu")
    model.eval()
    return {
        "best_macro_f1": float(best_f1),
        "best_epoch": int(best_epoch),
        "history": history,
        "scaler_mean": mean,
        "scaler_std": std,
    }


# --- Artefacto ------------------------------------------------------------------


@dataclass
class Artifact:
    """Modelo listo para clasificar: red + normalización + clases + columnas."""

    model: nn.Module
    scaler_mean: np.ndarray
    scaler_std: np.ndarray
    classes: list[str]
    feature_columns: list[str]
    use_dst_port: bool
    arch: str
    cap_ps: bool = False

    def model_inputs(self, X: np.ndarray) -> np.ndarray:
        """Entrada exacta de la red para `X` crudo: tope de paquetes (si `cap_ps`)
        y después `preprocess`. Es el único camino de `X` a la red: lo usan
        `predict_proba` y `nids.explain`."""
        X = np.asarray(X)
        if X.ndim != 2 or X.shape[1] != len(self.feature_columns):
            raise ValueError(
                f"X debe tener forma (n, {len(self.feature_columns)}); recibido {X.shape}"
            )
        if self.cap_ps:
            X = cap_packet_sizes(X, self.feature_columns)
        return preprocess(X, self.scaler_mean, self.scaler_std)

    def predict_proba(self, X: np.ndarray) -> np.ndarray:
        """Probabilidad de cada clase (orden de `classes`) para cada fila de X.

        `X` es la salida cruda de `to_feature_matrix(df, self.use_dst_port)`.
        Si `cap_ps`, se aplica `cap_packet_sizes` antes de `preprocess`.
        """
        Z = self.model_inputs(X)
        logits = _predict_logits(self.model, Z)
        return torch.softmax(logits, dim=1).numpy().astype(np.float32)


def save_artifact(
    path: str,
    model: nn.Module,
    scaler_mean,
    scaler_std,
    classes,
    feature_columns,
    arch: str,
    use_dst_port: bool = False,
    model_kwargs: dict | None = None,
    cap_ps: bool = False,
) -> None:
    """Guarda el modelo como un dict de tipos simples y tensores (cargable con
    `torch.load(weights_only=True)`, que no ejecuta código arbitrario)."""
    kwargs = dict(model_kwargs if model_kwargs is not None else model.init_kwargs)
    # Compatibilidad con `main`: sus modelos no conocen `residual` ni `batchnorm`.
    # Con el valor por defecto (True) no se guardan, así el artefacto normal
    # conserva el formato de siempre; solo las ablaciones los llevan.
    if arch == "residual_mlp":
        for key in ("residual", "batchnorm"):
            if kwargs.get(key) is True:
                del kwargs[key]
    payload = {
        "format_version": FORMAT_VERSION,
        "arch": str(arch),
        "model_kwargs": kwargs,
        "state_dict": {k: v.detach().cpu() for k, v in model.state_dict().items()},
        "scaler_mean": torch.as_tensor(np.asarray(scaler_mean, dtype=np.float32)),
        "scaler_std": torch.as_tensor(np.asarray(scaler_std, dtype=np.float32)),
        "classes": [str(c) for c in classes],
        "feature_columns": [str(c) for c in feature_columns],
        "use_dst_port": bool(use_dst_port),
        "cap_ps": bool(cap_ps),
    }
    torch.save(payload, path)


def load_artifact(path: str) -> Artifact:
    """Carga un artefacto y comprueba que encaja con el extractor actual.

    Acepta `format_version` 1 (anterior, sin tope de paquetes: `cap_ps=False`)
    y 2. Lanza `ValueError` si la versión o la arquitectura son desconocidas, si
    las clases no son `config.CLASSES` o si las columnas guardadas no son
    exactamente `config.feature_columns(use_dst_port)` (contenido y orden).
    """
    payload = torch.load(path, weights_only=True)
    version = payload.get("format_version")
    if version not in SUPPORTED_FORMAT_VERSIONS:
        raise ValueError(f"versión de artefacto no soportada: {payload.get('format_version')}")
    arch = payload["arch"]
    if arch not in ARCHS:
        raise ValueError(f"arquitectura desconocida: {arch!r} (conocidas: {sorted(ARCHS)})")
    classes = list(payload["classes"])
    if classes != config.CLASSES:
        raise ValueError(f"clases del artefacto {classes} != config.CLASSES {config.CLASSES}")
    use_dst_port = bool(payload["use_dst_port"])
    cols = list(payload["feature_columns"])
    expected = config.feature_columns(use_dst_port=use_dst_port)
    if cols != expected:
        diff = sorted(set(cols) ^ set(expected))
        detail = f"difieren: {diff}" if diff else "mismo contenido pero distinto orden"
        raise ValueError(f"columnas de features del artefacto no coinciden con el extractor ({detail})")
    kwargs = dict(payload["model_kwargs"])
    if kwargs.get("n_features") != len(cols) or kwargs.get("n_classes") != len(classes):
        raise ValueError("model_kwargs no concuerda con columnas/clases del artefacto")

    model = ARCHS[arch](**kwargs)
    model.load_state_dict(payload["state_dict"])
    model.eval()
    return Artifact(
        model=model,
        scaler_mean=payload["scaler_mean"].numpy(),
        scaler_std=payload["scaler_std"].numpy(),
        classes=classes,
        feature_columns=cols,
        use_dst_port=use_dst_port,
        arch=arch,
        cap_ps=bool(payload["cap_ps"]) if version >= 2 else False,
    )
