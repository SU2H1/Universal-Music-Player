"""Dither (2.5): turning float samples into the integers a sound device takes.

Whenever the player itself converts to integers (an integer output format, or
bit-perfect playback while something changes the samples), the setting ``dither``
decides how: "Off" rounds each sample to the nearest integer, "TPDF" adds
triangular noise of ±1 LSB before rounding, and "Noise shaping" does the same
inside a second-order error feedback, which moves the rounding noise out of the
range the ear hears best and up towards the highest frequencies.

Both players must give the same integers for the same samples and seed
(``rust/crates/core/src/dither.rs``, vectors ``python_dither.json``), so nothing
here is left to floating-point rounding:

* A sample becomes a fixed-point number with `FRAC_BITS` (16) bits below the
  LSB of the output format: ``v = rint(clamp(x, -2, 2) * 2^(bits - 1 + 16))``,
  which is exact in 64-bit float (a NaN counts as 0).
* The noise comes from SplitMix64, a counter-based generator: its n-th number is
  ``mix(seed + n * GAMMA)``, of which the top 16 bits are used.  A sample takes
  two of them, in the order of the samples (frame by frame, channel by channel):
  ``d = u1 + u2 - 2^16``, between -1 and +1 LSB, triangular.
* TPDF: ``q = floor((v + d + 2^15) / 2^16)``, clamped to the format.
* Noise shaping, per channel: ``u = v - 2 * e1 + e2``, ``q = floor((u + d + 2^15)
  / 2^16)``, ``e = q * 2^16 - u`` (the error of this sample, the dither included;
  it becomes e1, and e1 becomes e2), so the output is the input plus the error
  filtered by (1 - z^-1)^2.  Clamping happens after that and is not fed back.

`Dither.quantise()` does this for whole blocks with NumPy.  The feedback loop is
not run sample by sample: summing ``q = v + e - 2 e1 + e2`` twice shows that the
running double sum of the outputs is the rounded double sum of the inputs, so
the block is two cumulative sums, one rounding and a second difference, in
64-bit integers that are allowed to wrap (the differences are small, so they
come out right).  `quantise_scalar()` is the loop as written above, which the
tests and the vectors compare it with.
"""

from __future__ import annotations

from typing import List, Sequence

import numpy as np

OFF, TPDF, SHAPED = "Off", "TPDF", "Noise shaping"
MODES = (OFF, TPDF, SHAPED)          # the choices of the setting `dither`
DEFAULT = TPDF

FRAC_BITS = 16                       # fixed-point bits below the output's LSB
ONE = 1 << FRAC_BITS
HALF = ONE >> 1
GAMMA = 0x9E3779B97F4A7C15           # SplitMix64
MIX1 = 0xBF58476D1CE4E5B9
MIX2 = 0x94D049BB133111EB
M64 = (1 << 64) - 1
_WRAP_BITS = 64 - FRAC_BITS          # the bits a wrapped quotient still holds
_WRAP_MASK = (1 << _WRAP_BITS) - 1
_WRAP_SIGN = 1 << (_WRAP_BITS - 1)


def clean_mode(mode: str) -> str:
    """A value of the setting, or the default when it is not one."""
    return mode if mode in MODES else DEFAULT


def splitmix(n: int, seed: int) -> int:
    """The n-th number (n = 1, 2, …) of the generator seeded with `seed`."""
    z = (seed + n * GAMMA) & M64
    z = ((z ^ (z >> 30)) * MIX1) & M64
    z = ((z ^ (z >> 27)) * MIX2) & M64
    return z ^ (z >> 31)


def fixed(x: float, bits: int) -> int:
    """A float sample as a fixed-point number of the `bits`-bit format (see the top)."""
    x = float(x)
    if x != x:
        return 0
    x = max(-2.0, min(2.0, x))
    v = x * float(1 << (bits - 1 + FRAC_BITS))
    r = float(np.rint(v))            # halves to even, as Rust's round_ties_even()
    return int(r)


def quantise_scalar(samples: Sequence[float], bits: int, mode: str, seed: int, channels: int = 2,
                    state: Sequence[int] = ()) -> List[int]:
    """Interleaved samples as the integers of a `bits`-bit format with `mode` (TPDF or
    SHAPED), the plain way: one sample after the other.  `state`: the generator's count
    and each channel's e1 and e2 to go on from (as `Dither.state()` gives them)."""
    top = 1 << (bits - 1)
    count = int(state[0]) if state else 0
    e1 = [int(state[1 + 2 * c]) if state else 0 for c in range(channels)]
    e2 = [int(state[2 + 2 * c]) if state else 0 for c in range(channels)]
    out = []
    for i, x in enumerate(samples):
        c = i % channels
        u1 = splitmix(count + 1, seed) >> (64 - FRAC_BITS)
        u2 = splitmix(count + 2, seed) >> (64 - FRAC_BITS)
        count += 2
        d = u1 + u2 - ONE
        v = fixed(x, bits)
        if mode == SHAPED:
            u = v - 2 * e1[c] + e2[c]
            q = (u + d + HALF) >> FRAC_BITS
            e2[c], e1[c] = e1[c], q * ONE - u
        else:
            q = (v + d + HALF) >> FRAC_BITS
        out.append(max(-top, min(top - 1, q)))
    return out


class Dither:
    """The dither of one output stream: the generator's place and, for noise shaping,
    the last two errors of each channel."""

    def __init__(self, seed: int = 0, channels: int = 2):
        self.seed = int(seed) & M64
        self.channels = channels
        self.count = 0
        self.e1 = np.zeros(channels, np.int64)
        self.e2 = np.zeros(channels, np.int64)

    def reset(self, seed: int = None) -> None:  # type: ignore[assignment]
        if seed is not None:
            self.seed = int(seed) & M64
        self.count = 0
        self.e1[:] = 0
        self.e2[:] = 0

    def state(self) -> List[int]:
        """[count, e1 and e2 of channel 0, of channel 1, …] (for `quantise_scalar()`)."""
        out = [self.count]
        for c in range(self.channels):
            out += [int(self.e1[c]), int(self.e2[c])]
        return out

    def _noise(self, frames: int) -> np.ndarray:
        """The TPDF dither of `frames` frames in fixed point (int64, shape (frames, channels))."""
        n = 2 * frames * self.channels
        with np.errstate(over="ignore"):
            idx = np.arange(self.count + 1, self.count + n + 1, dtype=np.uint64)
            z = idx * np.uint64(GAMMA) + np.uint64(self.seed)
            z = (z ^ (z >> np.uint64(30))) * np.uint64(MIX1)
            z = (z ^ (z >> np.uint64(27))) * np.uint64(MIX2)
            z = (z ^ (z >> np.uint64(31))) >> np.uint64(64 - FRAC_BITS)
        self.count += n
        u = z.astype(np.int64).reshape(frames, self.channels, 2)
        return u[:, :, 0] + u[:, :, 1] - ONE

    def quantise(self, block: np.ndarray, bits: int, mode: str = TPDF) -> np.ndarray:
        """Float frames (shape (frames, channels)) as int32 integers of a `bits`-bit format,
        dithered with `mode` (TPDF or SHAPED)."""
        frames = len(block)
        if not frames:
            return np.zeros((0, self.channels), np.int32)
        top = 1 << (bits - 1)
        x = np.nan_to_num(np.asarray(block, np.float64), nan=0.0, posinf=2.0, neginf=-2.0)
        v = np.rint(np.clip(x, -2.0, 2.0) * float(1 << (bits - 1 + FRAC_BITS))).astype(np.int64)
        d = self._noise(frames)
        if mode != SHAPED:
            q = (v + d + HALF) >> FRAC_BITS
            return np.clip(q, -top, top - 1).astype(np.int32)
        with np.errstate(over="ignore"):
            f = np.uint64(FRAC_BITS)
            k = np.arange(1, frames + 1, dtype=np.int64)[:, None]
            h = (self.e1 + (self.e1 - self.e2) * k).astype(np.uint64)       # what the errors before add
            t = np.cumsum(np.cumsum(v.astype(np.uint64), axis=0, dtype=np.uint64), axis=0, dtype=np.uint64) - h
            qq = (t + d.astype(np.uint64) + np.uint64(HALF)) >> f           # the outputs summed twice (wrapped)
            q = qq.copy()
            q[1:] -= qq[:-1] << np.uint64(1)
            q[2:] += qq[:-2]
            q &= np.uint64(_WRAP_MASK)
            q = (q ^ np.uint64(_WRAP_SIGN)).astype(np.int64) - _WRAP_SIGN
            e = ((qq << f) - t).astype(np.int64)
        if frames >= 2:
            self.e2 = e[-2].copy()
        else:
            self.e2 = self.e1.copy()
        self.e1 = e[-1].copy()
        return np.clip(q, -top, top - 1).astype(np.int32)


def round_samples(block: np.ndarray, bits: int) -> np.ndarray:
    """Float frames as integers without dither: round(x * 2^(bits - 1)), halves to even,
    clamped (`bitperfect.int_sample()`), so a file's own integers come back unchanged."""
    top = float(1 << (bits - 1))
    v = np.clip(np.asarray(block, np.float64) * top, -top, top - 1.0)
    return np.rint(np.nan_to_num(v, nan=0.0)).astype(np.int32)


__all__ = ["OFF", "TPDF", "SHAPED", "MODES", "DEFAULT", "FRAC_BITS", "Dither", "quantise_scalar", "splitmix",
           "fixed", "round_samples", "clean_mode"]
