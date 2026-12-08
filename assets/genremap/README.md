# The genre map of For You

`everynoise.tsv` is the genre map of [Every Noise at Once](https://everynoise.com/) by Glenn McDonald: the 6,291 genres of the page [engenremap.html](https://everynoise.com/engenremap.html) as it stood when the owner of this project saved it on 2026-12-08. The site states no licence; the owner decided to bundle the map, and the app credits it in its About box, the READMEs and the release notes.

How it was made: each genre's element on the page (`<div class="genre" style="color: …; top: …px; left: …px; …">name`) gave a line `name, left, top, colour` (tab-separated, the name with its HTML entities decoded, the colour in lower case), and the lines were sorted by name. Nothing was added, removed or moved.

Each genre's place is in the page's pixels (1,500 wide and about 22,650 tall): further up the map is more mechanical and electric, further down more organic, the left denser and more atmospheric and the right spikier and bouncier. The player places a song's genre tag by the words it shares with these names (`rust/crates/core/src/genremap.rs`).
