[![rosier | AlternativeTo](https://alternativeto.net/static/badges/badge-compact-color.svg)](https://alternativeto.net/software/rosier/about/?utm_source=badge&utm_medium=referral)
<!-- ALL-CONTRIBUTORS-BADGE:START - Do not remove or modify this section -->
[![All Contributors](https://img.shields.io/badge/all_contributors-4-orange.svg?style=flat-square)](#contributors-)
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
[![Listed in Awesome macOS open source applications](https://img.shields.io/badge/awesome-macOS%20apps-2A5CAA?logo=awesomelists&logoColor=white)](https://github.com/serhii-londar/open-source-mac-os-apps)
[![Listed on Rustyard](https://rustyard.store/badge.svg)](https://rustyard.store/apps/rosier/)


# rosier

A fast viewer for huge folders of pictures and videos. Watch up to four at once, or read a comic.

rosier reads your folders where they are and never moves, renames or uploads a file. It runs on Linux, Windows and macOS, in 11 languages. [Website](https://rosierviewer.com/) · [How to use](https://rosierviewer.com/guide/) · [Privacy policy / プライバシーポリシー](https://rosierviewer.com/privacy/)

![A tour of rosier: browsing the library, stepping through owl photos and zooming in, a video, reading a comic two pages at a time, four slideshows at once, and picture in picture over the library](docs/images/tour.webp)

Recorded on Linux, at the speed it happened.

## Faster than the viewers you know

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/bench-open-dark.png">
  <img alt="Seconds from launching with a photo to the photo on screen, for a 12 MP JPEG, a 50 MP JPEG and a 12 MP HEIC: rosier 0.12, 0.13, 0.22; nsxiv 0.13, 0.30, 0.65; imv 0.13, 0.29, 0.69; pqiv 0.28, 0.63, 0.79; feh 0.14, 0.42, 0.67; qimgv 0.24, 0.41, cannot open HEIC; qView 0.30, 0.59, 0.79; geeqie 0.41, 0.50, 0.90; Gwenview 0.51, 0.64, 1.37; Loupe 0.53, 0.70, 1.01" src="docs/images/bench-open.png">
</picture>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/bench-folder-dark.png">
  <img alt="Seconds from launching with a folder of 20,000 photos to its first screen of thumbnails, first time and again: rosier 0.23 and 0.14; nsxiv 0.18 and 0.16; pqiv 11.88 and 11.92; feh shows nothing within 180 s; qimgv 0.85 and 0.54; Gwenview 1.80 and 1.81; imv, qView, geeqie and Loupe have no thumbnail grid" src="docs/images/bench-folder.png">
</picture>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/bench-memory-dark.png">
  <img alt="Memory in MB at its peak while opening a 12 MP JPEG, a 50 MP JPEG and a 12 MP HEIC: rosier 308, 271, 310; nsxiv 53, 204, 102; imv 92, 246, 140; pqiv 121, 541, 146; feh 54, 203, 108; qimgv 126, 273, cannot open HEIC; qView 309, 500, 602; geeqie 274, 360, 283; Gwenview 218, 333, 239; Loupe 428, 457, 407" src="docs/images/bench-memory.png">
</picture>

nsxiv and imv open a 12 MP JPEG just as fast, and nsxiv shows a new folder 0.05 s sooner.

rosier uses more memory than the lightest viewers because it decodes the next picture ahead of time, whichever way you are going, so that one appears at once. Less memory in the settings turns that off.

### Compared with comic viewers

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/bench-comics-open-dark.png">
  <img alt="Seconds until the first page of a 200-page book shows, as CBZ, CBR, CB7 and PDF: Rosier 0.09, 0.09, 0.09, 0.09; YACReader 0.23, 0.23, 0.23, 0.30; MComix 0.35, 0.35, 0.39, 0.73; OpenComic 0.91, 0.91, 0.97, 1.19" src="docs/images/bench-comics-open.png">
</picture>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/bench-comics-memory-dark.png">
  <img alt="Peak memory in MB while reading the same book, as CBZ, CBR, CB7 and PDF: Rosier 135, 143, 312, 248; YACReader 447, 447, 443, 674; MComix 127, 122, 262, 152; OpenComic 692, 691, 711, 1610" src="docs/images/bench-comics-memory.png">
</picture>

[All the numbers and how they were measured](docs/comic-viewers.md)

<details>
<summary>How this was measured</summary>

| | |
|:--|:--|
| Date | 2026-12-28 for photos and memory, 2026-12-25 for folders |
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
| Opening that library again | 0.03 s |
| Looking through it for new files, with none | 0.14 s |
| Scrolling 21,000 pictures | 60 fps |
| Four videos at once (4K and 1080p) | 1.3 to 1.8 cores |

</details>

## Features

### Library

| 23,112 photos, in real time | Your whole library, transparency shown |
|:--|:--|
| <img src="docs/images/library-23k.webp" alt="rosier scrolling through 23,112 photos, jumping to the end, resizing the tiles and zooming into a photo" width="400"> | <img src="docs/images/library.jpg" alt="The library sorted by date modified: flowers with transparent backgrounds over a checkerboard, portraits, owls, turtles and the sea" width="400"> |
| Search narrows the tiles as you type | Keep a search under a name |
| <img src="docs/images/search.webp" alt="Typing owl in the search box leaves only the owls, one letter at a time; typing sunset leaves the sunsets, and Esc brings every picture back" width="400"> | <img src="docs/images/search-keep.webp" alt="A search for owl is kept under the name Owls with the bookmark in the search box, and picked again from the empty box" width="400"> |
| Choose several files and tag them at once | Colors and a menu on sidebar folders |
| <img src="docs/images/tags.webp" alt="Three pictures are chosen with Ctrl + click and get the tag to print. A click on the tag in the sidebar shows the three" width="400"> | <img src="docs/images/folders.webp" alt="A right-click on a sidebar folder opens its menu. Color shows the colors beside it, and the folder takes the one picked. Then the library folder closes and opens with the arrow left of its icon" width="260"> |
| Stars from the tile, under the pointer | Turn off what you do not use |
| <img src="docs/images/stars.webp" alt="The pointer goes onto a photo of an owl and five stars show at the bottom left of its tile, with the heart at the bottom right. They light up to the fourth, a click gives it four stars, and they stay on the tile" width="400"> | <img src="docs/images/organize.jpg" alt="Organize on the Library page of the settings: favorites, stars and tags, each with a drawing of a tile or the sidebar when used and when not" width="400"> |

### Board

Lay pictures, videos and comics out as you like. G opens the board.

| Paste what you copy in a browser | Tidy up with one click |
|:--|:--|
| <img src="docs/images/board-paste.webp" alt="A browser with photos of owls beside the board. Three of them are copied and pasted on the board" width="400"> | <img src="docs/images/board-tidy.webp" alt="A photo on the board is moved and made larger, then one click lines all of them up" width="400"> |
| Add notes, and compare the last few | Keep it in front of a paint program |
| <img src="docs/images/board.webp" alt="Three photos and a video of kingfishers are dragged onto a board, where the video plays. A photo of an owl is pasted, and one click lines them all up. One photo gets a note, two are picked and open large side by side, and the board comes back" width="400"> | <img src="docs/images/board-beside.webp" alt="An owl is drawn in GIMP while the board with photos of owls stays in front of it" width="400"> |

### Pictures

| A 4K picture | Zoomed in, pixels stay crisp |
|:--|:--|
| <img src="docs/images/picture-4k.jpg" alt="A 4K illustration of a woman with silver hair and headphones around her neck, under cherry blossoms" width="400"> | <img src="docs/images/picture-4k-zoomed.jpg" alt="The same picture zoomed into her face" width="400"> |
| What the camera recorded | What an AI picture was made with |
| <img src="docs/images/info.jpg" alt="A photo of a desert dune with the info panel: Canon EOS 5DS R, 28-300 mm lens, f/11, 1/250 s, ISO 160" width="400"> | <img src="docs/images/ai.jpg" alt="An illustration with the info panel: the prompt, the negative prompt, the model, LoRA, seed, steps, CFG and sampler" width="400"> |
| A filmstrip under the pointer | An animated picture, paused and stepped like a video |
| <img src="docs/images/filmstrip.webp" alt="Over a photo, the thumbnails around it grow under the pointer; resting on the right end slides them on into the next folders, and a click shows that photo" width="400"> | <img src="docs/images/animation.webp" alt="An animated picture of an owl plays, pauses and steps on a few frames. A drag along the seek bar goes back, and it plays on" width="400"> |
| Delete hides a file, and Undo brings it back | A magnifier while you hold the right button |
| <img src="docs/images/hide.jpg" alt="A barn owl with a note at the bottom saying Hidden from the library, and an Undo button" width="400"> | <img src="docs/images/loupe.webp" alt="Over a photo of a church, a magnifier follows the pointer from the tower to the trees" width="400"> |

### Comics

| Two pages at a time | One long column | Tiles flip through the pages |
|:--|:--|:--|
| <img src="docs/images/comics.webp" alt="A shelf of Pepper&Carrot episodes with their page counts; one opens at its cover and turns two pages at a time, then a click in the filmstrip goes back to an earlier page" width="256"> | <img src="docs/images/comics-vertical.webp" alt="A Pepper&Carrot episode read as one long column of pages, scrolled with the wheel" width="256"> | <img src="docs/images/book-flip.webp" alt="The pointer rests on a comic's tile, which shows its pages one after another, and then on the next comic's" width="256"> |

### Videos

| Video | A-B repeats a part |
|:--|:--|
| <img src="docs/images/video.webp" alt="Big Buck Bunny playing; the control bar appears, the pointer moves along the seek bar showing the frame at each point, and a click jumps there" width="400"> | <img src="docs/images/ab.webp" alt="A and B are dragged along the seek bar of a video, and the part between them plays again and again" width="400"> |
| Your A-B loops and most watched parts, one after another | Motion photos play their few seconds |
| <img src="docs/images/scenes.webp" alt="Scenes opens in the sidebar, and three scenes of Big Buck Bunny play one after another with marks on the seek bar between them" width="400"> | <img src="docs/images/motion-photo.webp" alt="A motion photo opens: its few seconds of motion play once over the still, then it rests on the still" width="400"> |
| Video tiles play under the pointer | Or all at once, if you set it so |
| <img src="docs/images/library-video.webp" alt="Resting the pointer on video tiles plays them, muted; tiles show each length, and Continue watching lists videos stopped part way" width="400"> | <img src="docs/images/video-wall.webp" alt="About fifty video tiles play at once, each in its own shape, while the library scrolls down and back up" width="400"> |

### Several at once

| Four slideshows at once | Panes filled from what you opened last |
|:--|:--|
| <img src="docs/images/split-4-slideshow.webp" alt="Four panes, each running its own slideshow" width="400"> | <img src="docs/images/recent-row.webp" alt="An empty pane shows fans of the folders opened last. A click opens the sea folder there, and the row goes on to the next empty pane. A comic flips through its pages and opens. The row then slides on to a folder of flowers, which fills the last pane" width="400"> |
| Picture in picture | Compare photos at the same spot |
| <img src="docs/images/pip.webp" alt="The panes keep playing in a small window while the library is browsed underneath" width="400"> | <img src="docs/images/compare.webp" alt="The same photos before and after editing, side by side. Both zoom into a church tower, and the next photos come up at the same spot" width="400"> |

### Privacy

| Q locks rosier, with a password if you set one | Thumbnails stay blurred until you open a file |
|:--|:--|
| <img src="docs/images/lock.jpg" alt="The lock screen: colorful waves fill the window, with a box for the password in the middle" width="400"> | <img src="docs/images/blur.jpg" alt="The library with every thumbnail blurred: flowers, portraits, an owl and turtles can only be guessed at" width="400"> |
| Hide file and folder names; a folder shows its name under the pointer | Each has its own choice in the settings |
| <img src="docs/images/names.jpg" alt="Folders in the sidebar are called Folder 7, Folder 8 and Folder 10. The one under the pointer shows its name, owls" width="400"> | <img src="docs/images/names-settings.jpg" alt="Two settings, File names and Folder names, each with a picture of what Show and Hide do" width="400"> |

### Formats and more

| | |
|:--|:--|
| Panes | 1, 2 or 4 at once, each with its own folder and slideshow |
| Board | Pictures, videos and notes laid out freely, beside the library or in a window of its own |
| Pictures | JPEG, PNG, WebP, AVIF, HEIC, JPEG XL, camera RAW, PSD, Krita, CLIP STUDIO PAINT and more |
| Small pictures | Sharpened when they fill the screen, if you turn it on |
| Bursts, RAW and JPEG | One tile for the photos of a burst, and for a RAW file with its JPEG |
| Comics | CBZ, CBR, CB7, CBT, PDF and picture EPUB, two pages at a time or one long column |
| Videos | MP4, MKV, WebM, MOV and more, 0.25× to 4×, with subtitles |
| 360° and VR180 | Look around with the mouse, no headset needed |
| Search | By file name as you type. A setting adds the prompts, models and seeds of AI-generated pictures (AUTOMATIC1111, Forge, ComfyUI, NovelAI, SwarmUI, Fooocus, InvokeAI, EasyDiffusion). Keep the searches you use again under a name |
| Library | Sort, stars, favorites, tags, folder colors |
| Where you left off | Panes, videos and books open where you stopped |
| Languages | 11, following the system or picked in the settings |

[Every format and feature](docs/features.md)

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
| Windows | Microsoft Store or winget (x64 and ARM) | Scoop or the zip (x64 and ARM) |
| macOS 15 or later | Homebrew (Apple silicon) | `.dmg` or `.zip` |
| Linux | `.deb`, `.rpm`, `.apk`, AUR or AppImage (x86_64 and ARM) | `.tar.gz`, crates.io |

The files are on [Releases](https://github.com/nao1215/rosier/releases). `x86_64` is for Intel and AMD, `aarch64` for ARM (Snapdragon, Apple silicon, Raspberry Pi 5 and the like).

### Windows

<a href="https://apps.microsoft.com/detail/9mzhbm21ch39"><img src="https://get.microsoft.com/images/en-us%20dark.svg" width="200" alt="Get it from Microsoft"/></a>

The Microsoft Store build runs on Windows 10 22H2 and later, on x64 and ARM PCs.

winget installs the same Store build from a terminal.

```sh
winget install Rosier --source msstore
```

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

Rosier appears in Finder's "Open With" for pictures, videos and books. No file type's default app changes.

<details>
<summary>From the .dmg or .zip</summary>

Open the `.dmg` and drag Rosier to Applications, or unzip the `.zip` and move `Rosier.app` there. libmpv is included. The app is not notarized by Apple, so macOS stops it the first time:

| Step | |
|:--|:--|
| 1 | Open Rosier. macOS says it cannot check it; choose Done. |
| 2 | Open System Settings > Privacy & Security, scroll to Security, and choose Open Anyway next to the message about Rosier. |
| 3 | Confirm with your password. Rosier opens, and from then on it opens normally. |

</details>

### Linux

| Package | For | libmpv (video, AVIF, HEIC) |
|:--|:--|:--|
| `.deb` | Debian, Ubuntu, Linux Mint | installed with it |
| `.rpm` | Fedora, openSUSE | installed with it when your repositories have it |
| `.apk` | Alpine Linux 3.24 and later | installed with it |
| [AUR](https://aur.archlinux.org/packages/rosier-bin) | Arch Linux | install `mpv` with it |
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

Arch Linux, with an AUR helper such as yay (the package is maintained by Dominiquini):

```sh
yay -S rosier-bin mpv
```

AppImage: make it executable and run it. From v0.23.1 on, AppImageUpdate and AppManager can update it.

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

On Windows and on Linux with glibc, [cargo-binstall](https://github.com/cargo-bins/cargo-binstall) downloads the released program and builds nothing. Videos still need libmpv.

```sh
cargo binstall rosier
```

</details>

<details>
<summary>Verifying a release</summary>

From v0.3.0 on, `checksums.txt` is signed with cosign, and each release carries SLSA provenance (`rosier-<tag>.intoto.jsonl`), GitHub build attestations and a CycloneDX SBOM (`rosier-<tag>-sbom.cdx.json`). With the files of one release in the current directory, `<tag>` being its tag (such as `v0.22.0`):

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

`rosier ~/Pictures` opens the viewer with that folder in the library. `rosier a.jpg b.jpg` shows those files alone, and `rosier ./a.jpg` shows that one with the rest of its folder. `rosier` alone opens the library as you left it. The commands below work on the library without opening a window.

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
version          0.28.0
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
| PgUp, PgDn | Page up, down, the view with the selection | Previous, next (a screen in vertical scroll); chapters for a video that has them; scenes while they play |
| Home, End | First, last | First, last (top, end in vertical scroll) |
| Enter | Open (on the first screen: add a folder, then open) | In an empty pane, open the folder or book chosen with ← →; while scenes play, go on with the video itself |
| Tab | Keys to the sidebar or back to the tiles; in the sidebar ↑ ↓ move, → opens, ← closes, Enter shows the folder, C opens its colors | Next pane |
| Ctrl + F | Search | |
| Ctrl + B | Show or hide the sidebar | |
| Ctrl + , | Settings | Settings |
| F | Favorite | Favorite |
| T | Tags | Tags of the file on screen |
| Ctrl + click, Shift + click | Choose one more, or all up to there (Esc clears the choice) | |
| Space | Page down, and up with Shift + Space, as in a web browser | Play or pause; on a still picture, start a slideshow |
| Wheel | Scroll | Previous, next; over the seek bar ±5 s, over the speaker ±5 volume |
| Ctrl + wheel, or a pinch on a touchpad | Tile size | Zoom; column width in vertical scroll (also Ctrl + −, +) |
| Ctrl + 1 to 5, Ctrl + 0 | Stars, none | Stars, none |
| 0 | | Chosen fit or actual size |
| X or the right mouse button, held | | Magnifier around the pointer (the wheel changes how much) |
| Ctrl + R | | Turn the picture (with Shift, back) |
| Shift + H | | Mirror the picture |
| M | | Mute or unmute the pane |
| Z | | Keep zoom for the next picture |
| B | | Book view: one page or two (Shift + B shifts the pairs by a page) |
| D | | Bookmark the page |
| Delete | | Hide the file from the library and show the next one (Ctrl + Z within five seconds brings it back) |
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
| G | Show or hide the board (`?` on the board lists its own keys) | Go to the board |
| Shift + G | Put the chosen picture on the board | Put the picture on the board |
| P | Picture in picture | Picture in picture (Space, ←, → work in its window, P or Esc closes it) |
| F11 | Full screen | Full screen |
| Ctrl + Shift + N | Private mode, which keeps no history | Private mode |
| Q | Hide everything, and again to go back | Hide everything, and again to go back |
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
      <td align="center" valign="top" width="14.28%"><a href="https://rafaeldominiquini.ddns.net/"><img src="https://avatars.githubusercontent.com/u/1180808?v=4?s=64" width="64px;" alt="Rafael Baboni Dominiquini"/><br /><sub><b>Rafael Baboni Dominiquini</b></sub></a><br /><a href="#platform-Dominiquini" title="Packaging/porting to new platform">📦</a></td>
    </tr>
  </tbody>
</table>

<!-- markdownlint-restore -->
<!-- prettier-ignore-end -->

<!-- ALL-CONTRIBUTORS-LIST:END -->

This project follows the [all-contributors](https://github.com/all-contributors/all-contributors) specification. Contributions of any kind welcome!
