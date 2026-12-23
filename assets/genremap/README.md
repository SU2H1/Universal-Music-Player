# The genre map

`everynoise.tsv` is the genre map of [Every Noise at Once](https://everynoise.com/) by Glenn McDonald: the 6,291 genres of the page [engenremap.html](https://everynoise.com/engenremap.html) as it stood when the owner of this project saved it on 2026-12-08. The site states no licence; the owner decided to bundle the map, and the app credits it on its Song Map page, in its About box, the READMEs and the release notes.

How it was made: each genre's element on the page (`<div class="genre" style="color: …; top: …px; left: …px; …">name`) gave a line `name, left, top, colour` (tab-separated, the name with its HTML entities decoded, the colour in lower case), and the lines were sorted by name. Nothing was added, removed or moved.

Each genre's place is in the page's pixels (1,500 wide and about 22,650 tall): further up the map is more mechanical and electric, further down more organic, the left denser and more atmospheric and the right spikier and bouncier. A song's genre is placed only when its name is exactly one of these names (letter case and the spaces around "/" and "&" ignored), or one the user renamed, added or included on the Song Map (`rust/crates/core/src/genremap.rs`). New For You, the Moods pages, the shuffle option Nearby genres and the Song Map use it.

## How genres sound

`heard.tsv` says how 55 genres of the map sound: a name of the map, how many songs were heard, and the average of their sounds, the 32 numbers of `moodnet::sound()` (`assets/moodnet/README.md`), as two hexadecimal digits each. With it, and with the library's own genres on the map, `rust/crates/core/src/genreplace.rs` finds a place on the Song Map for a library genre that the map does not have.

`rust/tools/gen_genre_sounds.py` made it from 1,482 songs by 561 artists of the [Free Music Archive](https://freemusicarchive.org), taken from [FMA: A Dataset for Music Analysis](https://github.com/mdeff/fma) (Defferrard, Benzi, Vandergheynst and Bresson, 2017): songs whose licences allow every use (CC BY, CC0 and the like), with the dataset's genres (CC BY 4.0). No song is in the app. Like `sound.bin`, which it was made with, the file is under [CC BY-SA 4.0](https://creativecommons.org/licenses/by-sa/4.0/).

Measured on 2026-12-23: each of the 55 genres was placed as if the map did not have it, from songs by artists that the other genres were not learned from. The table gives how far the place was from the real one in the map's pixels, against always choosing the middle (median) place of the known genres.

| Songs heard | Middle place, half within | Placed, half within | Placed, on average | Within 2,500 pixels | Correlation left to right | Correlation top to bottom |
| --- | --- | --- | --- | --- | --- | --- |
| 1 | 4,803 | 3,236 | 3,992 | 42 % | 0.35 | 0.45 |
| 3 | 4,803 | 2,939 | 3,471 | 41 % | 0.52 | 0.62 |
| 10 | 4,803 | 2,537 | 3,132 | 49 % | 0.63 | 0.69 |
| 30 | 4,803 | 2,097 | 2,840 | 56 % | 0.69 | 0.74 |

So the right part of the map is found more often than not, the exact spot is not: the mixes and shuffle, which look 500 pixels around a genre, do not use these places. A library with many genres on the map should do better than this test, since its own songs are compared too, but that was not measured. Genres the Archive has little of (Japanese pop, music of most countries) have no reference in the file.
