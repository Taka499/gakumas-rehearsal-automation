"""Train the OCR network, evaluate it, and export ONNX + a model card.

    uv run python -m ocrmodel.train --data data --epochs 8

Writes into --run (default data/runs/<UTC timestamp>/):
    net.pt, scorerow.onnx, model_card.json, wrong_<group>.json, train.log
Copy scorerow.onnx to ../../resources/model/scorerow.onnx to ship it (Git LFS).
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
from .labels import encode, parse_overrides
from .net import OcrNet
from .samples import Sample, build_samples
from .split import PROJECT, split_hash

DEV = "cuda" if torch.cuda.is_available() else "cpu"


class Data:
    def __init__(self, root: Path):
        self.items = json.loads((root / "index.json").read_text(encoding="utf-8"))["items"]
        self.arr = {"row": np.load(root / "rows.npy", mmap_mode="r"),
                    "total": np.load(root / "totals.npy", mmap_mode="r")}

    def pixels(self, batch: list[Sample]) -> np.ndarray:
        """uint8 [B, H, W] for samples of a single kind (read in sorted order for locality)."""
        arr = self.arr[batch[0].kind]
        order = np.argsort([s.item * 3 + s.stage for s in batch])
        out = np.empty((len(batch),) + arr.shape[2:], np.uint8)
        for j in order:
            out[j] = arr[batch[j].item, batch[j].stage]
        return out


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
        for j in range(0, len(order) - (bs - 1 if shuffle else 0), bs):
            b = order[j:j + bs]
            if b:
                q.put((to_tensor(data.pixels(b), aug), [torch.tensor(encode(s.text)) for s in b], b))
        q.put(None)

    threading.Thread(target=work, daemon=True).start()
    while (x := q.get()) is not None:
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


def export_onnx(net, path: Path, data: Data, probe: dict[str, Sample]) -> float:
    """Export with dynamic H/W; return max |onnxruntime - torch| over one row and one total."""
    import onnxruntime as ort
    net = net.eval().cpu()
    h, w = torch.export.Dim("h", min=8, max=256), torch.export.Dim("w", min=16, max=4096)
    dummy = to_tensor(data.pixels([probe["row"]]), False)
    torch.onnx.export(net, (dummy,), str(path), input_names=["x"], output_names=["logits"],
                      dynamic_shapes={"x": {2: h, 3: w}}, dynamo=True, external_data=False)
    sess = ort.InferenceSession(str(path), providers=["CPUExecutionProvider"])
    diff = 0.0
    for s in probe.values():
        x = to_tensor(data.pixels([s]), False)
        with torch.no_grad():
            ref = net(x).numpy()
        got = sess.run(None, {"x": x.numpy()})[0]
        diff = max(diff, float(np.abs(ref - got).max()))
    return diff


def main():
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--data", type=Path, default=Path("data"))
    ap.add_argument("--split", type=Path, default=PROJECT / "split.json")
    ap.add_argument("--overrides", type=Path, default=PROJECT / "label_overrides.csv")
    ap.add_argument("--run", type=Path, default=None)
    ap.add_argument("--epochs", type=int, default=8)
    ap.add_argument("--bs", type=int, default=128)
    ap.add_argument("--lr", type=float, default=1e-3)
    ap.add_argument("--seed", type=int, default=0)
    a = ap.parse_args()
    run = a.run or a.data / "runs" / dt.datetime.now(dt.UTC).strftime("%Y%m%d_%H%M%S")
    run.mkdir(parents=True, exist_ok=True)
    logf = open(run / "train.log", "a", encoding="utf-8")

    def log(msg):
        print(msg, flush=True); logf.write(msg + "\n"); logf.flush()

    random.seed(a.seed); torch.manual_seed(a.seed)
    torch.backends.cudnn.benchmark = True
    data = Data(a.data)
    split = json.loads(a.split.read_text(encoding="utf-8"))
    overrides = parse_overrides(a.overrides.read_text(encoding="utf-8"))
    groups = build_samples(data.items, set(split["holdout"]), overrides)
    tr = {k: [s for s in groups["train"] if s.kind == k] for k in ("row", "total")}
    log(f"run {run} device {DEV}; split {split['hash']}; overrides {len(overrides)}; "
        + ", ".join(f"{g} {len(v)}" for g, v in groups.items()))

    net = OcrNet().to(DEV)
    log(f"params {sum(p.numel() for p in net.parameters())}")
    steps_per_epoch = len(tr["row"]) // a.bs
    opt = torch.optim.AdamW(net.parameters(), a.lr, weight_decay=1e-4)
    sch = torch.optim.lr_scheduler.OneCycleLR(opt, a.lr, total_steps=a.epochs * steps_per_epoch)
    ctc = nn.CTCLoss(zero_infinity=True)
    t0 = time.time()
    for ep in range(a.epochs):
        tot_iter = iter(batches(data, tr["total"], a.bs, True, True))
        run_loss = 0.0
        for step, (x, tg, _) in enumerate(batches(data, tr["row"], a.bs, True, True)):
            nxt = next(tot_iter, None)
            if nxt is None:
                tot_iter = iter(batches(data, tr["total"], a.bs, True, True)); nxt = next(tot_iter)
            loss = ctc_loss(net, ctc, x, tg) + ctc_loss(net, ctc, nxt[0], nxt[1])
            opt.zero_grad(set_to_none=True)
            loss.backward()
            nn.utils.clip_grad_norm_(net.parameters(), 5.0)
            opt.step(); sch.step()
            run_loss += loss.item()
        stats, _ = evaluate(net, data, groups["hold"])
        sm = summarize(stats)
        log(f"ep{ep} loss {run_loss / max(1, steps_per_epoch):.5f} hold row {sm['row']['acc']} "
            f"total {sm['total']['acc']} {sm['row']['by_tag']} {time.time() - t0:.0f}s")

    torch.save(net.state_dict(), run / "net.pt")
    card = {"created_utc": dt.datetime.now(dt.UTC).isoformat(timespec="seconds"),
            "git_commit": subprocess.run(["git", "rev-parse", "HEAD"], capture_output=True, text=True,
                                         cwd=PROJECT).stdout.strip(),
            "split_hash": split["hash"], "split_hash_check": split_hash(split["holdout"]),
            "overrides": len(overrides), "epochs": a.epochs, "lr": a.lr, "bs": a.bs, "seed": a.seed,
            "sessions": len({it["session"] for it in data.items}), "results": {}}
    for g in ("hold", "gold", "train"):
        stats, wrong = evaluate(net, data, groups[g])
        card["results"][g] = summarize(stats) | {"wrong": len(wrong)}
        (run / f"wrong_{g}.json").write_text(json.dumps(wrong, indent=0), encoding="utf-8")
        log(f"FINAL {g}: {json.dumps(card['results'][g])}")
    probe = {k: next(s for s in groups["hold"] if s.kind == k) for k in ("row", "total")}
    card["onnx_max_abs_diff"] = export_onnx(net, run / "scorerow.onnx", data, probe)
    (run / "model_card.json").write_text(json.dumps(card, indent=1), encoding="utf-8")
    log(f"exported {run / 'scorerow.onnx'} ({(run / 'scorerow.onnx').stat().st_size / 1e6:.1f} MB), "
        f"onnx vs torch max |diff| {card['onnx_max_abs_diff']:.2e}")


if __name__ == "__main__":
    main()
