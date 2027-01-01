---
title: What rosier does
description: Everything Rosier does with pictures, videos, comics, panes, the board and the library.
---

# What rosier does

## Panes

- Show 1, 2 or 4 panes. Each has its own folder, slideshow, shuffle, sound and mute.
- A picture fits, fills or stretches to its pane, or shows at actual size.
- Panes can zoom and pan together, and share settings and steps, when you ask for it.
- Turn a picture (Ctrl + R), mirror it (Shift + H) or see it in black and white. All three are in the menu that sets how a picture fits. rosier remembers the turn and the mirror for each picture, and never changes the file. Black and white ends when you go on to the next picture, video or book.
- An empty pane offers the folders and books you opened last.

## Board

G opens a board beside the library. Drag pictures, videos and books onto it, and they stay there while you look at other files.

- Put a picture anywhere and drag a corner to size it. Ctrl + click picks several, and so does a drag from empty space. Tidy up (A) lines them up in rows. With fewer than two picked, it does so with the whole board.
- Compare opens two to four picked pictures in the panes, and Back returns to the board. Look closer (Enter) shows one of them large.
- Sticky notes (N) come in five colors or as text alone. A note on a picture moves with it.
- Turn (R), mirror (Shift + H) or see in black and white (B) the pictures you pick on the board. The viewer still shows them as before.
- Videos play on the board, and comics and PDFs turn their pages there.
- Move the board to a window of its own to keep it above other apps. Drag it back to the right edge of the main window to put it beside the library again. On Wayland, use the button for that.
- The padlock (Z) keeps everything in place.
- You can keep several boards. rosier saves them as you go and brings them back as you left them.
- Paste a copied picture on the board with Ctrl+V, or drop files and folders from the file manager. Files that are not in your library are copied to the board's own folder, which you can open from the board's menu. They stay there when you take them off or delete the board.
- A picture from your library is not copied. If its file is gone, the board shows an empty frame until it is back or you point to it.
- Boards in the sidebar shows each one as you laid it out. Click it to open it beside the list.
- Private mode has an empty board of its own, which is gone when the mode ends.

## Pictures

| | |
|:--|:--|
| Everyday | JPEG (.jpg, .jpeg, .jfif, .jpe), PNG, APNG, GIF, WebP, BMP, TIFF, SVG |
| Newer | AVIF, HEIC, JPEG XL, JPEG 2000 |
| Camera RAW | CR2, CR3, NEF, NRW, ARW, DNG, ORF, RW2, RAF, PEF, SRW (the preview the camera stored) |
| Graphics and games | PSD, Krita (.kra), OpenRaster (.ora), CLIP STUDIO PAINT (.clip), TGA, ICO, QOI, DDS (DXT1, DXT3, DXT5) |
| High dynamic range | OpenEXR, Radiance HDR |
| Netpbm | PBM, PGM, PPM, PNM, PAM, PFM |

- GIF, WebP and PNG animations play. They pause, seek, change speed and step frame by frame like a video.
- Embedded color profiles (Display P3, Adobe RGB) are shown as meant. OpenEXR, Radiance HDR and HDR pictures (PQ, HLG) are tone-mapped.
- AVIF and HEIC are read through libmpv, as videos are.
- The info panel shows the histogram, and the prompt of AI-generated pictures (AUTOMATIC1111, Forge, ComfyUI, NovelAI, SwarmUI, Fooocus, InvokeAI). A NovelAI prompt is also found in the pixels of a PNG that lost its text. The model, LoRAs, seed and other settings have a line each. Click the file name, the path, a prompt or a setting to copy it. Click the heading of the histogram to close it. Prompts in animated WebP files, in MP4 and WebM videos from ComfyUI and in pictures from EasyDiffusion are read too.
- Krita, OpenRaster and CLIP STUDIO PAINT files show the finished picture saved in them, not their layers. A .clip file of a large canvas holds a smaller copy, so it looks soft when you zoom in.
- O marks clipped highlights and shadows.
- Sharpen when enlarged, in the fit menu and the settings, makes a photo smaller than the screen less blurry. Zoomed in by hand to twice its size or more, a picture still shows its own pixels.

## Books

| | |
|:--|:--|
| Comic archives | ZIP, CBZ, RAR, CBR, 7z, CB7, TAR, CBT (one file may hold several volumes) |
| Other books | PDF, picture EPUB, a folder of scans |
| Pages | JPEG, PNG, GIF, WebP, BMP, TIFF (.tif), AVIF, JPEG XL |

- Read one page, two side by side, or one long column. Pages go right to left or left to right.
- A comic with a ComicInfo.xml, an EPUB and a PDF open in the direction they say. The pages that a ComicInfo.xml or an EPUB leaves alone in a spread stand alone. Shift+B pairs one anyway, unless it is wide. The info panel shows its series, title, authors and summary.
- Crop margins, in the book menu, shows pages without the plain border around them. rosier remembers it for each book. The switch in the settings is for the books you haven't chosen for, and for folders read as books.
- Pick a page in the filmstrip to go straight to it. Right-click one to skip it when you turn pages. It stays in the filmstrip, dark, and the file is not changed.
- A PDF or a picture EPUB with a table of contents has a list mark before the page number. Click it to go to a chapter.
- Sharpen when enlarged has its own switch for comics and uses ArtCNN, a small neural network, to keep the lines sharp. The page shows at once, and the sharper one takes its place a moment later.
- Hold the right mouse button or X to magnify small lettering. This works on photos too.
- Rest the pointer on a book's tile to flip through its pages.
- A check marks the comics, EPUBs and PDFs you have finished.

## Videos

- MP4, MKV, MOV, WebM, AVI, M4V, MPEG-TS (.ts, .m2ts, .mts), MPEG, 3GP, Ogg, WMV and FLV, played by libmpv.
- Play at 0.25× to 4×, or step frame by frame.
- Choose audio tracks, subtitles and chapters. A subtitle file beside the video with the same name (`film.srt`, `film.ja.ass`) is among them.
- Turn the volume up to 150% for quiet videos.
- A-B repeats a part, and rosier remembers it for each video.
- Scenes plays your A-B loops, the parts of videos you watch most, or both, one after another, as if they were one video. Choose which on the Library page of the settings. The sidebar then has the scenes of the whole library and of each folder. PgUp and PgDn go from scene to scene, and Enter goes on with the video itself.

## 360° and VR180

- Look around in 360° and 180° pictures and videos on a flat screen. Drag to turn, and use Ctrl + wheel to see closer.
- 3D files (side by side, top and bottom) show one eye.
- Photo Sphere pictures and videos named for VR players (`_180_LR`, `_360_TB`) open this way. V switches it.

## Library

- Search narrows the tiles as you type. It doesn't mind hiragana or katakana, hyphens or spaces. `owl|fox` finds either word, `sd*xl` finds "sdxl" as well as "sd_base_xl", `-draft` leaves files out, and `.png` finds an extension. With a switch in the settings, it looks in the prompts of AI-generated pictures too, and finds them by model, LoRA or seed. `model:xl`, `steps:20-30` and `size:832x1216` look in that setting alone. `lora:detail`, `seed:12345`, `cfg:7` and `sampler:euler` work the same way.
- Keep a search under a name with the bookmark in the search box, together with the filters for kind and shape. The empty box lists the ones you kept.
- Show photos, videos or books alone, and only the tall, wide or square ones. The two buttons over the lists open the choices.
- Sort by name, date taken, date modified or size. Click the button again to turn the order round.
- Sorted by date, the year and month show beside the scrollbar while you scroll.
- A photo saved as RAW and JPEG is one tile, and so is a burst of three or more photos. The viewer shows the JPEG of a pair and every photo of a burst. The Library page of the settings turns either off.
- Tiles are square, or keep the picture's shape and pack into rows.
- Choose several files with Ctrl + click and Shift + click. The bar under the library then gives them all stars, a favorite mark or tags, or hides them.
- Make tags of your own in the sidebar, or with T for the files you chose. In the viewer, T or the tag button beside the star is for the file on screen. A click on a tag in the sidebar shows its files, and the × at the end of its row deletes the tag. rosier keeps tags in its database and never writes them into the files.
- Give files a favorite mark or 1 to 5 stars, and hide folders and files. In the viewer, Delete hides the one on screen and goes on to the next.
- Point at a tile for five stars at its bottom left, with the heart at its bottom right. The stars light up to the one under the pointer. Click the fourth to give the file four stars, and click the fourth again to take them away.
- New files appear while rosier runs, and the arrow keys in the viewer reach them too while the library still shows the list you opened. You can drag and drop files and folders in. Drop several files at once and the arrow keys go through those alone.

## Sidebar

- Your boards, favorites and rated files are at the top, then what you have not finished, then folders and tags. Hidden folders and files are at its foot.
- Folders open and close as a tree, library folders included.
- Folders can have colors, red to gray and several at once. On macOS these are Finder tags, read and written.
- Right-click a folder to open it in Finder, File Explorer or the file manager.
- Drag the edge to change the width.

## Where you left off

rosier comes back to the same panes and library view. Videos and books open where you stopped, and Continue watching lists them. The × on a tile takes it off that list. One you stopped near its start or end starts over.

Not finished lists every video and book you haven't seen to the end, including those you never opened. A finished one has a check on its tile. Click the check to put it back on the list.

## Speed and memory

- rosier decodes the next picture before you go to it, so it shows at once.
- If your PC is short of memory, pick Less memory on the General page of the settings. Going to the next picture and filling the library then take longer. Only a few videos play in the library at once, and the others take turns.
- From a hard disk rosier reads one file at a time, which is faster there than several at once. It can tell a hard disk on Linux and Windows.

## Looks and languages

- The library follows the system's light or dark setting, or the one you pick in the settings. The viewer stays dark.
- In the settings (Ctrl+,) you can change the language, where rosier starts, where its window opens, what the wheel does over a picture, how large the filmstrip and the magnifier are, and how a new book opens. The filmstrip can be turned off, and an empty pane then stays empty. So can the frames over the seek bar of a video.
- Under Organize on the Library page, favorites, stars, tags, the color tags of folders and boards can each be turned off. One that is off leaves the tiles, the bars, the sidebar, the menus, the keys and the list of shortcuts. What your files have stays. You can also have all the videos and books on screen move in the library, or none. Large videos take turns when there are too many for your PC. The privacy policy and the licenses of the libraries rosier is built with are there too.
- Q covers the window with a picture and stops what plays. Pick one of the five that come with rosier or one of your own under Privacy in the settings. rosier keeps a copy of yours, and deletes it the next time you lock or start rosier after the original is gone. You can add a password. rosier can also lock by itself after 1, 5, 10, 15 or 30 minutes without the keyboard or the mouse. It doesn't while a video or a slideshow plays. To get rid of a forgotten one, close rosier and delete the `lock` file next to the database that `rosier info` shows. Your library stays.
- Blur the thumbnails, also under Privacy, keeps the library's thumbnails blurred until you open the file. The slider beside it sets how strong the blur is.
- File names and folder names can be hidden too, each on its own, under Privacy. A tile then shows only the size, and the window's title only the place in the list. Folders have numbers, and the one under the pointer shows its name. The info panel (I) still has both.
- 11 languages, following the system: English, 日本語, 简体中文, 繁體中文, 한국어, Español, Português, Français, Deutsch, Italiano, Русский.
