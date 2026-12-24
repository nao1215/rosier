[![rosier | AlternativeTo](https://alternativeto.net/static/badges/badge-compact-color.svg)](https://alternativeto.net/software/rosier/about/?utm_source=badge&utm_medium=referral)
<!-- ALL-CONTRIBUTORS-BADGE:START - Do not remove or modify this section -->
[![All Contributors](https://img.shields.io/badge/all_contributors-3-orange.svg?style=flat-square)](#contributors-)
<!-- ALL-CONTRIBUTORS-BADGE:END -->
[![CI](https://github.com/nao1215/rosier/actions/workflows/rust.yml/badge.svg)](https://github.com/nao1215/rosier/actions/workflows/rust.yml)
![Coverage](https://raw.githubusercontent.com/nao1215/octocovs-central-repo/main/badges/nao1215/rosier/coverage.svg)
[![Gitleaks](https://github.com/nao1215/rosier/actions/workflows/gitleaks.yml/badge.svg)](https://github.com/nao1215/rosier/actions/workflows/gitleaks.yml)
[![Trivy](https://github.com/nao1215/rosier/actions/workflows/trivy.yml/badge.svg)](https://github.com/nao1215/rosier/actions/workflows/trivy.yml)
[![cargo-deny](https://github.com/nao1215/rosier/actions/workflows/cargo-deny.yml/badge.svg)](https://github.com/nao1215/rosier/actions/workflows/cargo-deny.yml)
[![GitHub downloads](https://img.shields.io/github/downloads/nao1215/rosier/total?label=GitHub%20downloads)](https://github.com/nao1215/rosier/releases)
[![crates.io downloads](https://img.shields.io/crates/d/rosier?label=crates.io%20downloads)](https://crates.io/crates/rosier)
[![License](https://img.shields.io/github/license/nao1215/rosier)](./LICENSE)
[![OpenSSF Scorecard](https://api.scorecard.dev/projects/github.com/nao1215/rosier/badge)](https://scorecard.dev/viewer/?uri=github.com/nao1215/rosier)


# rosier

A fast viewer for huge folders of pictures and videos. Watch up to four at once, or read a comic.

rosier reads your folders where they are and never moves, renames or uploads a file. It runs on Linux, Windows and macOS, in 11 languages. [Privacy policy / プライバシーポリシー](https://nao1215.github.io/rosier/privacy/)

![A tour of rosier: browsing the library, stepping through owl photos and zooming in, a video, reading a comic two pages at a time, four slideshows at once, and picture in picture over the library](docs/images/tour.webp)

Recorded on Linux, at the speed it happened.

## Faster than the viewers you know

![Seconds from launching with a photo to the photo on screen, for a 12 MP JPEG, a 50 MP JPEG and a 12 MP HEIC: rosier 0.10, 0.13, 0.20; nsxiv 0.10, 0.28, 0.62; imv 0.12, 0.28, 0.66; pqiv 0.25, 0.58, 0.75; feh 0.12, 0.40, 0.63; qimgv 0.22, 0.34, cannot open HEIC; qView 0.28, 0.57, 0.79; geeqie 0.42, 0.52, 0.94; Gwenview 0.49, 0.63, 1.36; Loupe 0.55, 0.71, 1.02](docs/images/bench-open.png)

![Seconds from launching with a folder of 20,000 photos to its first screen of thumbnails, first time and again: rosier 0.21 and 0.10; nsxiv 0.17 and 0.16; pqiv 11.93 and 11.89; feh shows nothing within 180 s; qimgv 0.86 and 0.54; Gwenview 1.79 and 1.76; imv, qView, geeqie and Loupe have no thumbnail grid](docs/images/bench-folder.png)

![Memory in MB at its peak while opening a 12 MP JPEG, a 50 MP JPEG and a 12 MP HEIC: rosier 368, 335, 418; nsxiv 53, 204, 109; imv 98, 252, 146; pqiv 110, 518, 167; feh 54, 202, 110; qimgv 129, 277, cannot open HEIC; qView 336, 515, 608; geeqie 275, 363, 284; Gwenview 239, 353, 231; Loupe 454, 456, 413](docs/images/bench-memory.png)

rosier uses more memory than the lightest viewers because it decodes the next picture ahead of time, whichever way you are going, so that one appears at once.

### Compared with comic viewers

![Seconds until the first page of a 200-page book shows, as CBZ, CBR, CB7 and PDF: Rosier 0.10, 0.12, 0.12, 0.12; YACReader 0.24, 0.23, 0.23, 0.30; MComix 0.35, 0.35, 0.39, 0.72; OpenComic 0.93, 0.93, 1.00, 1.20](docs/images/bench-comics-open.png)

![Peak memory in MB while reading the same book, as CBZ, CBR, CB7 and PDF: Rosier 152, 141, 321, 263; YACReader 445, 445, 440, 668; MComix 127, 125, 268, 154; OpenComic 710, 711, 715, 1630](docs/images/bench-comics-memory.png)

[All the numbers and how they were measured](docs/comic-viewers.md)

<details>
<summary>How this was measured</summary>

| | |
|:--|:--|
| Machine | Ubuntu 26.04, AMD Ryzen AI Max+ 395 |
| Screen | Each viewer maximized on 1920 × 1080 |
| Time | From launch until the screen stops changing, median of 10 runs |
| Memory | The most the viewer and the processes it starts held at once (summed PSS), median of 10 runs; the test pictures share one folder |
| Versions | nsxiv 33, imv 5.0.1, pqiv 2.13.3, feh 3.11.2, qimgv 1.0.2, qView 7.1, geeqie 2.6.1, Gwenview 25.12.3, Loupe 50.0 |
| Folders | nsxiv with `-t -r`, pqiv with `--auto-montage-mode`, feh with `-t` (it reads every file before it shows any) |
| Thumbnails on the first screen | rosier about 30, nsxiv 91, pqiv 91, qimgv 50, Gwenview 77 |
| Caches | Each run starts with the viewer's caches empty (first time) or filled by an earlier run (again); the GPU driver's shader cache is kept, as on a desktop |
| Pictures | Made by [scripts/bench/inputs.py](scripts/bench/inputs.py), the same on every run |
| Harness | [scripts/bench](scripts/bench) |

More from the same machine:

| | |
|:--|:--|
| Indexing 200,000 files (files in the OS cache) | 0.23 s |
| Opening that library again | 0.04 s |
| Scrolling 21,000 pictures | 60 fps |
| Four videos at once (4K and 1080p) | 1.3 to 1.8 cores |

</details>

## Features

| 23,112 photos, in real time | Your whole library, transparency shown |
|:--|:--|
| ![rosier scrolling through 23,112 photos, jumping to the end, resizing the tiles and zooming into a photo](docs/images/library-23k.webp) | ![The library sorted by date modified: flowers with transparent backgrounds over a checkerboard, portraits, owls, turtles and the sea](docs/images/library.jpg) |
| Comics: CBZ, CBR, CB7, CBT, PDF and picture EPUB, two pages side by side (a wide page alone, or split in two), bookmarks, on to the next volume, margins cropped | Two photos compared, zoomed and panned together |
| ![A shelf of Pepper&Carrot episodes with their page counts; one opens at its cover, then turns two pages at a time](docs/images/comics.webp) | ![Two owls side by side in two panes](docs/images/compare.jpg) |
| A 4K picture | Zoomed in, pixels stay crisp |
| ![A 4K illustration of a woman on a street of old Japanese houses under cherry blossoms](docs/images/picture-4k.jpg) | ![The same picture zoomed into her face](docs/images/picture-4k-zoomed.jpg) |
| What the camera recorded | One folder at a time |
| ![A photo of a desert dune with the info panel: Canon EOS 5DS R, 24-105 mm, f/11, 1/50 s, ISO 100](docs/images/info.jpg) | ![A folder of owl photos](docs/images/owls.jpg) |
| Four slideshows at once | Picture in picture |
| ![Four panes, each running its own slideshow](docs/images/split-4-slideshow.webp) | ![The panes keep playing in a small window while the library is browsed underneath](docs/images/pip.webp) |
| Video | The frame under the pointer on the seek bar |
| ![Big Buck Bunny playing; the control bar appears, the pointer moves along the seek bar showing the frame at each point, and a click jumps there](docs/images/video.webp) | ![Moving the pointer along the seek bar shows the frame and time at each point](docs/images/seek-preview.webp) |
| Video tiles play under the pointer | Comics scrolled vertically |
| ![Resting the pointer on video tiles plays them, muted; tiles show each length, and Continue watching lists videos stopped part way](docs/images/library-video.webp) | ![A Pepper&Carrot episode read as one long column of pages, scrolled with the wheel](docs/images/comics-vertical.webp) |
| Motion photos play their few seconds | A filmstrip under the pointer |
| ![A motion photo opens: its few seconds of motion play once over the still, then it rests on the still](docs/images/motion-photo.webp) | ![Over a photo, the thumbnails around it grow under the pointer; resting on the right end slides them on into the next folders, and a click shows that photo](docs/images/filmstrip.webp) |
| Search narrows the tiles as you type | A comic's tile flips through its pages |
| ![Typing owl in the search box leaves only the owls, one letter at a time; typing sunset leaves the sunsets, and Esc brings every picture back](docs/images/search.webp) | ![The pointer rests on a comic's tile, which shows its pages one after another, and then on the next comic's](docs/images/book-flip.webp) |
| Colors and a menu on sidebar folders | Panes filled from what you opened last |
| ![A right-click on a sidebar folder opens its menu. Color shows the colors beside it, and the folder takes the one picked. Then the library folder closes and opens with the arrow left of its icon](docs/images/folders.webp) | ![An empty pane shows fans of the folders opened last. A click opens the sea folder there, and the row goes on to the next empty pane. A comic flips through its pages and opens. The row then slides on to a folder of flowers, which fills the last pane](docs/images/recent-row.webp) |

| | |
|:--|:--|
| Panes | 1, 2 or 4, each with its own folder, slideshow, shuffle, sound and mute; fit, fill, stretch or actual size; on request, zoom and pan in sync, and settings and steps in sync; an empty one offers the folders and books opened last |
| Pictures | JPEG (also .jfif, .jpe), PNG (also .apng), GIF and WebP, animated or not; BMP, TIFF, AVIF, HEIC, JPEG XL, SVG, PSD, Netpbm (PBM, PGM, PPM, PNM, PAM, PFM), TGA, ICO, QOI, DDS (DXT1, DXT3, DXT5), OpenEXR and Radiance HDR (tone-mapped), JPEG 2000, camera RAW (CR2, CR3, NEF, NRW, ARW, DNG, ORF, RW2, RAF, PEF, SRW: the camera's preview); embedded color profiles (Display P3, Adobe RGB) shown as meant. AVIF, HEIC and JPEG XL are read through libmpv, as videos are. HDR pictures (PQ, HLG) are tone-mapped. The info panel shows the histogram and the prompt of AI-generated pictures (AUTOMATIC1111, Forge, ComfyUI, NovelAI); O marks clipped highlights and shadows |
| Books | Comic archives (ZIP, CBZ, RAR, CBR, 7z, CB7, TAR, CBT, also volumes kept in one archive), picture EPUBs and PDFs, with JPEG, PNG, GIF, WebP, BMP or TIFF (.tif) pages: one page, two side by side, or one long column to scroll; right to left or left to right; a folder of scans too. A magnifier for small lettering while the right mouse button or X is held, over photos as well. The filmstrip goes straight to the page you pick. Rest the pointer on a book's tile to flip through its pages; a check marks the comics, EPUBs and PDFs you have finished |
| Video | MP4, MKV, MOV, WebM, AVI, M4V, MPEG-TS (.ts, .m2ts, .mts), MPEG, 3GP, Ogg, WMV and FLV, played by libmpv; 0.25× to 4×, frame steps, audio tracks, subtitles, chapters; volume up to 150% for quiet videos |
| 360° and VR180 | 360° and 180° pictures and videos, looked around in on a flat screen: drag to turn, Ctrl + wheel to see closer. 3D files (side by side, top and bottom) show one eye. Photo Sphere pictures and videos named for VR players (`_180_LR`, `_360_TB`) open this way; V switches |
| Picks up where you left off | Panes, library view, where you stopped in each video, and the page you reached in each book (Continue watching, where a × takes one off; near the start or the end, it starts over) |
| Library | A search box that narrows the tiles as you type, whether a name has hiragana or katakana, hyphens or spaces, with `-draft` to leave files out and `.png` for an extension; photos, videos or books (comics, EPUBs and PDFs) alone; sort by name, date taken, date modified or size, either way (click the button again); square tiles, or pictures kept in shape and packed into rows; favorites, stars (1 to 5), hidden folders and files, new files appear while it runs, drag and drop |
| Sidebar | A folder tree, library folders included, each closing and opening; colors on folders (red to gray, several to a folder; Finder tags on macOS, read and written); a right-click opens a folder in Finder, File Explorer or the file manager; drag its edge to make it wider or narrower |
| Light and dark | Following the system, or light or dark picked with the appearance button in the status bar; the viewer stays dark |
| Languages | 11, following the system: English, 日本語, 简体中文, 繁體中文, 한국어, Español, Português, Français, Deutsch, Italiano, Русский |

## Compared with other viewers

| | rosier | [Photos](https://apps.microsoft.com/detail/9wzdncrfjbh4) | [Preview](https://support.apple.com/guide/preview/welcome/mac) | [Gwenview](https://apps.kde.org/gwenview/) | [IrfanView](https://www.irfanview.com/) | [XnView MP](https://www.xnview.com/en/xnviewmp/) |
|:--|:--|:--|:--|:--|:--|:--|
| HEIC / HEIF photos | Yes | Yes (paid) | Yes | Yes | Yes | Yes |
| HEVC (H.265) videos | Yes | Yes (paid) | Yes | ? | ? | Yes |
| Comics (CBZ) read as a book | Yes | ? | ? | No | ? | No |
| Comics in one vertical column | Yes | ? | ? | No | ? | No |
| Pictures side by side | Yes | Yes | ? | Yes | Yes | Yes |
| Several videos at once | Yes | ? | Yes | Yes | ? | ? |
| Picture in picture | Yes | Yes | Yes | No | ? | No |
| Thumbnail library | Yes | Yes | ? | Yes | Yes | Yes |
| Private mode | Yes | ? | ? | No | ? | ? |
| Edit and save | No | Yes | Yes | Yes | Yes | Yes |
| Batch convert and rename | No | No | Yes | ? | Yes | Yes |
| Print | No | Yes | Yes | Yes | Yes | Yes |

Checked in December 2026. ? means we found no clear answer. Photos is Windows 11's, with Media Player for videos; Preview is the Mac's, with QuickTime Player for videos. Photos opens HEIC photos and HEVC videos once the HEVC Video Extensions are bought in the Microsoft Store, unless the PC came with them. Gwenview opens HEIC where the distribution builds its image plugins with HEIF, and IrfanView with a free codec added.

## Install

| OS | Install with | Other ways |
|:--|:--|:--|
| Windows | Microsoft Store (x64) | Scoop or the zip (x64 and ARM) |
| macOS | Homebrew (Apple silicon) | `.dmg` or `.zip` |
| Linux | `.deb`, `.rpm`, `.apk` or AppImage (x86_64 and ARM) | `.tar.gz`, crates.io |

The files are on [Releases](https://github.com/nao1215/rosier/releases). `x86_64` is for Intel and AMD, `aarch64` for ARM (Snapdragon, Apple silicon, Raspberry Pi 5 and the like).

### Windows

<a href="https://apps.microsoft.com/detail/9mzhbm21ch39"><img src="https://get.microsoft.com/images/en-us%20dark.svg" width="200" alt="Get it from Microsoft"/></a>

The Microsoft Store build runs on Windows 10 22H2 and later, on x64 PCs. On an ARM PC, use Scoop or the zip.

<details>
<summary>With Scoop</summary>

```sh
scoop bucket add nao1215 https://github.com/nao1215/scoop-bucket
```

```sh
scoop install rosier
```

SmartScreen does not warn: Scoop downloads the zip itself, so Windows does not mark the files as coming from the internet.

</details>

<details>
<summary>From the zip</summary>

Extract the zip and run `rosier.exe`. libmpv is included. The program is unsigned, so SmartScreen warns on the first run: choose "More info", then "Run anyway".

</details>

Rosier appears in Explorer's "Open with" for pictures, videos and books. With Scoop or the zip, the first screen adds it there and to the Start menu, for your user only. No file type's default app changes: to open photos with rosier on a double-click, pick Rosier under Settings > Apps > Default apps.

### macOS

```sh
brew install --cask nao1215/tap/rosier
```

<details>
<summary>From the .dmg or .zip</summary>

Open the `.dmg` and drag Rosier to Applications, or unzip the `.zip` and move `Rosier.app` there. libmpv is included. The app is not notarized by Apple, so macOS stops it the first time:

| Step | |
|:--|:--|
| 1 | Open Rosier. macOS says it cannot check it; choose Done. |
| 2 | Open System Settings > Privacy & Security, scroll to Security, and choose Open Anyway next to the message about Rosier. |
| 3 | Confirm with your password. Rosier opens, and from then on it opens normally. |

On macOS 14 and earlier, right-clicking Rosier.app and choosing Open does the same.

</details>

### Linux

| Package | For | libmpv (video, AVIF, HEIC, JPEG XL) |
|:--|:--|:--|
| `.deb` | Debian, Ubuntu, Linux Mint | installed with it |
| `.rpm` | Fedora, openSUSE | installed with it when your repositories have it |
| `.apk` | Alpine Linux 3.24 and later | installed with it |
| `.AppImage` | any distribution with glibc 2.35 or newer | included |
| `.tar.gz` | any distribution with glibc 2.35 or newer | install it yourself (below) |

Debian and Ubuntu:

```sh
sudo apt install ./rosier-*-x86_64-unknown-linux-gnu.deb
```

Fedora:

```sh
sudo dnf install ./rosier-*-x86_64-unknown-linux-gnu.rpm
```

AppImage: make it executable and run it.

```sh
chmod +x rosier-*-x86_64-unknown-linux-gnu.AppImage
```

[AM and AppMan](https://github.com/ivan-hc/AM) fetch the AppImage for you, add Rosier to the app menu and update it with your other apps. For every user of the computer:

```sh
am -i rosier
```

For your user only:

```sh
appman -i rosier
```

<details>
<summary>Alpine</summary>

Trust the key the packages are signed with (once), then install.

```sh
sudo wget -O /etc/apk/keys/rosier-apk.rsa.pub https://github.com/nao1215/rosier/releases/latest/download/rosier-apk.rsa.pub
```

```sh
sudo apk add ./rosier-*-x86_64-alpine-linux-musl.apk
```

</details>

<details>
<summary>.tar.gz</summary>

Install libmpv from your distribution (`libmpv2` on Debian and Ubuntu, `mpv-libs` on Fedora, `mpv` on Arch), extract the archive and run `rosier`. The first screen asks for your folders; outside a package it also adds rosier to the app menu.

</details>

<details>
<summary>From crates.io</summary>

You need Rust, libmpv (see Linux above) and libjpeg-turbo. On Debian and Ubuntu, the build also needs these packages:

```sh
sudo apt install libturbojpeg0-dev libxkbcommon-x11-dev libwayland-dev libvulkan-dev libfontconfig-dev libx11-xcb-dev
```

```sh
cargo install rosier
```

</details>

<details>
<summary>Verifying a release</summary>

From v0.3.0 on, `checksums.txt` is signed with cosign, and each release carries SLSA provenance (`rosier-<tag>.intoto.jsonl`), GitHub build attestations and a CycloneDX SBOM (`rosier-<tag>-sbom.cdx.json`). With the files of one release in the current directory, `<tag>` being its tag (such as `v0.19.0`):

```sh
sha256sum --ignore-missing --check checksums.txt
```

```sh
cosign verify-blob --bundle checksums.txt.sigstore.json --certificate-identity "https://github.com/nao1215/rosier/.github/workflows/release.yml@refs/tags/<tag>" --certificate-oidc-issuer https://token.actions.githubusercontent.com checksums.txt
```

```sh
slsa-verifier verify-artifact <archive> --provenance-path rosier-<tag>.intoto.jsonl --source-uri github.com/nao1215/rosier --source-tag <tag>
```

```sh
gh attestation verify <archive> --repo nao1215/rosier
```

</details>

## Commands

`rosier ~/Pictures` opens the viewer with that folder in the library; `rosier` alone opens the library as you left it. The commands below work on the library without opening a window.

| Command | What it does |
|:--|:--|
| `rosier add PATH...` | adds folders to the library, without scanning them |
| `rosier remove [--dry-run] PATH...` | takes folders out of the library; files stay, their stars, favorites, files hidden one by one and history go |
| `rosier list [--json]` | the folders in the library, with how many files are there and missing |
| `rosier scan [--json] [PATH...]` | updates the index of every folder, or of the ones given |
| `rosier info [--json]` | version, OS, where the database and caches are, what the library holds, whether libmpv loads |
| `rosier install-desktop` | adds rosier to the app menu (Linux), or to the Start menu and Explorer's Open with (Windows) |

```sh
rosier add ~/Pictures
```

```sh
rosier scan
```

```text
PATH                ADDED  CHANGED  MISSING  UNREADABLE  ERROR
/home/you/Pictures  1250   0        0        0           -
```

UNREADABLE counts the folders and files that could not be read (a folder counts once, however many files it holds); their files keep their state; dates taken and video lengths are read when the viewer opens.

```sh
rosier info
```

```text
FIELD            VALUE
version          0.19.0
os               linux
architecture     x86_64
database         /home/you/.local/share/rosier/rosier.db
cache            /home/you/.cache/rosier
database_status  created
sources          1
present          1250
missing          0
libmpv_loadable  true
gui_running      false
```

The output above is shortened: `info` also prints the session and language files and counts by kind, favorites, stars and the cache. Review file paths for personal information before sharing the output in a bug report. `add`, `remove` and `scan` need rosier closed and stop with exit code 4 while it runs; `list` and `info` work any time and never create a database. A folder named like a command opens as `./add`. `ROSIER_DB` points rosier at another database. Exit codes: 0 done, 1 failed, 2 wrong arguments, 3 not in the library (a path that is not a registered folder, or `list` before any database exists), 4 rosier is running or the database is busy.

## Keys

Press `?` in rosier for the keys that work on the screen you are on. On macOS, Command (⌘) takes the place of Ctrl.

| Key | Library | Viewer |
|:--|:--|:--|
| ←, → | Move | Previous, next (the other way in a book read right to left; back through what was shown when shuffled) |
| ↑, ↓ | Move | Scroll in vertical scroll; volume for a video |
| PgUp, PgDn | Page up, down, the view with the selection | Previous, next (a screen in vertical scroll); chapters for a video that has them |
| Home, End | First, last | First, last (top, end in vertical scroll) |
| Enter | Open (on the first screen: add a folder, then open) | In an empty pane, open the folder or book chosen with ← → |
| Tab | Keys to the sidebar or back to the tiles; in the sidebar ↑ ↓ move, → opens, ← closes, Enter shows the folder, C opens its colors | Next pane |
| Ctrl + F | Search | |
| Ctrl + B | Show or hide the sidebar | |
| F | Favorite | Favorite |
| Space | | Play, pause, start a slideshow |
| Wheel | Scroll | Previous, next; over the seek bar ±5 s, over the speaker ±5 volume |
| Ctrl + wheel, or a pinch on a touchpad | Tile size | Zoom; column width in vertical scroll (also Ctrl + −, +) |
| Ctrl + 1 to 5, Ctrl + 0 | Stars, none | Stars, none |
| 0 | | Chosen fit or actual size |
| X or the right mouse button, held | | Magnifier around the pointer (the wheel changes how much) |
| Ctrl + R | | Turn the picture (with Shift, back) |
| M | | Mute or unmute the pane |
| Z | | Keep zoom for the next picture |
| B | | Book view: one page or two (Shift + B shifts the pairs by a page) |
| D | | Bookmark the page |
| R | | Shuffle, play in order, loop or repeat one |
| −, + | | Slideshow interval |
| Y | | Zoom and pan all panes together |
| E | | Sync settings, so what is set for one pane goes to all and they step together |
| I | | Info: file name and size, camera, lens, exposure, date taken |
| O | | Mark clipped highlights and shadows |
| V | | 360° or 180° view |
| `[` `]` | | Back or forward 10 s |
| `,` `.` | | One frame back or forward |
| `<` `>` | | Slower, faster (Backspace: normal) |
| C, A | | Next subtitles, next audio track |
| 1, 2, 4 | Panes | Panes |
| P | Picture in picture | Picture in picture (Space, ←, → work in its window, P or Esc closes it) |
| F11 | Full screen | Full screen |
| Ctrl + Shift + N | Private mode, which keeps no history | Private mode |
| Esc | | Back to the library |

## License

[MIT](LICENSE). Pictures in this README: see [docs/images/CREDITS.md](docs/images/CREDITS.md).

## Contributors ✨

Thanks goes to these wonderful people ([emoji key](https://allcontributors.org/docs/en/emoji-key)):

<!-- ALL-CONTRIBUTORS-LIST:START - Do not remove or modify this section -->
<!-- prettier-ignore-start -->
<!-- markdownlint-disable -->
<table>
  <tbody>
    <tr>
      <td align="center" valign="top" width="14.28%"><a href="https://debimate.jp/"><img src="https://avatars.githubusercontent.com/u/22737008?v=4?s=64" width="64px;" alt="CHIKAMATSU Naohiro"/><br /><sub><b>CHIKAMATSU Naohiro</b></sub></a><br /><a href="https://github.com/nao1215/rosier/commits?author=nao1215" title="Code">💻</a></td>
      <td align="center" valign="top" width="14.28%"><a href="https://github.com/moneymonkey11"><img src="https://avatars.githubusercontent.com/u/188824102?v=4?s=64" width="64px;" alt="Wu Keyu"/><br /><sub><b>Wu Keyu</b></sub></a><br /><a href="https://github.com/nao1215/rosier/issues?q=author%3Amoneymonkey11" title="Bug reports">🐛</a></td>
      <td align="center" valign="top" width="14.28%"><a href="https://github.com/s10"><img src="https://avatars.githubusercontent.com/u/540697?v=4?s=64" width="64px;" alt="Vladislav Gusev"/><br /><sub><b>Vladislav Gusev</b></sub></a><br /><a href="https://github.com/nao1215/rosier/commits?author=s10" title="Code">💻</a></td>
    </tr>
  </tbody>
</table>

<!-- markdownlint-restore -->
<!-- prettier-ignore-end -->

<!-- ALL-CONTRIBUTORS-LIST:END -->

This project follows the [all-contributors](https://github.com/all-contributors/all-contributors) specification. Contributions of any kind welcome!
