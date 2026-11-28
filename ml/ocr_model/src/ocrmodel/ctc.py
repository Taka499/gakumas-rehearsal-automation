"""Greedy CTC decoding (mirrored in Rust by src/ocr/model.rs). Pure numpy."""
import numpy as np

from .labels import ALPHABET


def greedy_decode(logits: np.ndarray) -> tuple[str, float]:
    """logits [K, T] -> (text, min per-emitted-character probability; 0.0 if empty).

    Take the argmax class per time step, merge consecutive repeats, drop blanks (0).
    """
    z = logits - logits.max(axis=0, keepdims=True)
    p = np.exp(z)
    p /= p.sum(axis=0, keepdims=True)
    idx = p.argmax(axis=0)
    chars, confs, prev = [], [], 0
    for t, k in enumerate(idx):
        k = int(k)
        if k != prev and k != 0:
            chars.append(ALPHABET[k - 1])
            confs.append(float(p[k, t]))
        prev = k
    return "".join(chars), (min(confs) if confs else 0.0)
