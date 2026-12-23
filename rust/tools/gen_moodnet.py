#!/usr/bin/env python3
"""Makes assets/moodnet/yamnet.bin from Google's YAMNet weights (Apache-2.0).

    python3 rust/tools/gen_moodnet.py yamnet.h5 assets/moodnet/yamnet.bin

yamnet.h5 is https://storage.googleapis.com/audioset/yamnet.h5 (needs h5py and NumPy; a
developer's tool, not part of the build).  The file holds the 27 convolutions of the network in
their order, each batch normalisation folded into the convolution before it; the last layer
(the 521 sound classes) is left out, because the moods use the 1,024 numbers before it.  Per
convolution: a scale and a bias per output channel (little-endian f32), then the weights as
signed bytes in the order `moodnet.rs` reads them.
"""
import struct
import sys

import h5py
import numpy as np

EPSILON = 1e-4


def layers(path):
    """(kind, weights with the output channel last, bias) of every convolution."""
    f = h5py.File(path, "r")

    def get(layer, conv, what):
        name = f"{layer}/{conv}" if conv else layer
        if what in ("kernel", "depthwise_kernel"):
            return f[f"{name}/{name}/{what}:0"][()]
        return f[f"{name}/bn/{name}/bn/{what}:0"][()]

    def folded(w, layer, conv):
        g = 1.0 / np.sqrt(get(layer, conv, "moving_variance") + EPSILON)
        return w * g, get(layer, conv, "beta") - get(layer, conv, "moving_mean") * g

    out = [("conv", *folded(get("layer1", "conv", "kernel")[:, :, 0, :], "layer1", "conv"))]
    for i in range(2, 15):
        name = f"layer{i}"
        out.append(("depthwise", *folded(get(name, "depthwise_conv", "depthwise_kernel")[:, :, :, 0], name, "depthwise_conv")))
        out.append(("pointwise", *folded(get(name, "pointwise_conv", "kernel")[0, 0], name, "pointwise_conv")))
    return out


def main(src, dst):
    with open(dst, "wb") as f:
        f.write(b"UMPMOOD1")
        for kind, w, bias in layers(src):
            flat = w.reshape(-1, w.shape[-1])
            scale = np.maximum(np.abs(flat).max(axis=0), 1e-12) / 127.0
            q = np.clip(np.round(flat / scale), -127, 127).astype(np.int8)
            f.write(struct.pack("<I", w.shape[-1]))
            f.write(scale.astype("<f4").tobytes())
            f.write(bias.astype("<f4").tobytes())
            f.write(q.tobytes())


if __name__ == "__main__":
    main(*sys.argv[1:3])
