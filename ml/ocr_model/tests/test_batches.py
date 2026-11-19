import threading

import pytest

from ocrmodel.samples import Sample
from ocrmodel.train import batches


class BrokenData:
    def pixels(self, batch):
        raise SystemExit("rows.npy has shape (1, 3, 28, 721), expected ...")


def test_loader_failure_reaches_the_consumer_instead_of_hanging():
    # Codex review: an error raised in the prefetch thread used to leave the consumer blocked on q.get().
    result = {}

    def consume():
        try:
            list(batches(BrokenData(), [Sample(0, 0, "row", "1 2 3", "ok")] * 4, 2, False, False))
        except SystemExit as e:
            result["raised"] = str(e)

    t = threading.Thread(target=consume, daemon=True)
    t.start()
    t.join(timeout=10)
    assert not t.is_alive(), "consumer hung"
    assert "expected" in result.get("raised", "")
