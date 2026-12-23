# The mood analysis's network

`yamnet.bin` holds the weights of [YAMNet](https://github.com/tensorflow/models/tree/master/research/audioset/yamnet), a small sound classifier by Google (Copyright Google LLC, Apache License 2.0, [`LICENSE-YAMNet.txt`](LICENSE-YAMNet.txt)), trained on [AudioSet](https://research.google.com/audioset/). They were changed: `rust/tools/gen_moodnet.py` folds the batch normalisation into the convolutions, leaves out the last layer (the names of the 521 sounds) and stores each weight as one byte. `rust/crates/core/src/moodnet.rs` runs the network and is the app's own code.

`feeling.bin` holds the linear model that turns what the network hears (1,024 numbers), the loudness, the brightness, the tempo and the key into how pleasant and how lively a song sounds. `rust/tools/train_moods.py` made it from the [Song Describer Dataset](https://zenodo.org/records/10072001) (Manco, Weck, Doh and others, 2023): what people wrote about songs of Jamendo, under [CC BY-SA 4.0](https://creativecommons.org/licenses/by-sa/4.0/), and so is `feeling.bin`. The words in 484 of its songs' captions ("cheerful", "gloomy", "calm", "aggressive") were scored by the table in the script. No song and no caption is in the app.

`sound.bin` (made by the same script, under the same licence) turns the 1,024 numbers into 32 that say how a song sounds: the directions in which the dataset's 705 songs differ most. Songs that sound alike get numbers that point the same way. For words people used for songs (dreamy, epic, party and nine more), the songs nearest to three to twelve examples by other artists were named so 2.3 to 3.1 times as often as by chance, against 1.3 to 1.5 times with the tempo, loudness, key and brightness alone. The analysis keeps the 32 numbers with each song's result, and the user's own moods (2.44) are filled with them.

Measured on 2026-12-22 on songs the model never learned from, against the rule used before (the key's mode, the loudness and the tempo of 90 seconds). "Right" is the share of songs whose mood is the one listeners gave them; "per mood" is the average of the four moods' own shares, which a guess of always the same mood cannot raise above 25 %; "opposite" is the share of songs put into the mood that is wrong in both ways (Happy for Sad, Chill for Intense). A song is clear when listeners placed it well away from both middles.

| Songs | | Right | Per mood | Opposite |
| --- | --- | --- | --- | --- |
| DEAM, 1,802 songs (many genres) | before | 30.4 % | 30.5 % | 20.5 % |
| | now | 46.1 % | 43.4 % | 13.2 % |
| DEAM, its 582 clear songs | before | 30.9 % | 30.7 % | 17.0 % |
| | now | 58.4 % | 54.1 % | 6.2 % |
| PMEmo, 767 songs (pop) | before | 42.2 % | 32.1 % | 12.0 % |
| | now | 54.1 % | 43.1 % | 8.5 % |
| PMEmo, its 410 clear songs | before | 49.0 % | 42.3 % | 9.3 % |
| | now | 63.7 % | 55.7 % | 4.1 % |

People do not agree on a song's mood either: two people's captions of the same Song Describer song gave the same mood for 43 % of 68 songs. The weak spot is Sad: of the sad songs, 30 % (DEAM) and 18 % (PMEmo) are found, before 28 % and 6 %; DEAM's others are mostly called Chill (calm, but not heard as gloomy), PMEmo's Happy or Intense. 64 % of PMEmo's songs are Happy, so a program that always says Happy would be "right" more often there than this one, and never find another mood, which is what "per mood" shows.

[DEAM](https://cvml.unige.ch/databases/DEAM/) (CC BY-NC) and [PMEmo](https://github.com/HuiZhangDB/PMEmo) (for research) were used only to measure, because their terms do not fit a program under the GPL; nothing in the app was learned from them. The genre as a further clue made the guesses slightly worse once the network had heard the song, and was left out.
