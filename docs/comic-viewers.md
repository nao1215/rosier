---
title: Comic viewers compared
description: How fast Rosier, YACReader, MComix and OpenComic open CBZ, CBR, CB7 and PDF comics and turn the pages, and how much memory they take.
---

# Comic viewers compared

Measured on 2026-12-25. Times are in seconds.

| Book | Viewer | Open | Next page | 40 presses | Last page | Peak MB |
|:--|:--|--:|--:|--:|--:|--:|
| CBZ | Rosier | 0.09 | 0.02 | 0.01 | 0.05 | 135 |
| CBZ | YACReader | 0.23 | 0.03 | 0.02 | 0.06 | 447 |
| CBZ | MComix | 0.35 | 0.02 | 0.01 | 0.05 | 127 |
| CBZ | OpenComic | 0.91 | 0.02 | 0.01 | 0.07 | 692 |
| CBR | Rosier | 0.09 | 0.02 | 0.01 | 0.03 | 143 |
| CBR | YACReader | 0.23 | 0.03 | 0.02 | 0.07 | 447 |
| CBR | MComix | 0.35 | 0.02 | 0.01 | 0.05 | 122 |
| CBR | OpenComic | 0.91 | 0.02 | 0.03 | 0.05 | 691 |
| CB7 | Rosier | 0.09 | 0.01 | 0.01 | 0.05 | 312 |
| CB7 | YACReader | 0.23 | 0.03 | 0.02 | 0.06 | 443 |
| CB7 | MComix | 0.39 | 0.01 | 0.01 | 0.05 | 262 |
| CB7 | OpenComic | 0.97 | 0.02 | 7.15 | – | 711 |
| PDF | Rosier | 0.09 | 0.02 | 0.01 | 0.05 | 248 |
| PDF | YACReader | 0.30 | 0.03 | 0.02 | 7.64 | 674 |
| PDF | MComix | 0.73 | 0.01 | 0.58 | 0.65 | 152 |
| PDF | OpenComic | 1.19 | 0.01 | 0.31 | 0.10 | 1610 |

- Open is from launch until the first page shows.
- 40 presses is the wait after 40 quick presses of the next-page key.
- Last page is the jump to page 200.
- – means it never got there. The presses had 10 seconds, the rest 30.

A page turn took 0.04 seconds or less in every viewer, close to the finest this can measure. OpenComic was the exception on the CB7, where one early page took 4 seconds.

## How it was measured

| | |
|:--|:--|
| Machine | AMD Ryzen AI Max+ 395, Ubuntu 26.04 |
| Screen | 1920 × 1080, window maximized |
| Versions | YACReader 10.6.0, MComix 3.2.0, OpenComic 2.0.1, rosier just before 0.20.0 |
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

Keep that path short. OpenComic did not start when the path of its temporary folder went past about 100 characters.

The viewers and their settings are listed in [readers.py](../scripts/bench/readers.py).
