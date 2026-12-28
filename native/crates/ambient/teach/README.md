# How `hearing.bin` was taught

Nothing here is needed to build or run the app. It says where the weights in `../src/hearing.bin` come
from, and how to make them again.

1. `collect.py 0 1` asks Apple's public search for up to five songs of each name in `artists.txt`, fetches their
   30-second previews, and keeps only how loud 48 bands are, once as the engine measures them and once as
   Apple Music's page does. [beat_this](https://github.com/CPJKU/beat_this), a much larger network that hears a
   whole song at once, writes down its beats and bars. The songs in `held-out.txt` are left out: they are for judging.
2. `nod.py` turns beats into nods: every second beat of a song that is counted faster than 142 beats a
   minute, or whose snare falls on every third of four, and the first of three in a fast 6/8.
3. `train.py 3100 net.pt 96 cpu` teaches the network, which only hears what has been played so far. The tempo,
   the volume and the colour of the sound are changed at random. `RANK` and `WORLD_SIZE` share the work.
4. Towards the end it learned the songs by heart. The shipped weights are 65% of those after 1,500 steps and
   35% of the last ones (`mix.py`), which was better on the held-out songs than either. `export.py` writes them down.

Python with `torch`, `beat_this` and `numpy`, and `ffmpeg`. 1,039 previews were used, on 2026-12-25.
