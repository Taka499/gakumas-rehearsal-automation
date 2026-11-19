"""Train one OCR network (score rows OR stage totals), evaluate it, export ONNX + a model card.

    uv run python -m ocrmodel.train --kind row   --data data --epochs 8
    uv run python -m ocrmodel.train --kind total --data data --epochs 8

One model per crop kind (decision D14 in docs/EXECPLAN_CUSTOM_OCR_MODEL.md): a
single network trained on both kinds keeps one set of BatchNorm running
statistics blended across two very different input distributions, and reads
rows badly at evaluation time even when its training loss is ~0.

Writes into --run (default data/runs/<kind>_<UTC timestamp>/):
    net.pt, <scorerow|stagetotal>.onnx, model_card.json, wrong_<group>.json, train.log
Copy the .onnx (and model_card.json, renamed <name>.card.json) to ../../resources/model/ to ship it (Git LFS).
"""
import argparse
import datetime as dt
import json
import queue
import random
import subprocess
import sys
import threading
import time
from collections import defaultdict
from pathlib import Path

import numpy as np
import torch
import torch.nn as nn

from .ctc import greedy_decode
from .geometry import ROW_H, ROW_W, TOT_H, TOT_W
from .labels import encode, parse_overrides
from .net import OcrNet
from .samples import Sample, build_samples
from .split import PROJECT, split_hash

DEV = "cuda" if torch.cuda.is_available() else "cpu"
ONNX_NAME = {"row": "scorerow.onnx", "total": "stagetotal.onnx"}
WARMUP_STEPS = 300


def lr_factor(step: int, total_steps: int, warmup: int = WARMUP_STEPS) -> float:
    """Linear warmup to 1.0 over `warmup` steps, then cosine decay to 0 at `total_steps`.

    A short warmup matters: the earlier one-cycle schedule started at lr/25 and
    spent ~2.4 epochs ramping, which kept CTC stuck emitting only blanks.
    """
    import math
    if step < warmup:
        return (step + 1) / warmup
    p = min(1.0, (step - warmup) / max(1, total_steps - warmup))
    return 0.5 * (1.0 + math.cos(math.pi * p))


class Data:
    """Crop arrays, each read fully into RAM on first use of its kind.

    Not memory-mapped: a mapped array's touched pages stay in the process
    working set, which grew to ~7 GB and tripped the host's memory guard. A
    one-kind training run now holds exactly one array (rows 2.6 GB, totals 1.6 GB).
    """
    FILES = {"row": "rows.npy", "total": "totals.npy"}

    def __init__(self, root: Path):
        self.root = root
        self.items = json.loads((root / "index.json").read_text(encoding="utf-8"))["items"]
        self._arr: dict[str, np.ndarray] = {}

    def array(self, kind: str) -> np.ndarray:
        if kind not in self._arr:
            arr = np.load(self.root / self.FILES[kind])
            want = (3, ROW_H, ROW_W) if kind == "row" else (3, TOT_H, TOT_W)
            if arr.shape[1:] != want or arr.shape[0] != len(self.items):
                raise SystemExit(f"{self.FILES[kind]} has shape {arr.shape}, expected (N={len(self.items)}, "
                                 f"{', '.join(map(str, want))}); re-run `python -m ocrmodel.prep`")
            self._arr[kind] = arr
        return self._arr[kind]

    def pixels(self, batch: list[Sample]) -> np.ndarray:
        """uint8 [B, H, W] for samples of a single kind."""
        arr = self.array(batch[0].kind)
        return arr[[s.item for s in batch], [s.stage for s in batch]]


def to_tensor(px: np.ndarray, aug: bool) -> torch.Tensor:
    t = torch.from_numpy(px).float().div_(255.0).unsqueeze(1)
    if aug:
        n = t.shape[0]
        t = t * torch.empty(n, 1, 1, 1).uniform_(0.8, 1.2) + torch.empty(n, 1, 1, 1).uniform_(-0.1, 0.1)
        t = torch.roll(t, (random.randint(-2, 2), random.randint(-6, 6)), (2, 3))
    return t


def batches(data: Data, samples: list[Sample], bs: int, aug: bool, shuffle: bool):
    """Background-thread prefetch of (tensor, targets, samples) batches."""
    order = list(samples)
    if shuffle:
        random.shuffle(order)
    q: queue.Queue = queue.Queue(maxsize=6)

    def work():
        try:
            for j in range(0, len(order) - (bs - 1 if shuffle else 0), bs):
                b = order[j:j + bs]
                if b:
                    q.put((to_tensor(data.pixels(b), aug), [torch.tensor(encode(s.text)) for s in b], b))
        except BaseException as e:  # hand the failure to the consumer instead of hanging it
            q.put(e)
            return
        q.put(None)

    threading.Thread(target=work, daemon=True).start()
    while (x := q.get()) is not None:
        if isinstance(x, BaseException):
            raise x
        yield x


def ctc_loss(net, ctc, x, tg):
    lp = net(x.to(DEV, non_blocking=True)).permute(2, 0, 1).log_softmax(2)  # T, B, K
    return ctc(lp, torch.cat(tg).to(DEV), torch.full((x.shape[0],), lp.shape[0], dtype=torch.long),
               torch.tensor([len(t) for t in tg]))


def evaluate(net, data: Data, samples: list[Sample]):
    """Per (kind, tag) exact-match counts and the list of misses."""
    net.eval()
    stats = defaultdict(lambda: [0, 0])
    wrong = []
    with torch.no_grad():
        for kind in ("row", "total"):
            for x, _, b in batches(data, [s for s in samples if s.kind == kind], 512, False, False):
                logits = net(x.to(DEV)).float().cpu().numpy()
                for s, lg in zip(b, logits):
                    pred, conf = greedy_decode(lg)
                    hit = pred == s.text
                    st = stats[(kind, s.tag)]
                    st[0] += hit; st[1] += 1
                    if not hit:
                        it = data.items[s.item]
                        wrong.append({"session": it["session"], "screenshot": it["screenshot"],
                                      "stage": s.stage + 1, "kind": kind, "tag": s.tag,
                                      "label": s.text, "pred": pred, "conf": round(conf, 4)})
    net.train()
    return dict(stats), wrong


def summarize(stats) -> dict:
    out = {}
    for kind in ("row", "total"):
        h = sum(v[0] for (k, _), v in stats.items() if k == kind)
        n = sum(v[1] for (k, _), v in stats.items() if k == kind)
        out[kind] = {"acc": round(h / n, 6) if n else None, "n": n,
                     "by_tag": {t: f"{v[0]}/{v[1]}" for (k, t), v in sorted(stats.items()) if k == kind}}
    return out


def export_onnx(net, path: Path, data: Data, probes: list[Sample]) -> float:
    """Export with dynamic H/W, verify against PyTorch, then move into place.

    Returns the max |onnxruntime - torch| seen; raises (leaving only
    `<name>.unverified`) if any check fails.
    """
    import onnxruntime as ort
    net = net.eval().cpu()
    h, w = torch.export.Dim("h", min=8, max=256), torch.export.Dim("w", min=16, max=4096)
    dummy = to_tensor(data.pixels([probes[0]]), False)
    tmp = path.with_name(path.name + ".unverified")
    torch.onnx.export(net, (dummy,), str(tmp), input_names=["x"], output_names=["logits"],
                      dynamic_shapes={"x": {2: h, 3: w}}, dynamo=True, external_data=False)
    sess = ort.InferenceSession(str(tmp), providers=["CPUExecutionProvider"])
    # Real crops plus width-trimmed copies, so the dynamic width axis is exercised too.
    inputs = [to_tensor(data.pixels([s]), False) for s in probes]
    inputs += [inputs[0][..., :w_] for w_ in (inputs[0].shape[-1] - 1, inputs[0].shape[-1] - 3, 64)]
    diff = 0.0
    for x in inputs:
        with torch.no_grad():
            ref = net(x).numpy()
        got = sess.run(None, {"x": x.numpy()})[0]
        check_parity(ref, got, x.shape[-1])
        diff = max(diff, float(np.abs(ref - got).max()))
    del sess
    tmp.replace(path)  # only a verified export ever carries the final name
    return diff


ONNX_TOLERANCE = 1e-3


def check_parity(ref: np.ndarray, got: np.ndarray, width: int, tol: float = ONNX_TOLERANCE) -> None:
    """Raise unless the ONNX output matches PyTorch's: same [1, K, width // 4] shape, finite, within tol."""
    if got.shape != ref.shape or got.shape[-1] != width // 4:
        raise RuntimeError(f"ONNX output shape {got.shape} vs torch {ref.shape} for width {width}")
    if not (np.isfinite(got).all() and np.isfinite(ref).all()):
        raise RuntimeError("non-finite logits in ONNX or torch output")
    d = float(np.abs(ref - got).max())
    if not d <= tol:
        raise RuntimeError(f"ONNX vs torch max |diff| {d:.3e} exceeds {tol:.0e}")


def main():
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--kind", choices=("row", "total"), required=True)
    ap.add_argument("--data", type=Path, default=Path("data"))
    ap.add_argument("--split", type=Path, default=PROJECT / "split.json")
    ap.add_argument("--overrides", type=Path, default=PROJECT / "label_overrides.csv")
    ap.add_argument("--run", type=Path, default=None)
    ap.add_argument("--epochs", type=int, default=8)
    ap.add_argument("--bs", type=int, default=128)
    ap.add_argument("--lr", type=float, default=1e-3)
    ap.add_argument("--seed", type=int, default=0)
    a = ap.parse_args()
    run = a.run or a.data / "runs" / f"{a.kind}_{dt.datetime.now(dt.UTC).strftime('%Y%m%d_%H%M%S')}"
    run.mkdir(parents=True, exist_ok=True)
    logf = open(run / "train.log", "a", encoding="utf-8")

    def log(msg):
        print(msg, flush=True); logf.write(msg + "\n"); logf.flush()

    random.seed(a.seed); torch.manual_seed(a.seed)
    torch.backends.cudnn.benchmark = True
    data = Data(a.data)
    split = json.loads(a.split.read_text(encoding="utf-8"))
    overrides = parse_overrides(a.overrides.read_text(encoding="utf-8"))
    groups = {g: [s for s in v if s.kind == a.kind]
              for g, v in build_samples(data.items, set(split["holdout"]), overrides).items()}
    log(f"run {run} kind {a.kind} device {DEV}; split {split['hash']}; overrides {len(overrides)}; "
        + ", ".join(f"{g} {len(v)}" for g, v in groups.items()))

    data.array(a.kind)  # load + shape-check up front, on the main thread
    net = OcrNet().to(DEV)
    log(f"params {sum(p.numel() for p in net.parameters())}")
    steps_per_epoch = len(groups["train"]) // a.bs
    total_steps = a.epochs * steps_per_epoch
    opt = torch.optim.AdamW(net.parameters(), a.lr, weight_decay=1e-4)
    sch = torch.optim.lr_scheduler.LambdaLR(opt, lambda k: lr_factor(k, total_steps))
    ctc = nn.CTCLoss(zero_infinity=True)
    t0 = time.time()
    for ep in range(a.epochs):
        run_loss = 0.0
        for x, tg, _ in batches(data, groups["train"], a.bs, True, True):
            loss = ctc_loss(net, ctc, x, tg)
            opt.zero_grad(set_to_none=True)
            loss.backward()
            opt.step(); sch.step()
            run_loss += loss.item()
        stats, _ = evaluate(net, data, groups["hold"])
        sm = summarize(stats)[a.kind]
        log(f"ep{ep} loss {run_loss / max(1, steps_per_epoch):.5f} hold {sm['acc']} {sm['by_tag']} "
            f"{time.time() - t0:.0f}s")

    torch.save(net.state_dict(), run / "net.pt")
    card = {"kind": a.kind, "created_utc": dt.datetime.now(dt.UTC).isoformat(timespec="seconds"),
            "git_commit": subprocess.run(["git", "rev-parse", "HEAD"], capture_output=True, text=True,
                                         cwd=PROJECT).stdout.strip(),
            "split_hash": split["hash"], "split_hash_check": split_hash(split["holdout"]),
            "overrides": len(overrides), "epochs": a.epochs, "lr": a.lr, "bs": a.bs, "seed": a.seed,
            "warmup_steps": WARMUP_STEPS, "sessions": len({it["session"] for it in data.items}),
            "results": {}}
    for g in ("hold", "gold", "train"):
        stats, wrong = evaluate(net, data, groups[g])
        card["results"][g] = summarize(stats)[a.kind] | {"wrong": len(wrong)}
        (run / f"wrong_{g}.json").write_text(json.dumps(wrong, indent=0), encoding="utf-8")
        log(f"FINAL {g}: {json.dumps(card['results'][g])}")
    onnx_path = run / ONNX_NAME[a.kind]
    card["onnx_max_abs_diff"] = export_onnx(net, onnx_path, data, groups["hold"][:4])
    (run / "model_card.json").write_text(json.dumps(card, indent=1), encoding="utf-8")
    log(f"exported {onnx_path} ({onnx_path.stat().st_size / 1e6:.1f} MB), "
        f"onnx vs torch max |diff| {card['onnx_max_abs_diff']:.2e}")


if __name__ == "__main__":
    main()
