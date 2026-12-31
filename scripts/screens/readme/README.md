# README pictures

The pictures and animations in the top README (docs/images, except bench-*.png) are taken with [capture.sh](../capture.sh) from the flows in this folder, over a sample library of real photos, comics and films. Animations play at the speed they were recorded. Each picture's sources are credited in [docs/images/CREDITS.md](../../../docs/images/CREDITS.md).

## 1. Collect the sample library

Keep it somewhere that lasts (here `~/rosier-bench/readme-library`). collect.py fetches the photos credited for the library recording and makes the 23,112 photos; films.py downloads the Blender open movies, cuts them into one-minute parts and makes the slow pans.

```sh
python3 scripts/screens/readme/collect.py ~/rosier-bench/readme-library/library23k
```

```sh
python3 scripts/screens/readme/films.py ~/rosier-bench/readme-library ~/rosier-bench/readme-library/library23k/sources
```

The folders alpha, animals, books, comics, landscapes, oneshots-4k, owls, phone, space, trip and turtles hold the pictures listed under "Sample library" in CREDITS.md; they are not downloaded by a script.

## 2. Put the library together

The library is copied to a folder whose path shows nothing private, since rosier shows the library's name and the info panel its path:

```sh
python3 scripts/screens/readme/library.py ~/rosier-bench/readme-library /tmp/Pictures
```

```sh
cp -r ~/rosier-bench/readme-library/library23k/photos23k /tmp/Photos
```

## 3. Take the pictures

Build rosier with the devtools feature:

```sh
cargo build --release --features devtools
```

A recording keeps its raw frames in capture.sh's temporary folder, about 150 MB a second, so point TMPDIR at a disk with room:

```sh
mkdir -p ~/rosier-bench/readme-out/tmp
```

```sh
export TMPDIR=~/rosier-bench/readme-out/tmp
```

Every flow but library-23k runs over /tmp/Pictures (`setsid -w` keeps the shell waiting for it):

```sh
ROSIER_SCREENS_FRAMES=1 ROSIER_SCREENS_LIB=/tmp/Pictures ROSIER_SCREENS_FLOWS=scripts/screens/readme setsid -w scripts/screens/capture.sh target/release/rosier ~/rosier-bench/readme-out/capture library library-light compare info picture-4k tour-library tour-owls video scenes comics comics-vertical slideshow pip library-video motion-photo filmstrip folders search tags book-flip recent privacy names organize stars
```

```sh
ROSIER_SCREENS_FRAMES=1 ROSIER_SCREENS_LIB=/tmp/Photos ROSIER_SCREENS_FLOWS=scripts/screens/readme setsid -w scripts/screens/capture.sh target/release/rosier ~/rosier-bench/readme-out/capture library-23k
```

## 4. Make the README's files

cut.py makes each file listed in [media.txt](media.txt) from the screenshots and recorded frames: stills become JPEG, recordings are cut (never sped up), cropped, captioned and saved as animated WebP.

```sh
python3 scripts/screens/readme/cut.py scripts/screens/readme/media.txt ~/rosier-bench/readme-out/capture docs/images
```

names.jpg and names-settings.jpg are parts of a window, cut from screenshots of names.flow at twice the density so that the text can be read.

stars.webp and organize.jpg are parts of a window too. stars.webp is each frame of stars.flow, kept with ROSIER_SCREENS_FRAMES=1, cut to the box from (640, 40) to (1040, 340) and shown for the frame's own duration. organize.jpg is organize.flow's shot cut to the box from (465, 385) to (1005, 700).

Look at every frame before committing: a wrong click, an empty pane or a thumbnail still loading means a flow needs another wait or another unrecorded pass.

## 5. The video wall

video-wall.webp is recorded over a library of its own, 113 clips cut from 31 videos on Wikimedia Commons:

```sh
python3 scripts/screens/readme/wall.py ~/rosier-bench/readme-library/wild ~/rosier-bench/promo/wall
```

Record it with wf-recorder at 60 frames a second, in a window of 1200x750 at twice the density. Set "Video thumbnails" to "Move them all" first. Use the smallest tiles, each in its own shape, and hide the sidebar. Drag the scrollbar down and back up without reaching the first or the last row, so that it ends where it began. The site has two more recordings of the same library, one for each way the thumbnails can play.

## 6. Make the Microsoft Store's files

The same capture makes the Store listing's screenshots (1440x900) and trailer (1920x1080, MP4 through ffmpeg) from [store.txt](store.txt). They are uploaded in Partner Center by hand, so keep them outside the repository:

```sh
python3 scripts/screens/readme/cut.py scripts/screens/readme/store.txt ~/rosier-bench/readme-out/capture ~/rosier-bench/readme-out/store
```
