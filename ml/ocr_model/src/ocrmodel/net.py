"""The OCR network: fully convolutional CRNN for CTC.

Input  x      : float32 [B, 1, H, W], pixels / 255. H is 28 (score row) or 44 (total).
Output logits : float32 [B, NUM_CLASSES, W // 4]  (raw scores; softmax over dim 1).
Height is collapsed by a mean, so any H >= 8 works; width is free.
"""
import torch
import torch.nn as nn

from .labels import NUM_CLASSES


def _block(cin, cout, pool):
    layers = [nn.Conv2d(cin, cout, 3, padding=1, bias=False), nn.BatchNorm2d(cout), nn.ReLU(inplace=True)]
    if pool:
        layers.append(nn.MaxPool2d(pool))
    return layers


class OcrNet(nn.Module):
    def __init__(self):
        super().__init__()
        self.features = nn.Sequential(
            *_block(1, 32, (2, 2)), *_block(32, 64, (2, 2)), *_block(64, 128, None),
            *_block(128, 128, (2, 1)), *_block(128, 192, None), *_block(192, 192, None),
        )
        self.seq = nn.Sequential(
            nn.Conv1d(192, 192, 5, padding=2), nn.ReLU(inplace=True),
            nn.Conv1d(192, 192, 5, padding=2), nn.ReLU(inplace=True),
        )
        self.out = nn.Conv1d(192, NUM_CLASSES, 1)

    def forward(self, x: torch.Tensor) -> torch.Tensor:
        f = self.features(x).mean(dim=2)  # [B, C, W/4]
        return self.out(self.seq(f) + f)
