# The genre map

`everynoise.tsv` is the genre map of [Every Noise at Once](https://everynoise.com/) by Glenn McDonald: the 6,291 genres of the page [engenremap.html](https://everynoise.com/engenremap.html) as it stood when the owner of this project saved it on 2026-12-08. The site states no licence; the owner decided to bundle the map, and the app credits it on its Song Map page, in its About box, the READMEs and the release notes.

How it was made: each genre's element on the page (`<div class="genre" style="color: …; top: …px; left: …px; …">name`) gave a line `name, left, top, colour` (tab-separated, the name with its HTML entities decoded, the colour in lower case), and the lines were sorted by name. Nothing was added, removed or moved.

Each genre's place is in the page's pixels (1,500 wide and about 22,650 tall): further up the map is more mechanical and electric, further down more organic, the left denser and more atmospheric and the right spikier and bouncier. A song's genre is placed only when its name is exactly one of these names (letter case and the spaces around "/" and "&" ignored), or one the user renamed, added or included on the Song Map (`rust/crates/core/src/genremap.rs`). New For You, the Moods pages, the shuffle option Nearby genres and the Song Map use it.
