# Comic viewers compared

Measured on 2026-12-23. Times are in seconds.

| Book | Viewer | Open | Next page | 40 presses | Last page | Peak MB |
|:--|:--|--:|--:|--:|--:|--:|
| CBZ | Rosier | 0.10 | 0.03 | 0.02 | 0.04 | 152 |
| CBZ | YACReader | 0.24 | 0.03 | 0.02 | 0.03 | 445 |
| CBZ | MComix | 0.35 | 0.02 | 0.01 | 0.05 | 127 |
| CBZ | OpenComic | 0.93 | 0.01 | 0.03 | 0.07 | 710 |
| CBR | Rosier | 0.12 | 0.02 | 0.02 | 0.05 | 141 |
| CBR | YACReader | 0.23 | 0.03 | 0.02 | 0.03 | 445 |
| CBR | MComix | 0.35 | 0.01 | 0.01 | 0.05 | 125 |
| CBR | OpenComic | 0.93 | 0.01 | 0.02 | 0.07 | 711 |
| CB7 | Rosier | 0.12 | 0.02 | 0.01 | 0.04 | 321 |
| CB7 | YACReader | 0.23 | 0.03 | 0.02 | 0.03 | 440 |
| CB7 | MComix | 0.39 | 0.01 | 0.01 | 0.07 | 268 |
| CB7 | OpenComic | 1.00 | 0.02 | 7.20 | – | 715 |
| PDF | Rosier | 0.12 | 0.02 | 0.07 | 0.04 | 263 |
| PDF | YACReader | 0.30 | 0.03 | 0.02 | 8.02 | 668 |
| PDF | MComix | 0.72 | 0.01 | 0.83 | 0.72 | 154 |
| PDF | OpenComic | 1.20 | 0.02 | 0.25 | 0.20 | 1630 |

- Open is from launch until the first page shows.
- 40 presses is the wait after 40 quick presses of the next-page key.
- Last page is the jump to page 200.
- – means it never got there. The presses had 10 seconds, the rest 30.

A page turn took 0.03 seconds or less in every viewer, which is about as fine as this can measure. OpenComic was the exception on the CB7, where one early page took 5 seconds.

## How it was measured

| | |
|:--|:--|
| Machine | AMD Ryzen AI Max+ 395, Ubuntu 26.04 |
| Screen | 1920 × 1080, window maximized |
| Versions | YACReader 10.6.0, MComix 3.2.0, OpenComic 2.0.1, rosier 0.18.0 |
| Runs | 10 for Open, 3 for the rest, medians |
| Book | 200 pages of 1600 × 2300, 106 to 185 MB |
| CB7 | One solid block, as 7-Zip makes by default |
| View | One page, fitted to the window |
| Start | New settings and empty caches each time |
| Disk | The book was already in the disk cache |

Page-turn animation and update checks were off. How far each viewer reads ahead was left as it comes.

YACReader was built from source with libarchive and Poppler. MComix used unrar 7.2.4 for the CBR.

## Run it yourself

```sh
export BENCH_DIR=/path/with/space
python3 scripts/bench/books.py
python3 scripts/bench/readers.py "$BENCH_DIR/readers.json" 10 rosier=target/release/rosier "mcomix=mcomix"
python3 scripts/bench/readers_chart.py docs/images
```

The viewers and their settings are listed in [readers.py](../scripts/bench/readers.py).
