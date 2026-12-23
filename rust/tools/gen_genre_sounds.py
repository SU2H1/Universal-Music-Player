#!/usr/bin/env python3
"""Makes assets/genremap/heard.tsv, the genres `genreplace.rs` knows the sound of.

    cargo run --release -p realhires-core --example mood_features < songs.tsv > features.tsv
    python3 rust/tools/gen_genre_sounds.py genres.tsv features.tsv assets/

A developer's tool (needs NumPy), not part of the build.  songs.tsv lists songs of the Free
Music Archive (id, path, seconds, separated by tabs); genres.tsv has the same ids, each with
its artist and its genres (separated by "|").  The songs were those of
https://huggingface.co/datasets/benjamin-paine/free-music-archive-commercial-16khz-full
(licences that allow every use), their genres from
https://huggingface.co/datasets/seungheondoh/enrich-fma-large, matched by artist and title.

A genre counts under its exact name on the map, or under `SAME` where the Archive only spells
it differently, when at least five artists made songs of it.  It then prints how well the
places work: every genre in turn is placed as if the map did not have it, from songs by
artists that none of the references was learned from.
"""
import sys
from collections import defaultdict

import numpy as np

HEARD = 1024
SOUND = 32
ARTISTS = 5
# as in genreplace.rs
KERNEL, LOOSE, LOOSE_SONGS = 1.0, 0.1, 10.0

SAME = {
    "hip-hop": "hip hop",
    "hip-hop beats": "instrumental hip hop",
    "indie-rock": "indie rock",
    "trip-hop": "trip hop",
    "drum & bass": "drum and bass",
    "death-metal": "death metal",
    "black-metal": "black metal",
    "free-jazz": "free jazz",
    "noise-rock": "noise rock",
    "psych-rock": "psychedelic rock",
    "freak-folk": "freak folk",
    "space-rock": "space rock",
    "power-pop": "power pop",
    "synth pop": "synthpop",
    "idm": "intelligent dance music",
    "electronic": "electronica",
    "garage": "garage rock",
    "soul-rnb": "r&b",
    "reggae - dub": "dub",
    "goth": "gothic rock",
    "big band/swing": "big band",
    "sludge": "sludge metal",
}


def unit(x):
    return x / np.linalg.norm(x, axis=-1, keepdims=True)


def kernel(a, b):
    return np.exp(-KERNEL * (1.0 - a @ b.T))


def placed(refs, sound):
    """Where the songs of average `sound` belong; refs: (sound, songs, place) each."""
    c, n, y = (np.array(v, float) for v in zip(*refs))
    k = kernel(c, c) + np.diag(LOOSE * (1.0 + LOOSE_SONGS / n))
    return y.mean(0) + kernel(sound, c) @ np.linalg.solve(k, y - y.mean(0))


def measure(genres, places, sound, artist):
    rng = np.random.default_rng(1)
    print("songs  middle of the map  placed   within 2,500  r left  r top   (pixels off, median and mean)")
    for songs in (1, 3, 10, 30):
        got, want, middle = [], [], []
        for name, all_of_it in genres.items():
            for _ in range(8):
                heard = rng.permutation(all_of_it)[:songs]
                by, its = set(artist[heard]), set(all_of_it)
                refs = []
                for other, of_other in genres.items():
                    rest = [s for s in of_other if other != name and s not in its and artist[s] not in by]
                    if len(set(artist[rest])) >= 3:
                        refs.append((unit(sound[rest].mean(0)), len(rest), places[other]))
                got.append(placed(refs, unit(sound[heard].mean(0))))
                want.append(places[name])
                middle.append(np.median([r[2] for r in refs], axis=0))
        got, want, middle = np.array(got), np.array(want), np.array(middle)
        off, dull = np.hypot(*(got - want).T), np.hypot(*(middle - want).T)
        r = [np.corrcoef(got[:, a], want[:, a])[0, 1] for a in (0, 1)]
        print(f"{songs:5}  {np.median(dull):7.0f} {dull.mean():7.0f}  {np.median(off):7.0f} {off.mean():7.0f}  {np.mean(off < 2500):7.0%}  {r[0]:6.2f} {r[1]:6.2f}")


def main(genres_tsv, features_tsv, assets):
    places = {}
    with open(f"{assets}/genremap/everynoise.tsv", encoding="utf-8") as f:
        for line in f:
            if not line.startswith("#"):
                name, left, top, _ = line.rstrip("\n").split("\t")
                places[name] = (int(left), int(top))
    directions = np.fromfile(f"{assets}/moodnet/sound.bin", "<f4").reshape(SOUND, 1 + HEARD)
    ids, heard = [], []
    with open(features_tsv, encoding="utf-8") as f:
        for line in f:
            song, _, *numbers = line.rstrip("\n").split("\t")
            ids.append(song)
            heard.append(np.array(numbers[:HEARD], float))
    sound = np.round(unit(directions[:, 0] + np.array(heard) @ directions[:, 1:].T) * 127.0)
    about = {}
    with open(genres_tsv, encoding="utf-8") as f:
        for line in f:
            song, by, names = line.rstrip("\n").split("\t")
            about[song] = (by, {SAME.get(n, n) for n in names.split("|")})
    artist = np.array([about[s][0] for s in ids])
    genres = defaultdict(list)
    for i, s in enumerate(ids):
        for name in about[s][1] & places.keys():
            genres[name].append(i)
    genres = {n: s for n, s in sorted(genres.items()) if len(set(artist[s])) >= ARTISTS}
    used = {i for s in genres.values() for i in s}
    print(f"{len(genres)} genres, {len(used)} songs by {len(set(artist[list(used)]))} artists")
    measure(genres, places, sound, artist)
    with open(f"{assets}/genremap/heard.tsv", "w", encoding="utf-8", newline="\n") as f:
        f.write("# How genres of the map sound, from songs of the Free Music Archive; see README.md next to this file.\n# name\tsongs\tsound\n")
        for name, songs in genres.items():
            numbers = np.round(unit(sound[songs].mean(0)) * 127.0).astype(np.int8)
            f.write(f"{name}\t{len(songs)}\t{numbers.tobytes().hex()}\n")


if __name__ == "__main__":
    main(*sys.argv[1:])
