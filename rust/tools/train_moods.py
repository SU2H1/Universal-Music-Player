#!/usr/bin/env python3
"""Makes assets/moodnet/feeling.bin and sound.bin, the linear models of `moodnet::feeling()`
and `moodnet::sound()`.

    cargo run --release -p realhires-core --example mood_features < songs.tsv > features.tsv
    python3 rust/tools/train_moods.py song_describer.csv features.tsv assets/moodnet/

A developer's tool (needs NumPy), not part of the build.  song_describer.csv is the caption
file of the Song Describer Dataset (https://zenodo.org/records/10072001, CC BY-SA 4.0): what
people wrote about songs they listened to.  songs.tsv lists the dataset's songs (track id,
path, seconds, separated by tabs).  The words of `WORDS` in a song's captions say how pleasant
and how lively people found it; ridge regression then learns both from what the network hears.
It prints how often the four moods come out right for artists the model did not learn from.
sound.bin holds the directions in which what the network hears differs most between the songs
(principal components), which say in few numbers how alike two songs sound.
"""
import csv
import os
import re
import sys

import numpy as np

SIZE = 1024
MEASURED = 4
# the four measured numbers stand beside 1,024 heard ones: this much more weight
MEASURED_WEIGHT = 8**0.5
STRENGTHS = np.logspace(1, 5, 17)
# numbers of a song's sound
SOUND = 32

# (pleasant, lively), our own scores; None: the word says nothing about it
WORDS = {
    "happy": (1.0, 0.3),
    "happiness": (1.0, 0.3),
    "joyful": (1.0, 0.6),
    "joy": (1.0, 0.5),
    "cheerful": (1.0, 0.5),
    "uplifting": (0.8, 0.4),
    "upbeat": (0.7, 0.8),
    "fun": (0.8, 0.6),
    "playful": (0.7, 0.4),
    "positive": (0.8, 0.2),
    "optimistic": (0.8, 0.2),
    "hopeful": (0.6, 0.0),
    "lively": (0.7, 0.8),
    "danceable": (0.5, 0.7),
    "dance": (0.4, 0.7),
    "dancing": (0.5, 0.7),
    "groovy": (0.5, 0.4),
    "funky": (0.5, 0.5),
    "party": (0.6, 0.9),
    "summer": (0.7, 0.2),
    "sunny": (0.8, 0.2),
    "bright": (0.6, 0.3),
    "feelgood": (0.9, 0.3),
    "festive": (0.8, 0.6),
    "fast": (None, 0.7),
    "energetic": (0.2, 1.0),
    "energy": (0.2, 0.9),
    "exciting": (0.5, 0.9),
    "powerful": (0.0, 0.8),
    "driving": (None, 0.6),
    "intense": (-0.3, 0.9),
    "aggressive": (-0.7, 1.0),
    "angry": (-0.9, 1.0),
    "anger": (-0.9, 1.0),
    "heavy": (-0.4, 0.7),
    "metal": (-0.4, 0.9),
    "punk": (-0.1, 0.9),
    "distorted": (-0.3, 0.6),
    "dark": (-0.7, 0.1),
    "ominous": (-0.8, 0.2),
    "scary": (-0.9, 0.4),
    "eerie": (-0.8, 0.0),
    "tense": (-0.7, 0.5),
    "tension": (-0.6, 0.4),
    "suspenseful": (-0.6, 0.3),
    "haunting": (-0.6, -0.3),
    "gloomy": (-0.8, -0.5),
    "sad": (-1.0, -0.5),
    "sadness": (-1.0, -0.5),
    "melancholic": (-0.8, -0.6),
    "melancholy": (-0.8, -0.6),
    "melancholia": (-0.8, -0.6),
    "lonely": (-0.8, -0.6),
    "nostalgic": (-0.2, -0.4),
    "sentimental": (-0.2, -0.5),
    "emotional": (-0.3, -0.2),
    "moody": (-0.5, -0.3),
    "calm": (0.4, -0.9),
    "calming": (0.5, -0.9),
    "relaxing": (0.6, -0.9),
    "relaxed": (0.6, -0.8),
    "relax": (0.6, -0.9),
    "chill": (0.5, -0.7),
    "peaceful": (0.6, -1.0),
    "mellow": (0.2, -0.7),
    "soothing": (0.5, -0.9),
    "gentle": (0.4, -0.8),
    "soft": (0.1, -0.7),
    "dreamy": (0.2, -0.6),
    "slow": (None, -0.7),
    "romantic": (0.3, -0.4),
    "warm": (0.5, -0.4),
    "intimate": (0.1, -0.6),
    "ambient": (None, -0.7),
    "ballad": (-0.2, -0.5),
    "meditative": (0.3, -1.0),
    "epic": (0.0, 0.6),
    "dramatic": (-0.4, 0.4),
    "techno": (None, 0.7),
    "edm": (0.2, 0.8),
    "pleasant": (0.6, -0.3),
    "tranquil": (0.5, -1.0),
    "serene": (0.5, -1.0),
    "sorrowful": (-1.0, -0.5),
    "angsty": (-0.7, 0.5),
    "club": (0.3, 0.7),
}


def caption_words(text):
    text = text.lower().replace("feel good", "feelgood").replace("laid back", "relaxed")
    text = re.sub(r"\b(not|no|without|never) \w+", "", text)
    return set(re.findall("[a-z]+", text)) & WORDS.keys()


def labels(path):
    """{track id: (pleasant, lively)} and {track id: artist id}."""
    words, artist = {}, {}
    with open(path, encoding="utf-8", newline="") as f:
        for r in csv.DictReader(f):
            words.setdefault(r["track_id"], []).extend(WORDS[w] for w in caption_words(r["caption"]))
            artist[r["track_id"]] = r["artist_id"]
    out = {}
    for track, scores in words.items():
        pleasant = [p for p, _ in scores if p is not None]
        if pleasant:
            out[track] = (np.mean(pleasant), np.mean([a for _, a in scores]))
    return out, artist


def fit(x, y, strength):
    """(offset, weights) of ridge regression on the standardised features."""
    mean, scale = x.mean(0), x.std(0)
    scale[scale < 1e-9] = np.inf
    scale[SIZE:] /= MEASURED_WEIGHT
    z = (x - mean) / scale
    middle = y.mean(0)
    # (the dual form: fewer songs than features)
    w = z.T @ np.linalg.solve(z @ z.T + strength * np.eye(len(z)), y - middle)
    w /= scale[:, None]
    return middle - mean @ w, w


def guess(x, y, groups, strength, folds=5):
    """Each song guessed by a model that did not learn from its artist."""
    out = np.zeros_like(y)
    names = sorted(set(groups))
    fold = np.array([names.index(g) % folds for g in groups])
    for k in range(folds):
        b, w = fit(x[fold != k], y[fold != k], strength)
        out[fold == k] = b + x[fold == k] @ w
    return out


def directions(x):
    """An offset and a weight per number for each of the SOUND principal components."""
    mean, scale = x.mean(0), x.std(0)
    scale[scale < 1e-9] = np.inf
    v = np.linalg.svd((x - mean) / scale, full_matrices=False)[2][:SOUND]
    v *= np.sign(v[np.arange(SOUND), np.abs(v).argmax(1)])[:, None]
    w = v / scale
    return np.hstack([-(w @ mean)[:, None], w])


def main(captions, features, folder):
    said, artist = labels(captions)
    ids, x, heard = [], [], []
    with open(features, encoding="utf-8") as f:
        for line in f:
            p = line.rstrip("\n").split("\t")
            heard.append([float(v) for v in p[2 : 2 + SIZE]])
            if p[0] in said:
                ids.append(p[0])
                x.append([float(v) for v in p[2:]])
    x, y = np.array(x), np.array([said[i] for i in ids])
    assert x.shape[1] == SIZE + MEASURED, x.shape
    groups = [artist[i] for i in ids]
    errors = np.array([((guess(x, y, groups, s) - y) ** 2).mean(0) for s in STRENGTHS])
    models = []
    seen = np.zeros_like(y)
    for j in (0, 1):
        s = STRENGTHS[errors[:, j].argmin()]
        b, w = fit(x, y, s)
        models.append(np.concatenate([[b[j]], w[:, j]]))
        seen[:, j] = guess(x, y, groups, s)[:, j]
        print(f"{('pleasant', 'lively')[j]}: strength {s:.0f}, correlation {np.corrcoef(seen[:, j], y[:, j])[0, 1]:.2f}, "
              f"right side {((seen[:, j] >= 0) == (y[:, j] >= 0)).mean():.1%}")
    print(f"{len(ids)} songs, {len(set(groups))} artists: the mood is right for {((seen >= 0) == (y >= 0)).all(1).mean():.1%}")
    np.concatenate(models).astype("<f4").tofile(os.path.join(folder, "feeling.bin"))
    directions(np.array(heard)).astype("<f4").tofile(os.path.join(folder, "sound.bin"))


if __name__ == "__main__":
    main(*sys.argv[1:4])
