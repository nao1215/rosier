# Changelog

All notable changes to this project are documented in this file.
The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- The Library page of the settings can turn off favorites, stars, tags, the color tags of folders and boards, one by one. One that is off leaves the tiles, the bars, the sidebar, the menus, the keys and the list of shortcuts. What your files have stays, and comes back when you turn it on again (#519).
- Point at a tile to see five stars at its bottom left. They light up to the one under the pointer, as in the bar of chosen files and on the player's bar, and a click on the fourth gives the file four stars. Click the fourth again to take them away. The stars a file has stay in the same place. A tile narrower than 130 pixels has no room for the five, and shows how many it has at its bottom left (#548).
- Space moves a page down the library and Shift + Space a page up, as in a web browser. Held, it keeps going.
- The wheel over the sliders of the tile size, the filmstrip, the magnifier and the blur moves them, as it moves the seek bar and the volume.
- The window opens where you closed it, at the same size, and maximized if it was. One closed in full screen comes back maximized, and one that is no longer on a screen opens in the middle. On Wayland, where an app cannot place its window, only the size comes back. The General page can have it open in the middle every time (#518).
- The Viewer page can turn off the frames over the seek bar of a video. The bar then shows the time alone (#520).
- `rosier init` creates an empty library at `ROSIER_DB` or the default path. `rosier-server` has `info`, `init` and `migrate` for the same library (#563).

### Changed

- A tile's marks go stars, heart, tag, as on the bar. The tag opens the tag list over that tile and tags only its file. A file with a tag keeps its tag in sight, filled, as a favorite keeps its heart.
- The viewer's bar has the same order, with an eye after the tag that hides the file on screen.
- On a tile the heart is at the bottom right, under the eye, and the name and size are over the stars, or at the bottom when the stars are off. Under the pointer the heart shows what a click does, filled on a file that is not a favorite and an outline on one that is.
- The settings show each choice as a card with a drawing of how it looks, on every page as on General, in muted colors so that the words read easily. The settings window is larger.
- With the filmstrip turned off, an empty pane stays empty, without the row of what you opened last (#521).
- The back button of the player's bar goes to the start of the video first. Pressed again within 1.5 seconds of the start, it goes to the one before.
- A video you step to, with the back or next button, the keys or the slideshow, plays from its beginning. Only one you pick in the library goes on where you left it.
- A video pressed in the library starts opening as the mouse button goes down, not once it is let go.
- A video opened from the library stays in its tile until its first frame comes, and that frame grows from the tile to the pane as the thumbnail fades out. The thumbnail is never shown large, and with blurred thumbnails it is not shown at all. The pane used to stay black until the first frame.
- A library named by `ROSIER_DB` that does not exist is no longer created on the spot. rosier says so and `rosier init` creates it. The default library is still created on the first start (#563).
- The first start after updating upgrades the library once, under a lock, and keeps a copy of it beside it as `rosier-before-v1-*.bak`. A library with private folders or tags is copied to a temporary database instead and not kept. A library from a newer rosier is refused before anything is written (#563).

### Fixed

- A video you step to and leave after a few seconds keeps where you had left it, and stays on Continue watching. Passing through it used to start its place over.
- Stars, favorites and tags given in private mode to a file you only look at, reached with the arrows, stay out of the library when you add its folder later.
- A tag made and deleted in private mode, then made again outside it, comes back with the session like any other.
- Choosing video tiles with Ctrl or Shift no longer starts a player for each one.
- rosier opens a picture it is given even when the folder of its library cannot be looked into. It says why the library is empty.
- A video opened from the library no longer shows the picture you saw before it while its first frame loads.
- After Page Down, the tile that comes under the pointer shows its name, size, heart and tag, not its stars alone.
- A folder added in private mode goes with private mode, also when you pick it in the folder dialog. It used to stay in the library after private mode ended.
- Erasing history in private mode, such as taking a file off the list to continue, stays erased after a restart.
- A change of the library counts as saved only when it was written. A failed write used to count as saved unless the database refused it.
- A note shown again stays for its full time. The timer of the note before used to take it away early.
- A tag made in private mode is no longer the list the next start opens, as the tag is gone by then.
- A kept search renamed in private mode keeps its name. Private mode kept the new one.
- A pane on the list of stars, favorites or a tag goes to the folder of its file when you turn that off, also after a restart and when panes come back from the board. It stayed on the list.
- Turning favorites, stars, tags or boards on or off no longer reads the color tags of every folder again.
- With boards turned off, Rosier no longer reads the list of boards, and a file still on its way to the board goes nowhere.
- When two Rosier windows save their settings at the same moment, both changes stay. One of them could be lost.
- Quitting while another program holds the database no longer drops the stars, tags, bookmarks and board changes that wait to be saved. Rosier tries again until just before it closes; it tried once, and what failed was lost with everything after it.
- A check of the lock screen picture at the start no longer deletes a new one that another Rosier window picked meanwhile.
- A setting changed in private mode no longer puts back the panes and the window place that another Rosier window saved meanwhile.
- Stars, a heart or a turn given in private mode to a picture from outside the library no longer reach the library when you open it again outside private mode and add its folder. A turn another window saved for it meanwhile stays.
- A picture from outside the library that you turned and turned back is saved upright when you add its folder, and one you only opened keeps the turn the library has.
- The place of the board window and whether it stands beside the library are taken together from another Rosier window, not one from each.
- With two Rosier windows on one library, a scan that began before a video was written over no longer takes away where you were in the new one. Nor does the older window save an older place over one you reached later in the other.
- The question whether to remove a folder no longer removes it when another window removed it and added it again meanwhile.
- Stars and tags given to a file you opened from outside the library do not go to another file that has its name when you add the folder.
- Stars, hearts, tags, turns and bookmarks you gave a file in private mode no longer stay with it when you add its folder to the library. A turn you gave a file outside private mode now does, as stars do.
- After you open a file whose name starts with a dot by itself, it no longer shows in the grid of its folder with subfolders, or in the row of recently opened folders and the pane that opens from there.
- A picture renamed while the board still reads it, or by a scan of another window, keeps its new name on the board.
- A picture you put on the board while another Rosier window finds it renamed is saved by its new name. It kept the old name, which no file has by then.
- Ctrl + Z after Delete no longer shows another hidden file that got the name of the deleted one.
- When another book gets the name of one you renamed, each keeps its own bookmarks.
- Settings you change while the library is still loading stay when you quit before it is there.
- A page of a comic on the board does not get the shape of the next one when you turn back at once.
- A video that is still being written keeps saving where you are when it grows twice in a row.
- The names of files in a folder you added in private mode no longer stay in the database file after Rosier forgets the folder. What an earlier version left there is removed about a minute after the start.
- Stars, tags and favorites that wait to be saved while another program holds the database are saved also when their file is renamed and edited by then.
- In vertical scroll with two pages side by side, Shift + B pressed twice puts the pages back also when the book says that two pages in a row stand alone.
- Shift + G while the next picture loads puts the one on screen on the board. It put nothing there. In the library it no longer takes a tile you scrolled away from.
- D in vertical scroll no longer bookmarks or unbookmarks a page before you can see it.
- Stars, favorites and Delete no longer go to a picture that cannot be read when only the one beside it shows in vertical scroll.
- Ctrl + Z puts a hidden file back in its place also when a file before it is gone by then, and a tall picture opened after a video comes back where you had scrolled to.
- When you hide a picture in one pane, another pane with two pages side by side in vertical scroll stays on its pages.
- The question before a folder leaves the library closes when that folder is gone. It could remove another folder that got its number.
- The edges of the sidebar and of the board beside the library go all the way to where you let go of them.
- In the row of what you opened last, the keys stay on the item you chose when another one goes away.
- Making several photos favorites at once includes the RAW file of a photo that already was one.
- The player bar takes the colors of the last frame when you turn or seek a paused video.
- A picture that fades in does so to its end in picture in picture while the main window shows the library.
- A video or comic that cannot be opened on a network share that is gone no longer freezes the window.
- What you watch of a video while the library is read again counts for the most watched scenes.
- A bookmark, turn, crop or book view set just before the file is renamed goes along to the new name.
- When two Rosier windows use one library, each keeps the favorites, hidden files, hidden folders, settings and boards that the other one changed meanwhile.
- A file moved to another folder of its drive while the drive was out keeps its stars and tags.
- A picture that is cut short while the board copies it is no longer kept as if it were whole.
- In an EPUB, a page whose picture has a ">" in its description is no longer missing.
- A video that is still being copied when you open it plays once the copy is done. It could go on saying that it cannot be shown.
- A bookmark or turn given to a file just before it was deleted does not go to another file that gets its name.
- On a slow disk the window no longer stands still while Rosier reads which boards there are.
- While another program holds the database, stars, bookmarks and tags you just gave stay when the library is read again. They could go from the screen until the next read.
- Where you were in a video and its A-B loop no longer go to another video that was written over it while the library was read.
- Where you were in a video or book stays when its file is away for a moment just after, as while another program writes it anew.
- When another Rosier window finds a video moved and then written over, what you watched of the old one no longer shows for the new one.
- The grid with rows of even width lays out a video in its own shape when you change the filter while its size is being read.
- Hiding a file that Rosier leaves out of the library, such as one whose name starts with a dot, no longer changes the number beside its folder.
- A pane opened from a search or from only wide, tall or square files takes in new ones that fit, also once the library shows something else.
- Favorites you take out or add while their pane is away are in the order of the list when it comes back.
- When you make a photo a favorite, its RAW file joins a pane that goes through RAW favorites.
- A hidden picture you opened from outside stays in the list of its pane when it is renamed.
- When a folder is renamed and gets a new file at once, a pane that goes through it has the new file too.
- Shuffled favorites shown two by two keep their order when you add one.
- When you delete a JPEG while its pane is shuffled, the way back goes to its RAW file.
- A pane lent to the board keeps its own order when new files come in.
- A picture whose prompt has a word you searched away leaves the pane, also when new files came in before the prompts were listed.
- When a pane goes through your favorites and has a RAW file alone, making its JPEG a favorite too puts that in its place. It had both. Take the JPEG out again and the RAW file is back.
- When you take several favorites out at once, a pane that was on one of them goes on to the next. It could leave one out.
- A pane that goes through a folder you rename has its new files also when you open a file from elsewhere at that moment.
- After you skip a page of a comic in vertical scroll, the page that moves up is read. It could stay empty until you scrolled.
- A video that ends as you lock the window, or while it is paused, stays at its end. It went on to the next file behind the lock.
- A folder you drop in private mode from a drive that wakes slowly is no longer added once you have left private mode, also if you turned it on again by then.
- What you searched for in private mode does not come back after a restart, also when you open the picture after you left the mode.
- Shift + G right after a jump in a comic, or in a folder shown side by side, no longer puts pages on the board that you have not seen yet.
- On X11, holding R, H or Ctrl + V on the board does it once. It repeated for as long as the key was down.
- When there is no preview for a place on the seek bar, the one of another place no longer stays there.
- On a slow or busy disk, turning pages no longer waits for the session to be written.
- After a restart, a pane that goes through a search in prompts has the pictures found by their prompt alone again, also when the search box is empty.
- A video finished in another Rosier window stays finished when you go on in it here.
- A favorite you take out and add again while the library is read stays at the end of the list.
- New files that come in while the library is read show even if that read fails.
- A folder you took out no longer comes back for a moment when a scan of it ends late.
- After you take out a folder, nothing more is saved about it while its files still show. A folder you added in private mode could leave its path in the database that way.
- After you set the clock back, the wait after wrong passwords ends after 30 seconds, and the search you used last stays first.
- The sidebar scrolls along at once when you go through its folders with the keys. It stayed behind until the next key or move of the pointer.
- When you go on to the next password box with Tab, the one before no longer keeps its cursor.
- Move a paused video back to its very start, and it begins there the next time. It went on from the earlier place before.
- Undoing a hide no longer saves the place where you left a video in private mode, whether you left that mode before the hide or after it.
- When another file replaces the video that is open, the preview over the seek bar no longer shows frames of the new file. If you leave a scene of that video, the new file starts from its beginning.
- Rosier keeps your place again in a file that replaced a video or book you had taken off Continue watching.
- When you open a folder again, a picture renamed since comes in its new order.
- Renaming a comic while you compare one of its pages no longer makes Rosier note that page as the place where you stopped reading.
- End goes to the last page even after you looked at a skipped page.
- Switching between single pages and spreads keeps the half of a wide page you were reading on screen.
- Pressing Shift + B twice on the cover or a wide page puts the pairs back.
- Shift + G in vertical scroll puts both pictures of a row on the board.
- When files are added or removed several times in quick succession, the library keeps its scroll position and the arrow keys go on from the selected file.
- The note over a picture no longer disappears when a file is added before it in the library.
- After a restart, S on the picture that came back starts the slideshow. It stayed on that picture before.
- If you rename a picture or video while Rosier is closed, its pane comes back on it and not on the next file.
- If another video took the name of the one you had open when you quit, it starts from its beginning and keeps its own place.
- A comic left on the second half of a wide page opens there after a restart.
- When stars given in the library change the order, the open panes go on in the new order once you open a picture again.
- A picture you hid stays hidden when you hide its folder and show it again.
- A pane keeps to the list it was opened from, whatever the library shows since. New files come in only if they belong to that list, and a RAW file no longer enters a search for JPEG files when its JPEG is deleted.
- After a restart, each pane goes through the list it was opened from again, with its filter, its order and what you searched for.
- A new photo takes its place by date taken in the open panes too, once that date is read.
- A new picture whose prompt has a word you excluded from the search leaves the open panes once its prompt is read.
- A picture you hide in the library no longer comes up in picture in picture or in the other panes, and undoing a hide there puts the file back in its place.
- A long note, or one written on a small or partly covered picture, moves with its picture on the board.
- A note keeps its place on a picture of the board when you turn a comic to a page of another shape or accept a changed file.
- On the board, the arrows of a comic follow the reading direction the comic itself says.
- Show in library finds a picture of the board that is hidden in the library.
- After you send tiles to the board, choosing with Shift starts from the selected tile again.
- The info panel shows the details of the first picture when you switch to two pages.
- In shuffle, Left after Home, End or a click in the filmstrip goes back to the picture you came from.
- A paused video taken to its beginning by Page Up or by an A-B loop starts there the next time.
- Pressing B on a video no longer turns off its A-B loop or resets its tracks.
- A favorite taken out and put back has the same place in a pane of favorites as in the library.
- Undoing a hide also puts the file back in the panes that wait while you compare pictures of the board.
- The motion of a photo you turned or mirrored is turned or mirrored too.
- With an empty pane waiting for a picture, picture in picture points at that pane.
- Changing the reading direction leaves a comic on the half of the page you were reading, also in the other panes that have it open.
- LIVE on a picture you zoomed in shows its motion.
- The speed menu of an animation no longer opens again by itself on the next one.
- When an empty pane gets narrower, the recently opened item you chose with the keys stays in sight.
- Pages of a recently opened comic flip under the pointer again after a new file comes in.
- A tag you rename after private mode is still the open list after a restart.
- A comic taken off Continue watching on a tall last page is marked finished once you scroll to its end.
- Opening two very large TIFF or JPEG XL pictures side by side no longer risks leaving them, and pictures opened after them, loading forever.
- Rosier keeps your place in a book or video while new files come into the library. Before, a book could open at an earlier page after a restart.

## [0.27.0] - 2026-12-30

### Added

- The viewer's bar has a tag button beside the star. It opens the list of tags for the picture, video or book on screen, and T does the same.
- An × at the end of a tag's row deletes it, in the sidebar and in the list of tags. The first click asks, the second deletes.
- Scenes can be made of A-B loops only, of the parts watched often only, or of both. The setting is on the Library page. If you had scenes on, both stay on.
- `owl|fox` in the search box finds files with either word, and `-owl|fox` leaves both out. It works in a setting too, as in `model:sdxl|pony` or `steps:20-30|50`.
- `*` within a word of the search stands for any letters, so `sd*xl` finds "sdxl" and "sd_xl_base". `beach*.jpg` looks in the extension as well (#505).
- On Windows, `winget install Rosier --source msstore` installs the Microsoft Store version from a terminal (#271). The README and rosierviewer.com show the command beside the Store and Scoop.

### Changed

- What you do to the files you chose is in the bar under the library. It takes the place of the sort order while files are chosen, and the tiles stay where they are. It was in the title bar, off center.
- Every file you chose has a frame. Only the last one had it, which was hard to see with blurred thumbnails.

### Fixed

- Ctrl + click on a second file keeps the first one, the one with the frame, among those chosen.
- On Linux, another program on the same computer can no longer stop Rosier's file dialogs or its support for screen readers, or let the computer sleep during a video (RUSTSEC-2026-0724).

## [0.26.0] - 2026-12-29

### Added

- Stars, favorites and hiding go to all the files you choose in the library with Ctrl (Command on macOS) + click and Shift + click. A row over the tiles has buttons for them, and Ctrl+1 to 5 and F do the same.
- Scenes play your A-B loops and the parts of videos you watch most, one after another, as if they were one video. Turn them on in the settings, on the Library page. The sidebar then lists the scenes of the whole library and of each folder. The seek bar goes over all of them, PgUp and PgDn go from scene to scene, and Enter goes on with the video itself.
- Tags of your own. Make one in the sidebar, or with "Tags" in the row over the tiles. T opens the same list for the selected file. A click on a tag in the sidebar shows its files, and a right-click renames or deletes it. Tags are kept in Rosier's database and never written into the files.
- Keep a search under a name with the bookmark in the search box, together with the filters for kind and orientation. The empty search box lists the ones you kept, the last used first, and typing part of a name finds one. It shows the files that match now.
- Search finds a generated picture by its model, LoRA or seed too, while the prompts are searched. `model:`, `lora:`, `seed:`, `steps:`, `cfg:`, `sampler:` and `size:` look in one setting, as in `model:xl`, `steps:20-30` or `size:832x1216`. `-model:xl` leaves pictures out. The first search after the update reads the prompts again.
- The info panel and search read the prompt and settings in animated WebP files and in MP4 and WebM videos from ComfyUI, those of the VideoHelperSuite nodes among them, and in PNG, JPEG and WebP files from EasyDiffusion. The info panel also shows the size a picture was generated at.

### Changed

- The accent color is blue. It was pink. The heart of a favorite is red.
- The list of shortcuts groups the keys by what they are for, such as moving, marks and the board. It has two or three columns where the window is wide enough.
- The sidebar lists your boards, favorites and rated files first, then what you have not finished. Hidden files are at its foot, under the hidden folders.

### Fixed

- A file or folder you rename or move within a library folder keeps its stars, favorite, bookmarks, reading place and turn. A picture or folder you hid stays hidden. It counted as new before, and still does when another file has the same name, size and time and Rosier cannot tell which one moved.
- The library, the viewer and your boards stay with a folder that is renamed while they show it.
- Ctrl+Z after Delete brings a video back where it was, with its loop and its tracks.
- Looking at a folder in private mode no longer deletes the bookmarks, turns and book settings it had from when it was in the library.
- A file you move to a place where another file of the same name used to be keeps its stars, tags and loop.
- Stars, tags and loops are saved even if another Rosier on the same library finds at that moment that the file has moved. A loop no longer goes to another video saved over the one it was set in.
- The numbers in the sidebar leave out a file as soon as you hide it.
- Tags and searches made in two copies of Rosier at once no longer replace each other, and a tag made in private mode does not show in the other copy.
- A comic split into RAR volumes no longer takes in the pages of a volume from another set.
- The info panel no longer shows ComfyUI's workflow of a WebP file as the name of a camera.
- Stars given to a JPEG in a burst that a search found without its RAW file no longer go to the RAW file too.
- A picture opened again from the rated ones goes through those rated now, not those of the time before.
- A hidden picture you make a favorite no longer shows in a pane that goes through the favorites.
- Favorites opened with only wide or tall pictures shown stay that way after a restart.
- A comic taken off Continue on the first half of its last wide page counts as read once you turn to the other half.
- The list of bookmarks and the table of contents number the pages as the counter does when wide pages are split.
- Locking pauses the videos of panes that are not on screen as well.
- Two files opened one after the other from the same folder both stay in it, and the second one stays on screen.
- Of two files you choose one after the other for a missing picture on a board, the last one is used.
- A comic opens when it is renamed in case only just as you open it, and a bookmark's small picture is of the comic as it is now.
- On Linux with X11, holding Delete hides one picture and not one after another. Holding Q locks and no longer unlocks again.
- Zooming with two fingers on a touchpad and Ctrl held goes by how far they move. Small moves zoomed far too fast. The size of the tiles does the same.
- What you scroll over one pane with a touchpad no longer counts for the next pane, the volume or the seek bar.
- `0` shows a very small or a very long picture at its actual size.
- The size, volume and seek sliders end where you let go, also after a quick drag. A seek bar you hold no longer seeks in the next video.
- The slideshow interval stops changing when you leave the viewer while its button is held.
- With the board beside the library in a small window, the sidebar gives way so that tiles stay in reach.
- The only page of the only comic in a folder keeps its zoom when you press Page Down.
- Ctrl+R and Shift+H work while the fit menu that shows them is open.
- Space in picture in picture no longer starts a slideshow in an empty pane, and held down it plays or pauses once.
- The speed and track menus close with the video, and do not come back with the next one.
- The filmstrip numbers the pages as the counter does when wide pages are split.
- Speeds and percentages have the decimal comma in the languages that use one.
- `rosier scan` leaves out a folder that private mode left behind when Rosier was killed.
- `rosier add` names the folder it cannot find, and exits with 4 when Rosier is running whatever else is wrong. `rosier remove --dry-run` also counts the files hidden one by one. A command whose output nobody reads to the end no longer reports a crash.

## [0.25.2] - 2026-12-29

### Fixed

- The first picture you open after a start, and the one Rosier comes back to, is as sharp as the window. In a window wider than about 1,600 pixels it was read at 1,280 and stayed blurred until you zoomed or resized.
- With Actual size or Fill chosen, the next picture is as sharp as the one you chose it on.
- A paused video, a comic you zoomed in on, and a comic that flips under the pointer in the library stay sharp when the window or the tiles get larger.
- In vertical scroll, a smaller window keeps the place in the page. After End it could leave the pane black.
- In vertical scroll, going straight to a short last page no longer leaves a gap under it.
- Back in the library, the picture you saw last is in view even if you made the window shorter meanwhile.
- A picture you open from the file manager shows in the column or the spreads its folder is set to. Before, only the next one did.
- Picture in picture opened right after a start shows a comic in its column and turns its pages.
- A picture you turn while the viewer is still reading it ahead is shown turned.
- Transparent parts of an AVIF or HEIC picture show the checkerboard, as in other pictures.
- A comic whose cover is transparent keeps the same tile after a restart.
- An EPUB whose chapters each hold several pages in one document shows all of them. A bookmark you set in one before may now be on an earlier page.
- A Canon CR3 photo taken upright is shown upright when its preview does not say so.
- A turned PNG in a comic no longer counts as a wide page, which cut it in half.
- An animated WebP of 60 frames a second plays at its own speed. It played at 10.
- A comic in several RAR volumes keeps its stars, bookmarks and page when you move it back into the library and open it at once, and its page when its folder is renamed in case only on Windows or macOS.
- Searching finds the prompt of a PNG saved again by a program that writes it after the picture. Pictures already in the library are looked at again when they change.
- The blurred backdrop of the library follows a picture that is written over.
- A pane at actual size stays there when another pane shares its volume or interval with it.
- A video that is still being copied keeps its place when you close the other panes just after opening it.
- `rosier list` works on a library made by an older version before Rosier itself has opened it.
- On Windows, the ZIP plays videos and shows HEIC and AVIF pictures on a PC whose graphics driver has no Vulkan. The Microsoft Store version did already.
- Pictures in the Windows Recycle Bin are no longer in the library when you add a whole drive.
- On Windows and macOS, adding a folder again after you renamed it in case only no longer puts it in the library twice, with the pictures you hid in view.
- Pictures that OneDrive or iCloud keeps online only are not downloaded to read their dates, sizes and prompts. They still are when their tile comes into view or you open them.
- On Windows, a folder on a network drive is watched again after the connection was lost for a moment.
- On Windows, a tile dragged to a board on a screen with another scale lands where you let go of it.
- A folder you hide while Rosier checks the library's folders stays hidden.
- A file you drop in private mode no longer opens after you have left the mode, which it did if the disk was slow to answer.
- The small picture over the seek bar of a paused video follows the pointer to where it stops.
- The info panel shows the details of a picture that was written over while you read its folder in vertical scroll.

### Changed

- Zooming in on a photo reads it once more and not twice. For a photo of 24 megapixels that is about 96 MB less while it is read.
- The window no longer stands still on a slow or sleeping drive when you drop files on it, turn a photo, open a panorama or a file that cannot be opened, or search while a board looks at its pictures.
- A folder you add shows as soon as it has been read. It waited until every other folder of the library was checked.
- A board with many pictures draws faster beside the library, and so does a long folder in vertical scroll.
- A video in picture in picture takes much less memory while the main window is minimized. Each frame was kept for five seconds.
- Ten seconds after you go back to the library, Rosier lets go of the pictures it had ready in the viewer. They are up to three for each pane.

## [0.25.1] - 2026-12-29

### Fixed

- Blur thumbnails also blurs the small pictures of your boards, in the sidebar's list and in the board's menu.
- After a start, the list of boards no longer shows a picture from a folder you removed from the library.
- The log no longer names files seen in private mode or keys typed into a text box.
- A video that plays on the board keeps rosier from locking, as one in the viewer does.
- A video compared to its end keeps the place where you stopped watching it.
- Show in library selects the right tile when the picture is in a burst and a search was on.
- When the same animation is in two panes, turning or mirroring it in one leaves the other at the frame where you paused it.
- A comic in several RAR volumes is copied to a board once, even when it is dropped again before the first copy is done.
- A folder you dropped in private mode and drop again after leaving it stays in the library, with the stars and bookmarks you gave it since.
- Stars and favorites given to a photo you only looked at go with it when you add its folder to the library.
- Stepping back from the first page of a book to the end of the one before no longer clears where you were in that one.
- A picture you hid no longer comes up when you open the tile beside it again.
- Rating a JPEG that a search found without its RAW file leaves the stars of the RAW file alone.
- Favorites opened with a search on take in only new favorites that the search finds.
- A slideshow that ends with a comic stops on its last page when some pages are skipped.
- With settings in sync, turning shuffle on in one pane no longer resets the audio track, the subtitles and the A-B loop of a video in another.
- The magnifier shows the new picture when the file is written over while you hold it.

### Changed

- The library scrolls smoothly with thousands of folders in the sidebar, which now draws only those in view.
- Typing in the search box is faster in very large photo libraries.
- The list of boards takes much less memory, as its pictures are read at the size they are drawn.
- A very large photo you zoomed into lets go of its full-size copy about 10 seconds after you zoom out or go back to the library.

## [0.25.0] - 2026-12-29

### Added

- A board to lay pictures out on and compare them (#456). G opens it beside the library. Drag pictures, videos and books onto it, move them anywhere and size them by a corner. Sticky notes come in five colors or as text alone, and move with the picture they are on. Videos play on the board, and comics and PDFs turn their pages there.
- Pick two to four pictures on the board and press Compare to see them in the panes. Back returns to the board.
- The board can go to a window of its own, above other apps, and back. You can keep several boards, and rosier saves them as you go.
- Pictures can be mirrored and seen in black and white (#458). Both are in the menu that sets how a picture fits, next to the turn that only Ctrl + R did before. On the board they change the pictures you pick.
- Ctrl + click and Shift + click pick several tiles in the library, to drag them to the board together.
- You can paste copied pictures and files onto the board with Ctrl + V, and drop files and folders on it from a file manager (#462). Pictures that are not in your library are copied into a folder of the board, so they stay when you clean up your downloads. The board's menu opens that folder. Your own files are not moved, and rosier never deletes a picture from the folder.
- The accent color is blue. It was pink. The heart of a favorite is red.
- The sidebar lists your boards, each as a tile that shows how it is laid out (#464). Click one to open it.
- With nothing picked on the board, a Tidy up button lines up all of its pictures and shows them (#467). A does the same, or lines up only the picked ones.

### Changed

- The menus in the viewer's top bar have a small drawing on every line, and the chosen one is colored.
- The button for the sidebar is at the top right of the window, beside the one for the board.
- The info panel gives the settings of an AI-generated picture a line each (#422). They are the model, LoRAs, seed, steps, CFG and sampler, and a click copies a line. They used to be one block of text.
- The histogram in the info panel can be closed, and stays closed for every picture. It is in the same place in each now, as the camera's details moved below it.
- The info panel names the LoRAs of a ComfyUI picture, and a model that was loaded without a checkpoint, as Flux often is.

### Fixed

- A folder inside one you added in private mode stays, with its stars and bookmarks, if you add it to the library afterwards. It used to go with the outer folder when rosier quit.
- With two rosier windows open, a finished mark you take off in one no longer comes back when you read on in the other.
- With two windows open, bookmarks and stars stay with a file renamed in case only, on Windows and macOS.
- A folder added to the library in one window shows in the other after its next rescan. Stars given to its files there used to be lost.
- With two windows open, a book deleted and replaced by another of the same name starts without the old one's bookmarks in both.

## [0.24.0] - 2026-12-28

### Added

- PDFs and picture EPUBs with a table of contents show it above the page number (#407). Each chapter has its first page's picture, and a click goes there.
- You can skip pages you don't want to see again, such as ads (#404). Right-click a page in the filmstrip. It goes dark there and turning pages passes over it, while the pages around it still pair up. Click it to look at it, or right-click it to have it back. The book's file is not changed.
- Drop several files at once, or name them on the command line, and the arrow keys go through those alone (#440). They can be in different folders. One file still opens with its whole folder.
- On macOS you can open pictures, videos and books in rosier from Finder's "Open With" (#441). No file type's default app changes.

### Changed

- After you open a picture from the library, the arrow keys also reach files that arrive while you look (#435). The library has to show the same list still. They go to their place in the library's order, or to the end with shuffle on. You used to have to open a picture from the library again.
- A library full of moving video tiles stays smooth. The tiles play on while you scroll or change their size. They used to stop. In a library of 300 videos, with 8 threads, scrolling draws 60 frames a second, up from 38.
- When all videos in the library are set to move, those that come into view as you scroll are already moving. They used to wait until you stopped. If you scroll fast, they still do.
- A video tile starts to move from the picture it shows. It used to jump ahead first.
- A video plays in its tile at the size of the tile. A very wide one used to be blurred.
- Over the seek bar, the parts of a video you watched most are a smooth curve. They used to be steps.
- Moving video tiles take about a third less memory on Linux. With "Less memory" chosen in the settings, they take only about a third of that, because about six 1080p videos play at once and the others take turns.
- A picture you click in the library shows sooner. rosier starts to read it when the button goes down. In a test, a 12 MP JPEG showed 44 ms after the button was let go, down from 95 ms.
- In a window 2,560 pixels wide, a 12 MP JPEG is read in about a quarter less time.
- Large JPEGs and the previews in RAW files are decoded on several threads. With 8 of them, a 50 MP photo takes 26 ms, down from 106 ms. Progressive JPEGs still use one thread.
- Esc does nothing in the library now. It used to open the viewer again. Press Enter on the picture you came from to go back, with your panes, zoom and slideshow as you left them.

### Fixed

- When rosier starts in the library and you open a picture there, the other panes load too. They used to stay on "Loading".
- With picture in picture open, the next picture opens in the pane you choose. It used to go to an empty pane.
- Picture in picture closes with the main window, whichever way you close it.
- When the folder you are on in the sidebar is hidden or deleted, the keys move to a row you can see.
- A folder keeps its colors when only the case of its name changes.
- When a book is replaced, the small pictures of its bookmarks change too. One replaced while it opens shows its new pages.
- Skipping a page leaves another pane with the same book where it was.
- Seeking a video in private mode no longer changes the place it is kept at. Home in a book opened in private mode no longer puts it among the ones opened last.
- A video replaced while it plays starts from the beginning when its pane comes back. One renamed in case only still has its place kept.
- Page Up a few seconds into a chapter names the chapter it goes to. It named the one before.
- A picture dropped from a folder you hid opens at once. It used to open only when you showed the folder again.
- A hidden folder stays hidden when only the case of its name changes, on Windows and macOS.
- A file renamed in case only and opened from outside keeps its stars, on Windows and macOS.
- With two rosier windows open, closing one no longer undoes settings changed in the other, such as the automatic lock.
- A folder hidden in private mode is no longer named in the sidebar of another rosier window.
- An animated PNG with a rotation plays upright, as its thumbnail shows it.
- Holding Ctrl+0 takes the stars from one picture only. In a list of rated pictures it went on to the next ones.
- Holding Esc closes the open menu and does nothing else.
- With two pictures side by side, stars no longer go to one that cannot be read.
- A short last picture below a video or a book can be reached in vertical scroll.
- When the window grows large enough for a picture at actual size, all of it is in view.
- Actual size shows a stretched picture in its own shape.
- Shift+B on the cover moves the pairs in vertical scroll too.
- `rosier list` no longer names folders that are open in private mode.
- Started with a file that is not there, rosier says so in the library. It used to show the picture from last time.
- When you remove a folder and add another in one rosier window, stars given in a second window no longer go to the wrong file.
- On Windows, `rosier remove` takes the path that `rosier list` shows, also for a drive that is not connected.
- An EPUB that uses one picture for several pages, such as a blank one, shows each of those pages. It used to show the first alone.
- A place you seek to in private mode is not kept, also when you go to fewer panes and back.
- A picture from outside the library that you open in private mode leaves no thumbnail on the disk, nor do the others in its folder.
- A video or book you take off Continue watching stays off until you go on with it. It came back with two panes on it, or when its pane came back.
- With a book in two panes, changing how its margins show no longer changes the page it opens at.
- Two pictures side by side are drawn again when the second is deleted or written over.
- When a camera's JPEG arrives after its RAW file, it takes the RAW file's place in the list you look at. The photo used to be there twice, and later ones did not join.
- If you delete a camera's JPEG while you look at it, its RAW file shows in its place. The viewer used to close.
- A new picture that matches your search by prompt joins the list you look at once its prompt is read.
- If you open favorites with only pictures shown, a video you add to them later stays out of that list.
- With a book in two panes and wide pages split, vertical scroll chosen in one shows whole pages in the other too.
- A hidden picture you open from the file manager stays in the list when other files come in.
- A file whose name starts with a dot shows only when you open it. Once opened, it used to stay in the list of its folder.
- When you turn a picture, it turns in the other panes too. A pane in vertical scroll, or with it as the second of two side by side, used to keep the old one.
- A pane with your favorites has them alone at the next start. Files of the list in the library came in when you had left the favorites there.
- With shuffle on, Left still goes back the way you came after a JPEG takes its RAW file's place, or after you take a favorite out while its pane is away.
- In vertical scroll, a page no longer stays empty when you hide a picture in another pane, or when a JPEG takes its RAW file's place further down.
- If you add or remove a favorite elsewhere, a pane that shows your favorites in vertical scroll or two at a time follows at once.
- Going back from a picture or a video to a book opens the book's last page. It used to open the first.
- When you quit with a file from outside the library open in one pane, the other panes come back as they were at the next start. rosier used to forget them.
- The next start shows the file you were on, even if you had gone on to another folder and the library lists something else since. It could show a file from the folder you began in.
- If a picture can't be opened for the prompt search, say because its drive is out, rosier tries it again the next time it reads the library. It used to wait until you started rosier again.
- With folder names hidden, the question before a folder leaves the library shows the folder's number. It used to show the name and the path.
- With two rosier windows open, one no longer undoes what you did in the other. The later place you reached in a video stays, though the other window has it paused earlier. Pages skipped in either window stay skipped. A new file no longer gets the stars of one you removed in the other window.
- A video opened while it is still being copied or recorded keeps its place and its A-B loop.
- A slideshow in order ends in a folder with books and other files sorted from the last name down. It used to go round forever.
- A book is not marked as finished while its last page cannot be read.
- If the database is busy when you give a star or a favorite, it is saved once the database is free. It used to be lost.
- In a folder read as pages, a video plays on when you turn shuffle on or off. It used to start again and lose its tracks and A-B loop.
- With two rosier windows open, taking the finished mark off a book in one no longer loses the page you reached in the other.
- A video keeps its place and its A-B loop when its copy finishes while you are in the library.
- A slideshow in order ends in favorites that hold several series of books. It used to go round forever.
- A file whose name starts with a dot stays open with the others you opened it with when a new file arrives.
- Going back from a skipped page that you clicked to look at opens the last page of the book before.
- A page you stop skipping in one rosier window is there in the other, and its chapter opens.
- In a shuffled list of favorites in vertical scroll, the scroll stays when you add another favorite.
- A picture written over while rosier reads it shows as it is now.
- With the pointer on a 4K video in the library, smaller videos that wait for a turn play too.
- If you open a picture from the file manager and give it stars or a favorite before the library is read, it keeps them. They used to be lost.
- In vertical scroll, a slideshow in order ends too when a folder lists its volumes from the last to the first.
- After you open a file whose name starts with a dot, the next start still brings back the other pictures of its folder.

## [0.23.1] - 2026-12-27

### Added

- The AppImage says where its updates are, so AppImageUpdate and managers such as AppManager can find a new version (#431). A `.zsync` file beside each one lets them download only what changed.

### Fixed

- rosier remembers the number of panes you choose while a file from outside the library is open. It used to go back to the number from before.

## [0.23.0] - 2026-12-27

### Added

- Less memory, on the General page of the settings, is for PCs that are short of it (#398). rosier then decodes a picture only when you go to it, keeps fewer thumbnails and makes only a few at a time. Going to the next picture and filling the library take longer.
- You can hide file names and folder names on the Privacy page of the settings (#402). A file's name then shows only in the info panel (I). Folders have numbers, and the one under the pointer shows its name.
- A click on a line of the info panel copies it (#416). This works for the file name, the path, the prompts and the generation settings. "Copied" shows on the line for a moment.
- The library can list only tall, wide or square files (#414). This goes for pictures, videos and books, and together with the kind of file, as in only tall videos. The first time, rosier reads the size of videos and of some picture formats, and says how many are left.
- rosier can lock by itself after 1, 5, 10, 15 or 30 minutes without the keyboard or the mouse (#420). It is off until you choose a time on the Privacy page of the settings. It doesn't lock while a video or a slideshow plays, and it locks when the PC wakes from a sleep of that long.
- The info panel and the prompt search read the prompts of SwarmUI, Fooocus and InvokeAI (#421). A SwarmUI or Fooocus picture used to show all of its JSON as the prompt.
- `cargo binstall rosier` installs the released program on Windows and on Linux with glibc (#413). macOS still builds it from source.

### Changed

- A book opens the way it says it is read (#406). rosier follows the direction and the spreads of an EPUB, the double pages of a ComicInfo.xml and the direction of a PDF. What you choose for a book still comes first, and Shift+B pairs a page that the book leaves alone, unless it is wide.
- The macOS app opens on macOS 15. It needed macOS 26, because the libraries for video were built for it.
- The buttons for pictures, videos and books are one button now, beside the new one for tall, wide and square. Each opens its choices.
- Crop margins in the book menu is remembered for each book (#405). It used to switch every book. The setting still decides for the books you haven't chosen for.
- The first thumbnails of a folder on a hard disk show in about 0.3 s instead of 1 s, and the whole screen fills a little sooner (#378). rosier now reads one file at a time from such a disk. This works on Linux and Windows. SSDs and network drives are read as before.
- A very large 7z comic, with more than 512 MB of pages packed as one block, turns its pages at once (#340). In a 930 MB book the next page took about 14 s and now takes under 0.1 s, and unpacking it uses about 0.4 GB of memory instead of 4 GB. Going to a page far away takes 1 to 4 s.
- The program that decodes videos and HEIC photos for rosier ends after a minute without work, which frees up to 90 MB (#397). It used to stay until you closed rosier.
- The website is now https://rosierviewer.com/, in English and Japanese.

### Fixed

- A bookmark, a turn, or a book's view or margins set while rosier read the library again, as when you add a folder, stay on screen. They were saved, but didn't show until the next start.
- A slideshow set to stop at the end stays on the last book when you had shuffled the folder before. It used to stop on another file.
- After a favorite goes while its pane is away, going back in a shuffled list no longer lands on the wrong picture.
- The length of a video and the page count of a book show once their drive is back. If rosier looked for them while the drive was out, the tiles stayed without them until the next start.
- On a PC with no working sound output, jumping past the end of a video ends it. rosier used to say the file can't be opened.
- On KDE, rosier writes the script that keeps picture in picture on top to a new file only you can change. Another user of the PC could guess its name before and put a file there first.
- An A-B mark moved right after a video opens no longer spoils the loop kept for it. rosier didn't know the length of the video yet.
- With the library's thumbnails blurred, the folders and books in an empty pane are clear like the filmstrip. They used to be blurred.
- The filmstrip set to a large size no longer looks soft when the library's tiles are small, or for tall photos when the library shows whole pictures.
- A star or a favorite is saved right away while rosier waits for a drive that is slow to answer (#378).
- Stars and favorites on a drive you took out are kept when the folder it was mounted on has files of its own (Linux and macOS).
- Dates taken are read again once a drive is back. If rosier started without the drive, its photos could stay sorted by the date they were modified.
- A folder dropped in private mode no longer leaves its path in the saved session. This happened if you opened a photo from it after leaving private mode.
- A photo you reach in private mode by zooming out in vertical scroll stays out of the saved session too.
- A photo hidden with Delete is also skipped by a pane that has a comic open, and by a pane that is away while you use fewer panes. Ctrl+Z brings it back there too.
- End goes to the bottom of a tall last page in vertical scroll at the first press.
- A slideshow in vertical scroll keeps moving in picture in picture while the main window shows the library.
- `rosier scan` deletes the old thumbnail of a file that was written over.
- A picture you see only in private mode stays out of the saved session. When the picture on screen was deleted in private mode, the one that took its place could be saved. So could the last picture of a slideshow that stopped after you left private mode.
- How far you scroll a comic in private mode is no longer kept for a comic you had open before.
- A comic replaced on disk while it is open shows its new pages. It used to keep the old list, and showed errors when the new one had fewer pages.
- A slideshow set to stop at the end stays at the bottom of a tall last page in vertical scroll. It used to go back to the top of that page and put the comic back in Continue watching.
- Shuffle still goes back through the files it showed after another folder gets new files.
- A folder read as pages keeps its view when you change only upper and lower case in its name (Windows and macOS).

## [0.22.0] - 2026-12-26

### Added

- Delete in the viewer hides the picture or video from the library and shows the next one (#380). The file stays on disk. For five seconds, Ctrl+Z (Command+Z on macOS) or the Undo button brings it back.
- A photo your camera saved as RAW and JPEG is one tile in the library (#374). Stars, a favorite mark and hiding go to both files.
- A burst is one tile with the number of photos on it (#375). It takes three or more photos in one folder, each within a second of the one before, with names that differ only in their numbers. Opening it shows every photo.
- You can turn off both kinds of grouping on the Library page of the settings.
- Sorted by date taken or modified, the library shows the year and month beside the scrollbar while you scroll (#377).
- CLIP STUDIO PAINT files (.clip) open (#384). rosier shows the picture saved in the file, which is smaller than the canvas for large drawings. The info panel then gives the size of the canvas.
- Sharpen when enlarged makes pictures smaller than your screen less blurry (#386). Turn it on under Fit in the viewer or in the settings, for photos and for comics on their own. Comics use ArtCNN, a small neural network that keeps their lines sharp. It runs on your PC and needs no GPU.
- Animated GIF, WebP and PNG pictures have the bar of a video (#256). Space pauses them, `,` and `.` step one frame, and dragging the seek bar goes to any frame. You can play them slower or faster too. Space no longer starts a slideshow on them, but S still does.
- The info panel and the prompt search find a NovelAI prompt in the pixels of a PNG after its text was removed (#381).

### Fixed

- In vertical scroll, a picture that another program saves again shows the new version. It used to stay the old one until you scrolled away and back.
- A picture saved again while rosier was decoding it ahead no longer shows its old version when you step to it.

## [0.21.0] - 2026-12-26

### Added

- rosier has a settings window. Open it with the button at the bottom of the sidebar or with Ctrl+, (Command+, on macOS).
- rosier can start in the library instead of where you left off. The wheel alone can zoom, and Ctrl+wheel then goes to the previous or next picture.
- Pick the reading direction and page view for books you open the first time.
- In the library, all the videos and books on screen can play and flip through their pages, or none. Videos play without sound, and take turns when there are too many for your PC. 60 in 1080p played together here. Unless you change it, only the one under the pointer moves, as before.
- Search can find AI-generated pictures by their prompts (#313). Turn it on under Search in the settings. rosier reads the prompts in the background the first time you search and keeps them for the next time. Turning it off deletes them.
- Q hides the window behind a picture, and stops videos and their sound (#370). Q again brings back what you had open, with the videos paused. rosier comes with five pictures for this, and you can pick one of your own (#371). Under Privacy in the settings you can add a password, which rosier then also asks for when it starts. This keeps people from your screen. The files themselves are not locked.
- Blur the thumbnails, under Privacy in the settings, keeps every thumbnail blurred until you open the file (#372). Videos and books that move in the library stay blurred too. You choose how strong the blur is.
- On the Viewer page of the settings you can make the filmstrip larger or smaller, or turn it off (#388), and set the size of the magnifier (#387).
- A video keeps its A-B loop (#382). Open it again and its A and B marks are on the seek bar. The A-B button starts the loop between them. To forget a loop, drag its marks back to the two ends.
- Krita (.kra) and OpenRaster (.ora) files open (#385). rosier shows the flattened picture saved in the file.
- Reset, on the pages of the settings, puts what is on that page back to the defaults. Pressing it again takes that back.
- The privacy policy and the licenses of the libraries rosier is built with open in the settings, without a network.

### Changed

- During an A-B loop, the filled part of the seek bar starts at A (#383). It used to start at the beginning of the video. Turning the loop off leaves its marks on the bar.
- The language list, the appearance button and the sponsor dialog moved into the settings window.
- When you take a folder out of the library, rosier deletes its thumbnails from the cache on disk. Your files stay.
- When a file is deleted or moved, rosier deletes its thumbnails from the cache on disk (#314). Those of files on a drive you unplug stay. Thumbnails left by files deleted before this version stay too.

### Fixed

- The thumbnails in the filmstrip are no longer see-through.
- In the library, rosier's name is in the middle of the title bar. It used to sit to the left because of the search box.
- On macOS, rosier quits when you close its window, and with Command+Q or Quit Rosier in the menu bar (#316). It used to stay in the Dock without a window, and Command+Q did nothing.
- Stepping past the last frame of a video that loops could start it playing again, with its sound, while rosier showed it as paused. It now stays paused.
- Thumbnails of HDR videos and pictures no longer come out black now and then. It happened when the PC was busy.

## [0.20.0] - 2026-12-25

### Added

- The filmstrip now shows over books too, with their pages (#352). Click a page to go to it, or to the pair it is in when two pages show side by side. The page under the pointer shows its number. A solid 7z that unpacks to more than 512 MB gets blank pages in the strip, because rosier would have to unpack it from the start for each one.
- For a comic with a ComicInfo.xml, the info panel (I) shows its series, number, title, authors and the start of its summary (#351).
- A comic opens left to right when its ComicInfo.xml says it is not a manga, and right to left when it says `YesAndRightToLeft`. A direction you picked for the comic comes first. Without either, comics open right to left as before. So does a solid 7z that unpacks to more than 64 MB, because finding out would hold up its first page.
- Not finished, in the sidebar next to Favorites, lists the videos and books you haven't seen to the end, including those you never opened (#354). Videos watched to the end now get a check on their tile, as books do. rosier didn't keep track of that before, so videos you finished earlier are listed too.
- Comics with AVIF or JPEG XL pages open, on their own or mixed with other formats (#353). Before, rosier skipped those pages. An AVIF page takes longer to decode than a JPEG one, about 0.06 s against 0.01 s for 1200 × 1660 pixels here.

### Changed

- The filmstrip runs right to left in a folder read right to left, and marks both pictures when two show side by side.
- PNG files open faster. A 4K picture takes 0.07 s, down from 0.16 s, and a 12 MP photo 0.10 s, down from 0.19 s. Thumbnails of large PNGs are made about a third faster.
- Thumbnails of AVIF pictures are made twice as fast, and those of HEIC pictures and videos up to 1.6 times as fast. rosier used to decode each AVIF twice and start libmpv again for every file.
- Holding Page Down or Page Up keeps the thumbnails on screen, once they have been made. At 2560 × 1080 with small tiles, about nine in ten were missing while the key was held. Memory peaked at 1.3 GB in that test, down from 4.9 GB.
- Thumbnails for smaller tiles are made from those for larger ones, if there are any, and not from the file again.
- The justified layout knows the shape of an AVIF, HEIC or JPEG XL picture before its thumbnail is made.
- JPEG XL opens about three times as fast or more, and uses less memory. rosier now reads it itself instead of going through libmpv. Transparent parts show a checkerboard, as in PNG.
- On Linux with a GPU, rosier starts about 0.03 s sooner. A 12 MP photo is on screen in 0.11 s, down from 0.14 s. Since 0.13.0 it had been starting OpenGL too, which it does not need when Vulkan works.
- Looking for new files takes a third less time when there are none. With 200,000 files it takes 0.14 s, down from 0.21 s.

### Fixed

- JPEG XL opens in the macOS app. The libmpv inside the app cannot read the format, so rosier showed an error.
- Seek back in a video, close its pane right away and open it again, and the video is where you went back to. It could come back at the later place.
- JPEG XL pictures had wrong colors in several cases. Gray pictures had their dark parts too light, and bright parts of HDR pictures turned white.
- Quit right after bookmarking a page in a folder dropped in private mode, and the bookmark is gone with the folder. It used to stay in the library's database.
- A Live Photo whose picture ends in `.heif` no longer lists its MOV as a video of its own.
- On FreeBSD, the window can be resized by its edges when rosier draws the title bar.

## [0.19.0] - 2026-12-24

### Added

- An empty pane offers the folders and books you opened last, newest first (#320). A folder is a fan of its first three pictures, and a book flips through its pages under the pointer. A click, or the arrow keys and Enter, opens one there and goes on to the next empty pane. Resting the pointer on either end slides the row, as in the filmstrip. Right-click an item to take it off the list. Private mode adds nothing to it.

### Changed

- The name of the picture, video or book and its place, such as "12 / 350", show in the title bar. They came up over the picture with every step. The task bar shows them too, except in private mode, where the window stays "Rosier". Full screen has no title bar, so press I for the name there. A step past either end still says "Back to the first" or "To the last" over the picture.
- Going back through pictures or the pages of a book is as quick as going on, from the second step (#315). rosier now decodes the next one ahead in the direction you last went. It used to decode only the one after.
- Dates taken and thumbnails of TIFF and camera RAW files read much less of each file (#310). The date takes at most a few hundred KB. A thumbnail takes about a tenth of a CR2, NEF, NRW, ARW, RW2, RAF, PEF or SRW file. CR3, ORF and most DNG files are still read whole for it.
- TIFF files open faster, as rosier unpacks their strips on every core. A 45 MP one with LZW compression opens in 0.3 s, down from 2.0 s. Making its thumbnail no longer holds the whole picture in memory, so more are made at once, and a screen of them takes 5 s, down from 17 s.
- A picture you open while the library still makes thumbnails no longer waits behind them. With large files that took over a second.
- The wheel over the filmstrip steps through the pictures, as it does beside it.
- The program is about 11% smaller on Linux. It leaves out an AVIF encoder it never used.

### Fixed

- Pages no longer go missing from a ZIP comic whose file names are in Shift JIS, GBK or another old East Asian encoding. Names with characters such as 十, 表 or ソ were taken for folders, and the rest showed as garbled text.
- Canon CR3, Fujifilm RAF, Olympus ORF and Panasonic RW2 files show the camera, exposure and date in the info panel, and sort by date taken. Files already in the library are read again once.
- A picture you left before its sharper version was ready is sharp when you come back to it. It used to stay blurred until you zoomed in.
- Thumbnails of a folder added in private mode are no longer written to disk when you look at it after leaving the mode.
- A picture you have zoomed into is not decoded at full size again each time another file is added to its folder.
- Files dropped on rosier open when the last thing you did there was press a key. They were ignored.
- The second press of a double click no longer falls on what the first one brought up. A double click on "Choose from library" also opened a tile, and one on a menu's row put the window in full screen.
- A press on the player bar no longer pans the picture under it, and the right button on a bar or the details panel no longer opens the magnifier or picks the pane behind it.
- The wheel over a video's bar, beside the seek bar, no longer goes to the next file.
- A click outside a menu of the library closes it and does nothing else. It also opened the tile it fell on.
- The search box gives the keys back when you click a heart, a slider or the scrollbar. The next F or arrow key still went to the box.
- The keys work while the pointer rests on the layout button and its menu is open, and the key shown in the fit menu works in it.
- The details (I) show for a video too, with its name, place, folder and size. Its button did nothing there.
- A motion photo opened while it was still being copied plays whole later. The part copied by then was kept.

## [0.18.0] - 2026-12-23

### Added

- Holding the right mouse button or X over a picture or a page shows what is under the pointer larger, for small lettering and fine print (#325). It follows the pointer, and the wheel changes how much larger it is. The picture is read again for it at the size it needs, so text is as sharp as the file has it, and a PDF page is drawn anew. It works with two pages side by side and in vertical scroll, but not over videos, animations and 360° views.
- Sync settings, in the menu of the layout button (or E), gives what you set for one pane to all of them. That covers how pictures fit, the zoom lock, the play order, the slideshow interval, the volume and the speed. Going to the next or previous picture, or to the first or last, moves all of them too, each from where it is (#317). Muting and playing stay each pane's own, and a slideshow moves only its own pane. It is kept for the next start.
- P or Esc closes the picture-in-picture window when it has the keys (#319).
- The search finds a name however it is written (#312). Hiragana, katakana and half-width katakana match each other, and punctuation and spaces make no difference, so `abc123` finds `ABC-123`. A word after a hyphen (`-draft`) leaves out the files that have it, and one that starts with a dot (`.png`, `-.gif`) looks at the extension only.

### Changed

- A comic given on the command line or double-clicked shows its first page about twice as fast, in 0.10 to 0.12 seconds for CBZ, CBR, CB7 and PDF. rosier starts reading it before its window is up, and shows the first page before it knows the sizes of the others.
- A large CB7 packed as one block no longer unpacks the whole book before its first page shows. A 175 MB one took more than 6 seconds. Pages before a damaged part stay readable.
- When you go down to fewer panes and up again, the ones that went come back in their places with their pictures and settings. The pane you looked at alone keeps the picture you went on to. rosier forgets the panes that went when it quits.

### Fixed

- Pictures that come in after you remove a folder from the library no longer get the favorites, stars and hidden marks of the folder's files. A new picture that got the hidden mark was missing from the library.
- A folder opened in private mode in book view stays out of the session when its play order (R) is changed after the mode ended.
- Skipping ahead in a video before its first picture shows now waits for that picture. rosier said the video could not be opened, and sometimes crashed.
- With zoom in sync (Y), going on quickly or back a page keeps the zoom. When all panes moved together, they could end up fitted again.
- A slideshow no longer moves on at once when you come back from the library with 1, 2, 4 or P, or by choosing a picture for another pane.
- With settings in sync, Home and End leave a video alone when it is already the first or last file. It was loaded again and lost its A-B loop and the tracks you had chosen.
- A new file shows in every rosier open on the library (#308). The one that scanned second left it out until something else changed.
- A video beside a picture of the same name is listed unless both come from one Live Photo (#311). A Live Photo's video was hidden beside any picture of its name.
- Very small pictures no longer have a dark or colored band along their edges when they fill the window (#329).
- A slideshow waits while the magnifier is up over its picture.
- Zooming in on a PDF page draws it anew at that size. Past 2,400 pixels its text went soft.
- A video whose name ends in `_360` or `_180` opens as a 360° or 180° one only when it also has the shape of one, 2:1 or, for 180°, 1:1 (#309). An ordinary `DASH_360.mp4` came out bent. Names that say more (`_180_LR`) work as before.
- A file on a drive mounted inside a library folder (`Photos/NAS`) keeps its stars and its place in Favorites when it is edited while the drive is out (#307). rosier has to have seen the drive in once with this version. On Linux and macOS.

## [0.17.0] - 2026-12-23

### Added

- A button beside "Library" shows only the books (comic archives, EPUBs and PDFs), as the ones for photos and videos do (#323). It appears once the library has a book.
- A book read to its last page has a check on its tile (#324). The check stays while you read the book again, and a click on it takes it off. Books finished before this version have no check until you reach their last page again. Private mode adds no check.
- Pinching on a touchpad zooms the picture around the pointer (#326). In the library it changes the tile size, and in vertical scroll the column width, as Ctrl + wheel does.

### Fixed

- On Windows, the volume could close the moment its knob was let go off to the side (#322). The last moves of a drag can arrive after the button comes up, and rosier took them for the pointer moving on.
- Your place in a video or book, when it changed while a folder was being added or read again, no longer goes back to the earlier one on its tile and in Continue watching.
- With several panes, a press on the bar at the top or on the details button no longer gives the focus to the pane under it. With four panes the fit and book menus kept acting on the upper two. The wheel and a double click on the bar stay on it too.
- The filmstrip takes no click while it is faded out. The second click of a double click on a tile could land on it and open another picture.
- A file dropped on the filmstrip opens in its pane, and the side buttons of the mouse work over the filmstrip and open menus.
- Moving to another pane with the wheel closes the menus of the pane left behind. Some went on acting on it, and others kept the keys without being shown.
- With one menu open, the button of another opens that one at the first press.
- In a narrow window, the first row of the fit menu is no longer covered by the "…" menu it was opened from.
- LIVE on a motion photo sits below the bar at the top, which covered part of it, and a press on it no longer opens the details or goes full screen.
- The speed and track menus of an upper pane stay clear of the bar at the top and scroll when the pane is short.
- Two quick presses in the details panel no longer go full screen.
- In picture in picture, the buttons take no press while they are faded out.
- Ctrl + wheel, a pinch and a press on the scroll bar no longer reach the tiles behind an open dialog.
- Keys that play (Space, S, M, the speed) do nothing in an empty pane. Space there started its slideshow unseen, and the picture chosen next went on by itself.
- A step in a list of one picture or video no longer opens it again, which lost the zoom, the chosen subtitles and the A-B loop.
- A slideshow counts from the return to the viewer. After a while in the library it went on to the next picture at once.
- When the folder shown in the library is renamed or deleted outside rosier, the library shows the nearest folder above it that is still there. It stayed empty, after a restart too.
- The note over a pane ("12 / 40", "Volume 85") goes away on time when `1` keeps only that pane. It stayed up.
- A book's column keeps its width in vertical scroll when files are added to the library before it.
- One book open in two panes is left at the page turned last. The two kept changing the place back and forth, which drew the window five times a second.
- In vertical scroll, a page that cannot be read is tried once, and the pane says so when there is nothing else to show.
- Ctrl+B on the first screen no longer hides the sidebar of the library to come.
- A file whose content is a playlist (named `.mp4` or `.avif`, say) no longer makes rosier connect to the address in it. Its thumbnail was enough to do so. Files are read from this computer only.
- Sorting by date taken puts videos and pictures without Exif where the clock said they were taken. Their time was read as UTC, nine hours off in Japan.
- A large solid 7z or CB7 opens at once. rosier decoded the whole book first, and one over 512 MB kept it busy for over a minute. A 224 MB book of 200 pages opened in 0.01 s instead of 0.52 s here, and one of 672 MB in 0.2 s instead of 1.5 s.
- The details show exposures such as 0.6 s and 0.8 s as they are, not as 1/2 s and 1/1 s.
- On Windows, the tables of `rosier list`, `info`, `add` and `scan` print paths as you type them, without doubled backslashes and `\\?\`. The JSON is as before.
- `rosier info` no longer fails when the viewer finishes a thumbnail at that moment.
- A ZIP or TAR of whole volumes (CBZ files in one ZIP, say) is listed without reading the volumes, if they are not packed again. A 1.3 GB set of ten took about 9 s and 580 MB of memory to list here, and now 0.01 s and 11 MB. The tile of any such set opens only the volume with its cover.
- A damaged GIF can no longer make rosier take gigabytes of memory. A frame could say it was larger than the picture it is in, and 3.7 GB were set aside for one.
- Thumbnails of videos no longer have a subtitle drawn into them, as those with a subtitle file beside them did. Those made before keep it until they are made again.
- Full-width digits in names count as numbers in the sort order, as half-width ones do. 第１０話 came before 第２話, and now comes after it. Full-width letters sort with the plain ones. The pages in a book follow the same order.
- With Crop margins on, the two pages of a spread keep one scale. Each was cut on its own, so a page with less on it was drawn larger than the one beside it.

## [0.16.0] - 2026-12-22

### Added

- A search box at the top right of the library narrows the tiles as you type (#253). It looks in the folder and file names below the library folder, in any case and with full-width letters read as plain ones, and a file has to match every word typed. It searches the list shown, so a folder or Favorites narrows it further. Ctrl+F (⌘F on macOS) goes to the box, Esc empties it, and Enter goes to the first match. Text still being composed in an input method is not searched yet. The words stay while rosier runs, through a picture opened and closed, and are not saved.
- rosier shows OpenEXR (.exr), Radiance HDR (.hdr) and JPEG 2000 (.jp2, .j2k, .j2c, .jpc, .jpf, .jpx) pictures (#260, #261, #264). EXR and HDR pictures hold light brighter than white. rosier tone-maps them with the curve it uses for PQ and HLG pictures, taking as white the brightness that 1 in 1,000 pixels passes, so a sun in the picture does not darken the rest. A picture with nothing brighter than white is shown as it is.
- rosier shows the preview inside more camera RAW files, from Canon (CR3), Fujifilm (RAF), Olympus and OM System (ORF), Panasonic (RW2), Pentax (PEF), Samsung (SRW) and Nikon's compact cameras (NRW), as it does for CR2, NEF, ARW and DNG (#265). Where a raw file names no preview as large as a screen, rosier takes the largest JPEG in it.
- Resting the pointer on a book's tile flips through its pages there, one every 0.8 seconds, each whole in the tile, as a video tile plays. A long book shows 12 pages spread from the cover to the last one.

### Changed

- rosier uses much less memory. After a scroll through a library of 23,000 pictures and 50 videos, rosier and its video helper hold about 430 MB, where they held about 750 MB. rosier keeps 96 MB of thumbnails in memory instead of 320 MB (more when the tiles are very large, so a screen still fits) and reads the others back from its disk cache, which took no longer when paging back. On Linux it turns off transparent huge pages, which kept freed memory from going back to the system. Thumbnail workers give back what they freed once they sit idle, and spare video helpers close after 5 seconds instead of 20.
- To draw the tile of a solid 7z book (CB7), rosier decoded the whole book on as many threads as the PC has cores. It now decodes only the cover and the few pages after it, on one thread, and the whole book when it opens. Tiles for 30 such books took 2.7 s and peaked at 670 MB. They now take 0.3 s and 150 MB.
- PDF books are faster and lighter. rosier parsed a PDF again for each page it drew, copying the whole file each time, and drew a tile's page at the viewer's 2400 px before shrinking it. A PDF is now parsed once when its book opens, and a tile's page is drawn at the tile's size. Tiles for 30 PDF books of 40 scanned pages each were made 3 to 10 times faster, with a peak of 0.5 GB instead of 1.2 GB. Pages turned in the viewer take 31 ms instead of 38 ms.
- Making a book's tile reads its page list and its cover from one opening of the file. With many thumbnails made at once, other books often pushed it out of the few kept open in between, and it was opened twice.
- A paused video no longer redraws the window five times a second.
- PNG thumbnails are shrunk while the file is read instead of after the whole picture is decoded. A folder of 300 PNG pictures takes 25% less time to fill and about 90 MB less memory at its peak.
- On the first screen, a click on the drop area opens the folder picker. "Add folder…" shows only once a folder is listed, to add more. The buttons no longer show an Enter key, though Enter still presses them, and the drop area says just "Drop folders here or click to choose them", clear of its dashed edge. A picture or video dropped there no longer adds its whole folder. The first screen takes folders only.
- A file opened from the file manager, or dropped on the window, from a folder outside the library is only shown. The arrow keys go through the other files of its folder (not its subfolders), and the library no longer takes the folder in, with everything under it. Nothing of it is kept. Stars, a video's place and the session leave no trace once rosier closes, and the folder is not watched. To keep a folder, add it with "Add folder…" or drop the folder itself.
- Video thumbnails are made 20% faster and each video helper holds 10 to 20 MB less, because rosier no longer starts mpv's built-in scripts, which it never used.
- Sorting by date taken and searching are faster in a large library. A sort looks each date up once, and only for the files the search matches. While the dates of a new folder are read, the grid is sorted again at most twice a second, where it was after every 256 files.
- A rescan holds the window up less. A pane opened from a long list follows its files without searching for each path, and the thumbnails of edited files are deleted in the background.
- Reading the date taken of a PNG or WebP skips its pixels. Every one was read whole when a folder was added.

### Fixed

- With large tiles, the grid could keep making the same thumbnails over and over at full speed. It asked for more tiles ahead of the screen than its memory budget held, so each new one pushed out an older one, which was then asked for again. It now asks only for as many as fit.
- A picture or book opened in private mode stays out of the history when it is turned, or when crop margins or split wide pages change after private mode is off. Before, showing it again that way recorded it.
- A folder dropped in private mode that holds a library folder no longer joins the library. Before, it took that folder's place for good and listed everything else in it. A folder dropped in private mode, then removed and added again outside it, also stays now. Before, quitting removed it.
- A file renamed only in case (`Photo.jpg` to `PHOTO.jpg`) on Windows or macOS keeps its stars, favorite and hidden state. Before, it came back as a new, visible file.
- A file made under the name of one that was deleted (an image generator counting from 1 again) no longer takes the old file's turn or bookmarks.
- Removing a library folder also forgets the folders hidden inside it. Before, they stayed in the sidebar and were still hidden when the folder was added again.
- Two pages joined in a spread take at most 256 MB. A long banner beside a very tall page could need several gigabytes.
- A zoomed animation keeps playing. Before, a sharper still of its first frame could cover it.
- EPUB pictures whose names are written with percent escapes (`%E7%AC%AC1.jpg`) load. Only `%20` was read before.
- Picture in picture opened from the library after a restart shows the panes the session brought back, and the video in a pane the main window has not shown keeps moving. Before, the window stayed black, or the video stopped on its first frame.
- Leaving the player with a video that was replaced on disk while it played no longer saves its place on the new file.
- On Linux, a video whose name is not valid UTF-8 plays. Before, mpv was given another name.
- A tile opened while a file dropped from outside is still being read stays open.
- rosier lets go of folders opened from outside once no pane shows them, so opening many keeps memory flat.
- Holding Left in shuffle keeps the steps to go forward again at 1,000, as the steps back already were. Before, they grew without bound.
- With a system language of Traditional Chinese written with both script and region (`zh_Hant_TW`), rosier shows Traditional Chinese. It showed Simplified Chinese before.
- When a drive mounted inside a library folder is unplugged on Linux or macOS, its files keep their stars and favorites until it comes back. Before, the empty mount point counted as all of them deleted.
- Pages of a ZIP, RAR or 7z book whose names start at the root (`/01.jpg`) or a drive (`C:\01.jpg`) load as pages of the book.
- With rosier open twice on one library, a new file no longer stops the second one's rescan.
- A new file under a deleted file's name no longer shows the old file's stars, favorite or hidden state until rosier restarts.
- A click or wheel turn on a pane that was just closed no longer reaches past the panes left, and the keys no longer go to it.
- Folders dropped in private mode are forgotten at the next start even after a crash, with their turned pictures and bookmarks. Thumbnails of what is looked at in private mode are no longer written to disk.
- A folder's files sort before those of a folder whose name goes on past it (`a` before `a b`).
- PDF pages, GIF and WebP animations and JPEG pictures whose header claims a huge size are refused instead of taking gigabytes.
- A still WebP picture and a PDF book's tile wait for memory as other large files do, so many lossless WebP comic pages or scanned PDFs no longer decode all at once.
- Ctrl+S, Ctrl+C, Ctrl+I and Command+H no longer start a slideshow, turn the subtitles, show the info or go back as if the letter alone was pressed. A letter held with Ctrl, Command or Alt does nothing unless it is a shortcut of its own.
- A picture opened while the search box had the keys takes them. Before, Esc, the arrows and Space did nothing until a click.
- Files with the same date in different subfolders keep one order between loads.
- The session is written whole or not at all, so quitting during a save no longer leaves it broken.
- A video next to a picture of the same name counts as that picture's Live Photo only when the video says so. Before, any such video was hidden behind the picture.
- Names written in decomposed Unicode (as macOS writes them) match the words typed in the search.
- The grid stays where it is while dates taken are still being read, when Continue changes, and when the tile size changes. Before, it went back to the top.
- A picture saved into a library folder a moment ago and dropped on rosier opens at once. Before, it waited for the next rescan, or did not open where no file event came.
- A picture in a hidden folder of a library folder (`.thumbs`), opened from the file manager, opens and stays open. Before, the next scan dropped it.
- Stars, favorites and hidden files set while the library is still loading stay. Before, they went back off on screen until rosier restarted.
- A GIF, WebP or PNG animation cut short plays the frames it has instead of showing only its first.
- Book pages saved as `.tiff`, `.jpe` or `.jfif` are listed.
- A video that is slow to open no longer makes rosier restart its video helper.
- A turned picture's thumbnail stays turned. Before, it could come back unturned if it was being made at the moment the picture was turned.
- A window that opens under a resting pointer no longer starts the video or book tile under it. It waits until the pointer moves.
- Closing a video that played to its end no longer holds the window still for about 0.2 seconds while mpv shuts down.
- Settings changed while a file from outside the library is shown, such as the light scheme or the tile size, are saved. Before, nothing of that run was saved. The panes from before still come back at the next start.
- A video that ends while its seek bar is held lets go of the bar. Before, the next video took over the drag, and menus stopped closing when the pointer moved away.
- A shuffled folder read as pages keeps its order through a rescan, with files new to the folder at its end. Before, a rescan put a pane opened from the file manager back in the folder's order.
- A click on a tile or a filmstrip picture just as a rescan finishes acts on the file you clicked. Before, it could open, hide or mark the file next to it.
- A Photoshop file with a saved selection shows whole. The selection was taken for transparency, so parts of the picture were missing. A Photoshop file's color profile (Display P3, Adobe RGB) is now used too.
- HEIC and AVIF pictures show their own colors. Their shadows came out too light (30 of 255 as 41), and a Display P3 photo, as iPhones take them, looked dull when only its color profile said so. Their thumbnails are made once more.
- Private mode leaves less behind. The pictures in the list of a book's bookmarks and the video inside a motion photo are no longer written to the cache (such a photo shows as a still in private mode), the page view set for a folder dropped in private mode is forgotten with it, and a second rosier on the same library does not list that folder.
- A picture renamed in case only (Photo.jpg to PHOTO.jpg) while it is open stays open. Before, the pane went on to another file.
- A menu left open while its button went away (a video ending, full screen, leaving the viewer) no longer keeps the keys until Esc is pressed.
- Pressing 1 while dragging the seek bar or the volume of the second pane no longer closes rosier.
- A key that turns something on and off, such as F11 or P, acts once when it is held down.
- A picture with a very long made-up ComfyUI graph in it no longer closes rosier.
- On Linux, a rosier started from another program's AppImage adds itself to the app menu, where it added that program.
- When one library folder cannot be saved during a rescan, the new files of the others show, with the error. Before, they stayed out of the library until rosier was started again.
- A length, size or date read from a file just before another program wrote over it within the same second is no longer kept for the new file.
- Taking a large folder out of the library no longer reads every favorite once per file in it.
- Resizing the tiles with Ctrl and the wheel just as a rescan finishes keeps the tile under the pointer in place.

## [0.15.0] - 2026-12-21

Thanks to @s10 for reporting #233 and #296, and the drive problem in #289.

### Added

- Folders in the sidebar can have colors: the seven Finder colors, several to a folder, shown as dots after the folder's name (the last three when it has more). A right-click on a folder opens a menu, and its Color row shows the colors beside it. C, while the keys are in the sidebar, opens the colors alone. A color picked there goes on the folder or comes off, and "Remove all" takes them all. On macOS the colors are the folder's Finder tags. A tag changed in Finder shows in rosier right away, a color put on in rosier is the tag macOS has for that color, and tags without a color are left alone. On Windows and Linux rosier keeps the colors in its database, by folder path. The status bar says when the colors could not be saved. On macOS, the folder picker and other system dialogs now also use the language of macOS.
- In Continue watching, a × on a tile takes the video or book off the list (#250). It shows on hover, left of the eye and the heart. rosier forgets only where the file stopped, and keeps its length and the parts already watched.
- The menu a right-click opens on a sidebar folder also opens the folder in Finder, File Explorer on Windows or the file manager on Linux (#254).
- A library folder in the sidebar closes and opens like the folders in it, with the arrow left of its icon or with Left and Right while the keys are in the sidebar. The arrow shows while the pointer is on the row, and stays while the folder is closed.
- rosier shows TGA, ICO, QOI and DDS pictures. A DDS file shows when it holds DXT1, DXT3 or DXT5 (BC1 to BC3) data.

### Changed

- Thumbnails of PNG, WebP, GIF, QOI, HEIC, AVIF and JPEG XL pictures and of videos fill a page about twice as fast. They decode on as many cores as JPEGs, within a memory budget instead of four at a time, and the tiles on screen are made before the rows ahead.
- On macOS the shortcuts use Command where they used Control, so ⌘B shows or hides the sidebar, ⌘1 to ⌘5 and ⌘0 set the stars, ⌘R turns a picture and ⌘ + wheel zooms (#283). The help sheet shows ⌘. Windows and Linux keep Ctrl.

### Fixed

- rosier closes a comic archive about 15 seconds after it last read from it, unless the viewer shows that comic, so the drive it is on can be ejected. Before, rosier kept the last four archives it opened open until it quit, and the system refused to eject their drive.
- rosier keeps the page counts of comics in its library and counts only the comics on screen. Before, it read every comic in the library again after each start, which on a large library on a USB drive took about an hour and kept that drive from being ejected.
- A RAR comic split into volumes (`book.part1.rar`, `book.part2.rar`, or the older `book.rar`, `book.r00`) shows as one book with all its pages (#296). Before, each volume showed as a book of its own, and the page split between two volumes did not load. rosier reads the set from its first volume and finds the others as WinRAR names them. The later volumes no longer show in the library. A file named like a later part that is not one stays a book. When a volume is still missing, the book shows the pages it has and opens again once that volume is there.
- A library folder on an external drive comes back when the drive is plugged in again, without a restart (#289). Before, rosier stopped watching the folder when the drive was taken out and did not read it again.
- The Homebrew cask runs its quarantine step with `postflight_steps`. Before, Homebrew warned on every install and upgrade that `postflight` is deprecated.

## [0.14.0] - 2026-12-20

### Added

- rosier reads TAR (CBT) comic archives as books, as it reads CBZ, CBR and CB7.

### Fixed

- On Linux with no GPU (no render node in `/dev/dri`) and with libEGL installed, rosier draws with GL instead of Mesa's software Vulkan. Under software Vulkan the window stayed black on a bare X server such as Xvfb. Setting `VK_ICD_FILENAMES` or `VK_DRIVER_FILES` keeps Vulkan.

## [0.13.0] - 2026-12-20

### Added

- The library, the first screen and the dialogs follow the system's light or dark appearance, and switch when it changes. The light scheme is frosted white glass with dark text over the same wash of the selected picture, which shows around the panels and under the title bar. The viewer, picture-in-picture and the marks drawn over pictures (hearts, ribbons, progress, captions) stay dark. The appearance button in the library's status bar goes from following the system (a monitor) to light (a sun) and dark (a moon), then back. rosier keeps a light or dark choice through restarts and when the system later turns light or dark. On Linux, a desktop that states no preference keeps rosier dark.
- The sidebar can be made wider or narrower by dragging the gap between it and the tiles. rosier remembers the width. A narrow window takes the extra width back first, so the tiles keep room. Dragged well past its narrowest and let go, the sidebar closes as its button closes it, and it opens again at the width it had. At its narrowest the Add folder label shortens so the two buttons after it stay inside.
- The sidebar lists folders at every depth, not only those directly in a library folder. A folder with subfolders has an arrow that shows or hides them. When rosier starts on a folder from the last session, or you drop a folder that is already in the library, the folders above it open so that it shows in the sidebar.
- In the folder tree, lines under each open folder show which folders are inside it. A folder that holds no files and only one folder shares a row with it (`2024/Trip`). Each level sits 8 px further right however deep it goes, as in VS Code. A deep folder's name gets shorter instead, and a wider sidebar or pointing at the name shows all of it.
- Tab moves the keys from the tiles to the sidebar and back. There Up and Down move, Right opens a folder or goes into it, Left closes it or goes up to the folder above, and Enter shows the folder.
- Each folder name in the status bar opens that folder on a click, so you can go back up from a subfolder.
- In a folder, a button in the status bar shows only the files directly in it, without those in its subfolders. The choice lasts until you open another folder or list, or quit.

### Changed

- Large libraries load faster, and turning the pages of a PDF takes about a third of the time it did. Sorting 24,000 paths took 17 ms instead of 56 ms, and the next PDF page at 1920 px took 9 ms instead of 29 ms. Square thumbnails no longer copy the middle of the picture before shrinking it.

### Fixed

- On Linux with no GPU, where Mesa draws in software (a headless X server such as Xvfb, as AppImageHub tests AppImages), rosier's window stayed black. It draws now, after the move to gpui 0.3.
- A drive plugged in while the library is on screen is now read. If the drive was out when rosier started, its files showed only after you opened something in the player.
- In a library that keeps getting new files, such as a folder you copy a card into, the grid now shows them as they arrive. Each scan saved what it found, but showed nothing when the next scan was already queued, so the grid could stay as it was until the copy ended.
- Pages shuffled from the library keep their order when files change elsewhere in the library, and turning shuffle off puts them back in the list's order. rosier used to go on at random from then on, and the list's order was lost.
- CBZ files from Windows packers that store folders with `\` in their names now open. rosier listed their pages but could not read them.
- A picture from another folder dropped on the second pane no longer empties the first one, where a playing video stopped and the pane went blank.
- A new file saved under the name of one you deleted, as when an image generator counts from 1 again, starts without the old file's favorite, stars or place in a video. A file on a drive that was taken out keeps them when the drive comes back, even if it was edited on another computer.
- A video written over while it plays, such as a new export under the same name, no longer leaves its place for the new file, which starts from the beginning.
- On Windows, a 180° picture or video dragged straight up could end up turned sideways. During the drag Windows reported one move at the corner of the screen, and the view stopped at its edge on the way there. While you drag a picture or turn a view, rosier now leaves out moves outside its window, and the drag goes on from the last point inside. A drag also ends where you let go of the button, even when the last moves before it did not arrive.
- On macOS, rosier has a single icon in the Dock. Each helper that decodes HEIC, AVIF and video thumbnails got an icon of its own once libmpv started in it, and the last helper used kept its icon for as long as rosier ran.
- A video copied over another while rosier is open shows its length on its tile. When the copy was noticed half written, reading the length failed, and that failure was kept for the finished file, so the length never showed. A new loop over the whole video with the A-B button also no longer ends when you seek to the very end.
- A video playing in a minimized window no longer holds up to about a gigabyte of memory. Frames that arrived while nothing drew the player waited 5 seconds before they were freed, though they were never shown.
- A paused video in picture-in-picture, with the library in the main window, now shows its last frame. It could stay one frame behind.
- In private mode, a picture dropped from outside the library no longer adds its folder to the library for good: rosier forgets the folder when it quits. A dropped folder that holds folders already in the library stays, with their stars and favorites.
- A picture opened in private mode stays out of the session when it is shown again after the mode ends, as when another program saves over it. In vertical scroll, a picture scrolled to in private mode stays out of it too.
- A 180° picture or video no longer shows a black band when you drag the view up or down to the pole, or to a corner past the edge of what was filmed. The view stops where its edges meet the filmed half.
- Page Down just before a chapter starts no longer turns off an A-B loop that the next chapter is inside. rosier now asks mpv which chapter is playing instead of guessing it from the time.
- A folder scanned while pictures decoded on every core no longer comes out empty. The folder walk shared its threads with the decoding, gave up when none was free within a second, and reported the whole folder as unreadable, so new files were not added. Folders are now walked on threads of their own.

## [0.12.0] - 2026-12-18

### Added

- The library can show pictures in their own shape instead of square tiles: a button beside the sort buttons packs them into rows that fill the width, as photo sites do. A panorama or a long strip is cropped to 3:1. rosier reads each picture's size from the start of the file in the background the first time you switch, keeps it in its library database, and leaves the square grid as fast as before. Formats whose header it does not read (TIFF, AVIF, HEIC, JPEG XL, RAW and videos) take their shape from their thumbnail once it is made. The choice is kept when rosier restarts.
- Netpbm pictures: PBM, PGM, PPM and PNM, PAM with or without transparency, and floating-point PFM. They show in the library and open like other pictures.
- You can look around in 360° and 180° pictures and videos on a flat screen, without a headset. Drag to turn, Ctrl + wheel to see closer or wider, and 0 to look straight ahead again. V steps through 360°, 180° 3D side by side, 360° 3D top and bottom, 180°, 360° 3D side by side and 180° 3D top and bottom, then back to flat; 3D videos show the left eye only. A picture with Photo Sphere metadata (GPano) opens as 360°, and a video named as VR players expect (`_180_LR`, `_360_TB`, `_3dh` and so on) opens in its mode, while a number in a title such as "Episode 180" does not; other files stay flat until you press V.
- Bookmarks in books, as in Kindle. While the bars are out, a white ribbon hangs from the top corner of the pages (the top left in a book read right to left); clicking it, or pressing D, bookmarks the pages on screen. The ribbon turns pink, shows with the bars like the rest of the controls, and clicking it again takes the bookmark away. The book menu lists the book's bookmarks with a small picture of each page: a click goes there, and × takes the bookmark away. A book with bookmarks shows a small pink bookmark on its tile.
- In a two-page spread, a wide page (two printed pages scanned as one picture) shows alone, and the pages after it pair from the next one on. rosier reads the page sizes when it opens the book, so the pairs do not change while you read. In vertical scroll a wide page takes the width of both pages.
- Shift+B, or "Shift pairs by one page" in the book menu, moves the pairs of a spread by one page from the pages on screen, for a book whose pairs come out of step, as after a missing page. rosier keeps this for each book until the file changes.
- The mouse's back and forward side buttons go to the previous and next file or page.
- Private mode, with Ctrl+Shift+N: while it is on, rosier keeps no history. Where you stop in a video or a book, what "Continue watching" lists and the session (the last place you viewed) are not written. Favorites, stars and bookmarks you set are still kept, and so are thumbnails. The library's status bar and the player's top bar show that the mode is on; it is off each time rosier starts.
- The info panel (I) shows the prompt of a picture made by an AI image generator: the prompt, the negative prompt and settings such as steps, sampler and seed, with a button to copy each prompt. rosier reads what AUTOMATIC1111 and Forge write (PNG text, or the Exif comment of a JPEG or WebP), ComfyUI's node graph and NovelAI's PNG text.
- Ctrl+R turns the picture on screen a quarter clockwise, and Ctrl+Shift+R a quarter back. rosier keeps the turn in its library database and never writes to the file; the picture's tile turns with it, and the turn stays after a restart.
- The info panel (I) shows the picture's histogram, red, green and blue drawn as photo editors draw them, with the share of clipped highlights (a channel at 255) and clipped shadows (black). O, or "Show clipping" in the panel, puts red over the clipped highlights of the picture on screen and blue over its clipped shadows. Both look at the picture as it is shown, fitted to the screen, and change no file.
- "Split wide pages" in the book menu shows a wide page (two printed pages scanned as one) as its two halves, one after the other: the right half first in a book read right to left. Bookmarks, the page reading stopped at and Shift+B keep to the book's own pages, so they stay put when the setting changes. Vertical scroll shows wide pages whole.
- "Crop margins" in the book menu shows book pages without the plain white or black border around them, so the drawing fills more of the screen. rosier finds the border on each page as it decodes it and changes no file. A page printed to its edge, or nearly blank, is shown whole. The setting holds for every book and is kept when rosier restarts; vertical scroll shows the pages as they are.
- A-B loop for videos. The A-B button right of the video's length puts a pink span over the whole seek bar, with an A and a B mark at its ends: drag them in to set the part that repeats. The two marks cannot pass each other. A second click on the button ends the loop.
- Animated PNG plays like an animated GIF, and files named .apng show in the library.

- rosier reads RAR (CBR) and 7z (CB7) comic archives and PDFs as books, as it reads CBZ. A .cbr that is a ZIP inside, as many are, opens too. An archive that keeps several volumes as CBZ, CBR or CB7 files reads as one book, the volumes in name order. Archives with a password are not read.
- Sorting runs both ways. Clicking a sort button sorts descending (the newest, largest or last name first), clicking it again sorts ascending, and a third click goes back to the list's own order. The button shows ↓ or ↑, and the direction is kept when rosier restarts.
- A video's volume goes up to 150%, to make quiet videos louder. The volume bar marks 100%, the level the video was recorded at.
- A book opens where you stopped reading it, also after rosier restarts. Its tile shows how far you read, and "Continue watching" lists it with the videos you stopped part way. A book you closed on its cover, or read to its last spread or page (in vertical scroll, to the end of the column), opens at the cover again. Stepping back into a book from the next one still lands on its last page.

### Changed

- Past the last page of a book, rosier opens the next volume: the next book of the same folder by name (vol2 after vol1, vol10 after vol9), whatever order the library lists them in. Back from the first page is the volume before, at its last page. Until now it went to the next tile, which with a sort by date or size, or with pictures in the folder, was often something else. With shuffle on, or after the last volume, the next tile still follows.
- A video's volume is now a vertical bar that comes up over the speaker button while the pointer rests on it. The volume slider at the right end of the player bar is gone, so the seek bar is longer. The wheel over the speaker turns the volume up or down by 5, and a click on the speaker still mutes.
- Going back to the library from the viewer selects the file the viewer showed last and scrolls to it. Until now the selection stayed on the file you opened, so after moving on with the arrow keys, Enter opened that first file again instead of the one you had reached.

### Fixed

- A session that names the panes' folders but no file, such as one written by hand, reopens the viewer again. Since 0.7.0 rosier counted every file of such a session as gone and opened the library.
- On Windows, macOS and X11 the picture in picture window stays above the main window. It went behind as soon as the main window was clicked, for example from its own Library button, and only KDE kept it above.
- A change made just before quitting, such as the file on screen or the number of panes, is in the next session. The session was written every second, and quitting wrote only where videos stopped.
- A slideshow goes on past a video that cannot be played. It waited for that video to end, which it never did.
- On Linux, pictures written into a new folder right after it was made show up. They came before the folder's own watch and went unnoticed until something else changed.
- A pane whose last file went shows nothing, instead of that file's picture, while the other panes keep theirs.
- A picture that could not be opened while it was still being copied in opens once the copy is complete.
- On Windows, a rosier registered for "Open with" by an earlier version adds the file types it did not know then, such as Netpbm.
- Played in order, the only video of a folder stops at its end instead of starting over.
- In a slideshow that fades, a wide picture before a tall one fades out at its sides too. They stayed until the end of the fade and then vanished at once.
- A source on a drive that was not plugged in when rosier started is watched and read once the drive is back.
- A video playing in a window that draws nothing (minimized) no longer keeps its frames waiting, which took around a gigabyte at 1080p.
- Actual Size shows a video at its own size. It used the size of the picture shown before it.
- Back in the library from the viewer, the file the viewer showed last is selected even when files arrived or went while it was open. Before, another file could be selected, because the grid's rows were checked before they were rebuilt for the new files.
- HDR pictures (AVIF, HEIC and JPEG XL in PQ or HLG) are tone-mapped to the screen, as HDR videos already were. Every part brighter than an ordinary white came out white, so skies and lights lost their detail. A 12 MP HDR AVIF takes about 0.15 s longer to show, and an HDR JPEG XL about 0.25 s longer. On macOS with Homebrew's mpv, the tone mapping does not build, and HDR pictures show as before. Thumbnails of AVIF, HEIC and JPEG XL files made by an earlier rosier are made once more, so their tiles are tone-mapped too.
- An animated JPEG XL opens (its first frame, as with other JPEG XL files). It waited 15 seconds and then showed "Can't read": libjxl, under the demuxer FFmpeg chose for an animation, failed on every packet and never gave up.
- A PDF with a line or other bytes before its "%PDF" header opens as a book, as other readers open it. rosier looked for the header only at the very start, and tried such a file as a ZIP.
- A picture opened from the library keeps going through the list the library showed after rosier restarts. rosier saved only the picture's folder, so after a restart the pane went through every file of that folder in name order: with Photos selected, the next file could be a video, and a sort by size or date was lost.
- When rosier cannot read a video's length, it tries once more a second later. One failed read, for example on a file still being copied in or on a busy PC, left the tile without its length until the file changed again or rosier restarted.
- A drag on the seek bar keeps following the pointer when it strays off the bar. Before, the knob stopped where the pointer left the bar, so a quick drag past an end stopped short of the start or the end of the video.
- The About button's tooltip no longer stays on top of the About dialog. A tooltip that was showing when you clicked the button stayed there until something else made rosier redraw the window.

## [0.11.0] - 2026-12-14

### Added

- The About dialog links to rosier's privacy policy, in English and Japanese, at https://nao1215.github.io/rosier/privacy/. It describes the library, cached media, viewing history and diagnostic output that rosier keeps on your PC, and how to delete them.
- Windows: rosier is on the Microsoft Store, for x64 PCs. The Store package declares the Start menu entry and the "Open with" file types itself, so a rosier installed from the Store does not write them for your user.

### Fixed

- Windows: since 0.10.2, adding rosier to the Start menu from the first screen, or starting a rosier.exe that was moved, briefly opened a black console window for the PowerShell that writes the shortcut. PowerShell now runs without a window.
- Windows: after the viewer lets go of the console it was started with, it also clears its standard input, output and error handles. They kept the closed console's handle values, which Windows can reuse for a file opened later, so a log line could have been written into that file.
- A library folder that holds rosier's own data and cache folders no longer takes rosier's thumbnails in as photos. On Windows both sit in `%LOCALAPPDATA%\rosier`, so adding your whole user folder showed a growing number of small JPEGs with hash names, and each one got a thumbnail of its own. Writing a thumbnail also no longer starts a rescan of the library.
- A picture opened from Favorites now goes on to the next tile the grid shows. It went through every favorite in the order they were added, so with Photos selected a favorite video could play next, and a sort by date or size was ignored. Taking a favorite out or putting one back while viewing keeps that list.
- Zooming a picture with Ctrl + wheel keeps the spot under the pointer in place on Windows and macOS, and on Linux desktops where rosier draws the title bar. The zoom centered on a point 36 px below the pointer, the height of that title bar. Full screen was not affected.
- A video copied over by another file of the same name no longer keeps the old video's length on its tile, its place under Continue watching, or its watch profile. rosier reads the new length, and the new video starts from the beginning. Before, the new video could start from where you stopped in the old one, possibly past its end.
- The library now rescans when the system says it lost track of changes in a watched folder. On Windows this happens when a large copy overflows the folder's change buffer, and rosier ignored it, so the last files copied could be missing from the library until something else changed there.
- A picture that another program writes over while rosier shows it now shows again once the folder is rescanned. The pane kept the picture it had decoded, so an image generator's output or an exported file looked unchanged in the viewer while its tile in the library already showed the new one. A video being written to is not reloaded, since a recording would start over at every rescan.
- A file written over by another of the same size within the same second is now seen as changed. rosier compared sizes and modification times in whole seconds, so it kept the old thumbnail, even after a restart, and the viewer kept the old picture. The index now keeps the fraction of the second too. The first scan after this update reads it for every file without treating any file as changed, so no thumbnail is made again and no date taken or resume point is lost.
- Zooming into a large picture in quick steps no longer leaves it blurred. Each step asks for a sharper decode, and when a smaller one finished after a larger one, it replaced the sharper picture on screen; rosier then took the picture as sharp enough and did not decode it again.
- Windows (ZIP and Scoop): when rosier cannot make its Start menu shortcut (PowerShell blocked, or the Start menu folder not writable), it still adds itself to "Open with" for pictures and videos. The failed shortcut stopped the registration, so neither was added.

## [0.10.2] - 2026-12-13

### Fixed

- Clicking a folder's × in the sidebar no longer leaves its tooltip showing over the dialog that asks whether to remove the folder.
- Windows: starting rosier from Explorer or the Start menu no longer leaves a black console window open next to the viewer for as long as it runs. rosier.exe stays a console program so that `rosier list` and the other commands print to the shell; the viewer now lets go of the console when Windows opened it for rosier alone. Started from a shell, the viewer keeps the shell's console and its log output goes there as before.

## [0.10.1] - 2026-12-11

### Changed

- The README says that installing with Scoop brings no SmartScreen warning. The app is the same as 0.10.0; this release also gives tools that pin rosier a tag with the latest screen tests.

## [0.10.0] - 2026-12-11

### Added

- Windows: rosier is offered under Explorer's "Open with" for the pictures, videos and books it shows (.zip left out, mostly archives), and listed in Settings > Default apps. The first screen's "Add rosier to the app menu" and `rosier install-desktop` register it for the current user, as the Linux app menu entry does; a rosier added before gets it on its next start, and a moved rosier.exe is followed. No file type's default app is changed.

## [0.9.2] - 2026-12-11

### Fixed

- Windows: tiled pictures (HEIC and AVIF made of tiles, as iPhone photos are) showed "Can't read". The libmpv in the Windows zip is built from FFmpeg's development tree, which puts tiles together itself as FFmpeg 9 does, and rosier took it for an older FFmpeg and assembled the tiles in a way that never started.
- Windows: the info panel, the dialog that removes a folder and the list of folders on the first screen showed folders as `\\?\C:\...`, the form Windows uses inside programs. They show `C:\...` now; the library is not changed.

## [0.9.1] - 2026-12-10

### Removed

- The Intel Mac build. Homebrew no longer builds Intel packages of libmpv and its dependencies, so building them from source took longer than the release allows. The Apple silicon build, Linux and Windows are unchanged. v0.9.0 was tagged but never published for this reason; this release carries its changes.

## [0.9.0] - 2026-12-10

### Changed

- The player bar's shuffle button becomes the play order button, its icon saying which order, unlit: in order stopping after the last item, shuffled, round and round (after the last the first, as before), and for a video that one again and again (a picture skips it: it would only stay). Each press or R goes to the next. The slideshow button is gone: Play and Pause start and stop the pictures. A video now plays to its end and the next item follows, unless the order is one again and again, where it loops (it looped whenever the slideshow was off).
- The button that hides a folder in the sidebar shows an open eye, as a visible tile's does. It showed a crossed-out eye.

### Fixed

- A video stepped to from a picture, which starts paused, always shows its first frame. Now and then libmpv decoded it but never handed it over, and the picture before stayed on screen; a paused video whose first frame has not come after half a second is now sought to where it is, which brings it.
- A picture dragged onto the filmstrip or the controls keeps following the pointer, and letting go of the button over them ends the drag. The picture stopped where the pointer entered them, and the drag stayed held until the pointer moved again.
- In the filmstrip, the first and last pictures grow to the biggest size under the pointer like the others. The one next to them did, as the middle of the magnification was kept off the ends.
- Shuffle in a folder read as pages (two side by side, or in vertical scroll) keeps the pages: the pictures go in a random order made once, the one on screen first, and pair and follow each other in it; turned off, the list's order comes back on the same picture. It used to show one picture at a time, the column's picture stretched over the pane at the column's lower resolution, until the next step.
- A picture decoded for a smaller pane is decoded again when its pane grows (2 panes to 1, a larger window), and a column's pages too. It stayed blurred until the next picture.
- The picture in picture window shows each pane as the main window does: a book in vertical scroll as its column of pages, and a picture with its fit (Fill, Stretch, actual size) and zoom. It showed every pane's current picture fitted, so a book scrolling down a column in the main window turned pages one by one in it.
- On KDE under Wayland the picture in picture window stays above the others, as it does elsewhere: picking a file in the library for it brought the main window over it and hid it. Under Wayland both windows had no title, so KWin could not find the one to keep above, and the task bar showed rosier's window without a name.
- Tiled AVIF and HEIC pictures (HEIF grids) open with a libmpv built on FFmpeg 9, as Homebrew's on macOS is. They said they could not be opened: FFmpeg 9 puts a grid together itself and gives its tiles no frames of their own, which rosier assembled. A grid that shares a tile with its alpha grid still cannot be opened there, by FFmpeg itself either.
- On macOS and Windows the picture in picture window has no system title bar (macOS keeps its traffic lights over the picture). It had one, white on macOS.

## [0.8.0] - 2026-12-08

### Added

- On the first screen, Enter presses the button that wears its keycap: "Add folder…" until a folder is listed, then "Open".
- In vertical scroll, Ctrl + wheel and Ctrl + plus or minus make the column of pages wider or narrower, up to the pane's width. The width holds while the book stays open, and the page in the middle of the pane stays there.
- A pane too narrow for its whole player bar keeps the rest in a "…" menu at the end of the bar, and a narrow window's top bar does the same with the view settings, sync and picture in picture. They used to be left out.
- A video's keys say what they did, for a moment, where the position note shows: the speed ("1.5×"), the volume or that it is muted, the subtitle or audio track picked with C or A by name, and the chapter Page Up or Down goes to.
- The language menu starts with "Follow the system", which forgets the language chosen before and goes back to the system's.
- Ctrl+0 says whose stars it took off, in the status bar or over the pane. The fit menu shows the 0 key beside Actual size.
- The picture in picture window takes Space (play or pause) and Left and Right (previous or next) for the focused pane.

### Changed

- In a book read right to left, Left turns to the next page and Right back, and the bar's previous and next buttons follow; Page Down and Space stay next whatever the direction. The shortcut sheet says which way the arrows go.
- With shuffle on, Left goes back through the pictures in the order they were shown, and Right then forward through them again. It used to step to the picture before in the list, which had not been shown. Past the first one shown, Left picks another at random.
- In the library, Page Up and Page Down move the view by as many rows as the selection, so the selected tile keeps its height on screen.
- The first sort button names each list's own order: Path, Added (favorites), Most stars (rated) or Recent (videos to continue). It said Name everywhere.
- The button at the bottom of the sidebar shows rosier's icon instead of a heart, with the tooltip "About rosier · Support". The fade button's tooltip says it applies to every pane.
- The banner shown while picking a file for a pane says what happens: the file opens in that pane and steps on through the list shown, which may span folders (it said it would play the file's folder). The remove dialog and `rosier remove --help` also name the files hidden one by one among what is forgotten. In Japanese, Space reads 一時停止 (pause) rather than 停止, and actual size is 実寸 everywhere.
- A file the viewer cannot show says why under "Can't open this file" (it read "Can't play this file", also for pictures): it is no longer there, there is no permission to read it, a video with no libmpv on the system to play it, or its contents could not be read (a damaged file, or a format rosier does not read), with the file's name below; the picture before it no longer stays on screen. A file in a folder that can no longer be read stays in the list, said to be unreadable, instead of being taken for deleted.
- The library's status bar names the selected file and its size, so moving with the keys shows what is selected without hovering the tile; and it says "Checking folders…" while folders are being read, so a folder just added does not look empty or failed while its files come in. A long name is cut short rather than pushing the sort and tile-size controls off the bar.
- Stepping through pictures by hand (keys, wheel, Home and End) shows for a moment where it landed, the counter and the file name, at the top of the pane. Going past the last picture says "Back to the first" (and before the first, "To the last"): the viewer goes round, which the library's grid does not, and it used to do so without a word. A slideshow's own picture steps show nothing.
- After scrolling the library with the wheel, the keys go on from what is in view: Page Up and Page Down page from the first tile on screen, and the first arrow press selects that tile. They used to jump back to the selection left wherever the grid had been, often far away.
- In a split, the wheel over a pane makes it the focused one, as a click does. The wheel moved the pane under the pointer while the arrows kept moving the pane focused before, so turning the wheel on the right and then pressing Right moved the left pane.
- A library folder that is not there (a drive taken out, a folder moved) or that has folders or files rosier cannot read now says so under its name in the sidebar, with what to check (the drive, the permissions), and a short note names it when it first happens. Before, its files just went missing, or the old list stayed, with nothing to say why. The mark goes away once a scan reads the folder in full again.
- The shortcut sheet (?) lists only the keys that work where it opens: the library's over the library, the player's in the viewer, with a video's in place of the keys only pictures use while the focused pane plays one, and full screen alone on the first screen. It showed all three groups everywhere, more than half of them keys that did nothing there. The four arrow keycaps no longer run into their label.
- While the shortcut sheet or the sponsor dialog is open, keys no longer act on the screen behind it: Page Down used to move the library's selection and Ctrl+1 to 5 gave stars. The arrows, Page Up/Down, Space, Home and End scroll the sheet instead. With a menu open (language, book layout, fit, speed or tracks), Esc closes the menu instead of leaving the viewer or full screen. The keycaps for Home and End are printed as on the reader's keyboard (Pos1 and Ende in German, Début and Fin in French, Inicio and Fin in Spanish, Fine in Italian).
- The × on a folder in the sidebar asks before taking the folder out of the library. It used to remove it at once, and with it the folder's stars, favorites and playback history, which adding the folder again does not bring back. The dialog says so and that the files stay on disk; Enter removes, Esc or Cancel keeps the folder. The × also has a tooltip now.
- Page Up, Page Down, Home and End work in the viewer as in the library: for pictures and books they go to the previous or next picture or page (a screen in vertical scroll) and to the first or last. In vertical scroll, Up and Down scroll the column a little. They did nothing before, or changed the volume. A playing video keeps them for chapters and volume. The shortcut sheet and the README list them.

### Fixed

- The bar at the bottom of the viewer stays up while the pointer rests on it, as the top bar does. It hid after 2.5 s even with the pointer on a button, taking the button's tooltip with it.
- A folder's first screen of thumbnails is about a fifth faster again (0.25 s back to 0.20 s for 20,000 photos): the rows past the screen are made only once every tile on it has its thumbnail, instead of alongside them, and the app icon by the sponsor button comes pre-scaled instead of being shrunk from 1024 px on the first frame.
- The helper processes that read HEIC, AVIF and JPEG XL files and video frames no longer stay for good after a burst: a spare one ends after 20 s unused, all but the last one used, each giving back 30 to 80 MB.
- Taking the last favorite out while it shows from Favorites no longer leaves the picture on screen with a counter of "1 / 0": the pane empties, and with nothing left in any pane the library opens. Page Up and Page Down over a video without chapters go to the previous or next file, as over a picture, and the shortcut sheet says so; they did nothing. A view kept for the next picture (Z, or zoom and pan in sync) no longer leaves a smaller picture panned off the pane, zoomed in or not, and dragging a synced pane no longer pans the other one past its picture's edges.
- With a menu open (language, fit, book, speed, tracks, panes), Down and Enter no longer act behind it: in the library they moved the selection and opened a picture. Scrolled away from the selection with the wheel, the first F, Enter, Ctrl+1 to 5 or Ctrl+0 selects a tile in view, as the arrows do, instead of acting on the file off screen.
- A picture edited by another program (its date taken changed, say) has its date taken read again on the next scan, so sorting by date taken follows it; the old date stayed for good, and a picture first read without a date stayed without one.
- Pressing the library's scroll bar a few pixels beside its thin thumb grabs the thumb, as pressing on it does; it counted as a click on the track and jumped the list.
- On the first screen, dropping pictures or videos from several folders lists each of their folders; only the first file's folder was listed. The drop area says that a dropped file brings its folder. A subfolder's button in the sidebar is an eye with a tooltip, since it hides the folder; it was the same × as the source's, which removes a folder from the library after asking.
- The player bar, once faded out, no longer takes clicks and the wheel: a click on an invisible seek bar jumped in the video, and the wheel over it changed the time or the volume instead of the picture. In a folder's vertical column, the info panel follows the picture at the top as it scrolls; it kept showing nothing after the first.
- Going from 2 or 4 panes back to one (1) keeps the pane you were looking at, with its picture, page, zoom and playing video; it kept the first pane and dropped the others. A picture still loading in the kept pane arrives there.
- With zoom and pan in sync (Y), stepping one pane to its next picture keeps the view the panes share; the stepped pane went back to the fitted view while the other stayed zoomed in.
- Stretch draws the picture over the whole pane; it used to keep the picture's shape inside the stretched box. A picture larger than the pane at Fill or actual size can be dragged to see the rest, as far as its edges; dragging needed a zoom in first. Over a picture, Up and Down no longer change the volume, which only a later video heard.
- In the favorites (or 3 stars and up), taking a file out with F or fewer stars selects the file that took its place, or the one before at the end of the list; the selection used to jump to the first file, so the next F removed a different one. The heart on a tile selects that tile, so Ctrl+1 to 5 pressed next go to it and not to the tile selected before. Ctrl+F (and Cmd+F) no longer toggles a favorite as F does.
- Stars and favorites given in the viewer go to the picture on screen. Right after a step, while the next picture was still loading, the old one still showed but Ctrl+1 to 5, F and the bar's star and heart marked the new one, unseen; they now wait until it shows. A slideshow's time for a picture starts when the picture shows, so a slow one is no longer skipped before it appears.
- Stars, favorites and files hidden one by one are saved one after another in the order they were made. Each change was saved on its own in the background, so quick changes of mind could be saved out of order and the library come back with an older value; and a save that failed did so silently. Quitting now waits up to 5 seconds for the last ones to be written, and a failed save says so, in the status bar and over the viewer.
- On Windows the library (stars, favorites, playback history, the session) lived in the temporary folder, which disk cleanup may empty: Windows sets neither HOME nor XDG_DATA_HOME, and rosier fell back to it. It now lives in `%LOCALAPPDATA%\rosier`, with the thumbnail cache in `%LOCALAPPDATA%\rosier\cache`. The first start of the viewer copies an existing library there from the temporary folder, or from `.local\share\rosier` under the user's folder where Git Bash had set HOME, and leaves the old files as they were. Until that copy is made (not while an older rosier has the old library open, and not if it fails), the viewer and the `add`, `remove`, `scan`, `list` and `info` commands keep using the old library where it is. With XDG_DATA_HOME set, or with neither LOCALAPPDATA nor HOME, the library is not copied. Linux and macOS keep their folders (only XDG_CACHE_HOME set to the same folder as XDG_DATA_HOME now puts the cache in `rosier/cache`).
- rosier no longer quits while paging fast through a big library (seen holding Page Down over 20,000 photos on a 2- or 4-core machine, about one run in two). gpui panicked in its texture atlas: a thumbnail scrolled off screen was released before the frame that had just made room for it was shown. Released pictures are now let go of after the next two frames.
- Where a video stopped is no longer lost when the player is left, or rosier quits or its window is closed, within 5 seconds of the last save: it was saved only every 5 seconds, and not at all while the library showed. Leaving the player (Escape, a dropped folder, or closing picture in picture over the library) and quitting now save it, after the stars and favorites given before. A failed save says so in the status bar while rosier is open, and on standard error when quitting.

## [0.7.0] - 2026-12-07

### Added

- Pictures and videos can be hidden one at a time: the eye on a tile (shown on hover) hides the file from the library, leaving it on disk. The tile stays, dimmed, until you move to another list, so it does not disappear under the pointer. "Hidden files" in the sidebar lists them, and the eye there shows a file again. A hidden file still opens from a file manager.
- `rosier add PATH...` registers existing folders without opening the viewer or scanning files; adding a parent keeps its child sources' records.
- `rosier remove PATH...` unregisters folders and reports the stars, favorites and watch records removed with them. `--dry-run` shows the counts without removing anything; media files stay on disk.
- `rosier list [--json]` lists registered folders with present and missing item counts, including while the viewer is open.
- `rosier scan [PATH...] [--json]` updates all sources or the registered paths given, reporting added, changed and newly missing files for each source, and the folders or files it could not read.
- `rosier info [--json]` reports the version, platform, storage paths, database counts, cache usage, libmpv availability and whether the viewer is using the database. It does not create a database.
- A ? button in the title bar opens the keyboard shortcuts, which only the ? key opened before.
- A video's player bar has a speed button (1×): a click opens the speeds from 0.25× to 4×. It lights up when the speed is not normal. In a narrow pane it is left out with the sound controls, and the speed shows as before when it is not normal.
- The first screen shows rosier's icon, and the place to drop folders has a clear dashed edge and a folder in the middle.
- Pictures named .jfif or .jpe (JPEG under other names; browsers on Windows long saved downloads as .jfif) show in the library.
- Videos in .m2ts and .mts (camcorders), .mpg and .mpeg, .3gp (phones) and .ogv show in the library and play.

### Changed

- Video lengths for the tiles are read three at a time and saved in batches, about 5.6 times faster: with an empty database, the 9,510 videos of a real library took 62 s instead of 347 s. The library also redraws once per batch instead of once per video.
- `add`, `remove`, `list`, `scan`, `info` and `install-desktop` are command names: a folder with the same name must be opened as `./add`, for example. Unknown options and unknown bare names that are not existing paths now return exit code 2.
- `add`, `remove` and `scan` stop with exit code 4 while rosier runs on the same database, and rosier started during one of them waits for it to finish: the viewer does not reread a database changed under it.
- A slideshow in vertical scroll moves the pages down steadily, a pane's height per interval, instead of jumping most of a screen each beat. At the end of a book it waits one interval, then goes on to the next item.
- The wheel scrolls a column of pages a third as far: about 120 pixels a notch, where it was about 360.
- Corners and spacing follow a few fixed sizes: buttons, check boxes and badges lost odd radii, the sidebar's rows line up with its headings, and the file details panel lines up with the button that opens it.
- A picture opened from a file manager or the command line shows sooner in a large library. With 270,000 files indexed it reached its pane about 330 ms after start, and now about 50 ms: the picture shows before the rest of the library is read, the folders are registered for watching on their own thread, and libmpv loads off the main thread. The library itself is read about 15 ms sooner, its paths sorted on every core.
- Adding a folder of JPEGs without Exif (screenshots, edited or downloaded pictures) no longer reads every file to its end to look for a date taken. The Exif reader went on through the whole compressed image when no Exif came first; rosier now stops at the image data. A library of 20,000 such 4 MB pictures was busy with "dates taken" for 22 s and is now ready in under a second.

### Fixed

- The viewer gives up on a file that was moved or deleted since the last scan as soon as it fails to open: the next file shows at once, and when the whole folder is gone and no pane has anything left, the library opens. Before, it showed "Can't play this file" or waited for the next rescan. At start, whether the last session's files are still there is checked off the main thread, so an unplugged or sleeping drive cannot hold up the window.
- Thumbnails for the rows just past the screen are made ahead again, so Page Down and scrolling land on filled tiles instead of empty ones (most visible with thousands of videos). Rows past the screen were meant to be requested as part of the list's overdraw, but the list draws those rows only on its first frame after a rebuild.
- A rescan finishing while the library grid is scrolled down (for example while paging through a folder that is still being read) leaves the grid where it was; it used to jump back to the top. End now reaches the last row right after such a rescan, where it stopped about a page down, and Page Down and the arrow keys bring the selected tile fully into view. After sorting, the grid scrolls to the selected tile.
- The sidebar keeps its scroll position after the viewer; it used to start again at the top.
- Starting rosier again after the picture it last showed was moved or deleted (often one opened from a file manager) opens the library, where the viewer stayed on "Loading" for good. The same happens when every file the viewer shows goes while it is open and its folder has nothing left to show.
- Videos stored sideways with a rotation tag, as phones store videos shot upright, no longer close rosier when they play, and their thumbnails show instead of failing. libmpv's software renderer failed an assertion when it turned a frame a quarter itself; rosier now renders the stored frame and turns it.
- SVGs without text no longer wait for every system font to load before they show; the fonts load on the first SVG that draws text. Loading them took about 11 s on a Windows CI runner.
- Broken HEIC, AVIF, JPEG XL and video files no longer leave pictures and thumbnails loading forever or a decoder busy on a CPU core.
- Glass controls, filmstrips, the library backdrop and small pictures shown enlarged no longer pick up a thin line of another picture's color along their edges.
- A picture that makes its decoder panic is shown as unreadable, where the decode worker stopped and the picture and its thumbnail stayed loading. Tiled TIFFs with separate color planes, on which the TIFF decoder asserts, are the known case.
- Tiled HEIC and AVIF pictures, including iPhone photos, show the full image instead of an embedded thumbnail.
- Rotated or mirrored HEIC and AVIF pictures no longer crash the viewer; their clean aperture, rotation and reflection are applied in the stored order.
- A source folder whose own path or parent cannot be read counts as unreadable and keeps its indexed items, where a failed metadata check could mark every item missing.
- JPEGs with stray bytes between segments still show their date taken, where the Exif reader stopped before reaching the next marker.
- CLI lock errors caused by permissions or paths return exit code 1 with the original error, where they returned code 4 and asked to close rosier even when it was not running.
- Vertical scroll stops decoding an animated page again once its requested size has been tried, where the animation memory limit could keep it smaller and trigger the same decode endlessly.
- Zoomed pictures in a recreated split pane ignore late full-resolution decodes and detail cut-outs from the pane that closed, where matching entry indices could let old pixels into the new pane.
- Switching to vertical scroll keeps the previous picture ready for reuse, where its GPU image was released even though it remained in the ready cache.
- Refreshing the library during a fade keeps the fading picture uploaded, where clearing the ready caches could release an image still used by the fade.
- Vertical scroll in a recreated split pane ignores late pages from the pane that closed, where a request for the same path could replace the new pane's page and clear its pending decode.
- Pictures let go of during a key press or mouse event leave the window's GPU memory: the full-detail cut-out once zoom returns to fit, a picture that finished fading, the frame of a video tile preview when the pointer leaves it, a seek preview when the next video starts, a vertical-scroll page that arrives after the view moved on, and a replaced seek preview. They were released while the window was being updated, which removed them only from other windows, so each stayed until the viewer quit.
- In vertical scroll, a page taller than most (such as a long strip or a narrow page) is decoded again once its shape is known, where it stayed at the size guessed for an ordinary page and showed slightly soft: a 600 × 900 page was drawn 860 pixels tall from an 813-pixel decode.
- Files in a folder that cannot be read (no permission, an I/O error) are no longer marked missing on a rescan, which hid them and dropped them from the library; they stay as they were, and the rest of the folder is still indexed. A file deleted while the folder is read is simply gone. A source folder that is not there at all (a disk taken out) still hides its items until it is back.
- An MPEG-TS video with a single keyframe plays from the start, where it showed nothing.
- Reducing the split closes menus belonging to panes that went away, where an open fit or book menu could crash the viewer.
- A book still opening when files before it disappear keeps opening the same book, where the changed list could make it crash.
- Video tile previews stop when the library changes, where a delayed preview could play the wrong tile or crash after a file disappeared.
- Deleting the shown photo loads the replacement photo's own pixels, where the old photo could be cached under the replacement's name.
- Adding a parent of a source folder combines their files and keeps favorites, stars and playback history, where every later scan of the parent could fail.
- Removing the playing video or book from the library or favorites opens the next item (paused while the library is on screen), where selection moved on while the old video or pages stayed.
- A picture decoded ahead while the library changes follows its file, where the next picture could show a deleted file's pixels.
- Recreating a split pane ignores work left over from the pane that closed, where a late image could replace the new pane's picture.
- Graphics memory no longer grows while browsing. Pictures let go of during a key press or a click (stepping through pictures, turning book pages, closing split panes) were never freed from the main window.
- A seek preview that cannot read its video waits for the pointer to move to another time, where it kept trying in the background.
- Closing picture in picture while the library is open pauses the videos, where they kept playing out of sight.
- Still WebP pictures with an EXIF rotation show upright in the viewer and thumbnails, where they lay sideways with their width and height reversed.
- Zooming a camera RAW preview uses its original upright dimensions, where a reduced decode made actual size too small.
- The keyboard shortcuts no longer scroll when they fit the window, and the wheel over them or over the sponsor dialog no longer scrolls the library underneath.

- Two pages side by side in a folder pair only pictures: a video or a book among them stands alone, where turning the pages skipped it, and opening it showed the picture before it instead. The same in vertical scroll, where a video's row now plays it.
- Another book opens at its cover, not at the page the last book was left on.
- A broken page leaves the other page of its spread shown, where the whole spread showed an error.
- In vertical scroll, a key step that reaches the end of a book stops there, so its last screen shows; the next step goes on to the next item. Likewise at the top.
- Taking the shown picture out of the favorites it plays shows the next favorite. The picture stayed on screen while the pane had moved on, so the next F or star went to a picture not shown.
- When the shown file is deleted, the pane shows the one that took its place, where the deleted picture stayed and could later show under another file's name.
- A pane opened from the library keeps going through the library's list when files come and go, where it fell back to the picture's folder alone.
- A book open in vertical scroll while files before it come or go keeps reading the same book, where it could read pages of another file or crash.
- With shuffle on, the next step picked before the list changed is picked again, where it could point past the end and stop the slideshow, or repeat the picture just jumped to from the filmstrip.
- A filmstrip that goes away under the pointer (a video shown, the pane made smaller) lets go of it: the controls hide again and the strip no longer slides on by itself.
- A photo opened from a file manager (or the command line, or dropped on the window) goes on through its folder with the arrow keys. When its folder was new to the library, the viewer held that photo alone and the arrows did nothing, even after the folder was read.
- When the library changes while a picture is shown (a rescan finds new files), the next picture is decoded ahead again, where stepping to it waited for its decode.
- Holding the slideshow interval's - or + no longer adds one more step when let go, and pressing it again quickly no longer steps twice as fast.

## [0.6.0] - 2026-12-05

### Added

- A filmstrip over a picture: the pictures around it in a strip above the player bar, the one under the pointer magnified and its neighbours less so, overlapping near the pointer like the macOS Dock. A click shows that picture; resting on either end slides the strip, slowly at first and faster the longer the pointer stays. It shows only in a pane at least 560 x 360.
- The sponsor dialog also shows rosier's version, copyright and license, with links to the licenses of what it is built from and to its source.
- Holding the slideshow interval's - or + keeps changing it.

### Changed

- Opened from the library, a pane goes through the pictures as the library lists them, across folders in the All view, instead of only through the picture's own folder; at the end of a folder the next picture is the first of the next folder.
- The player bar is shorter: fit, view lock and book view moved to the top bar, whose layouts are now one button that opens a menu of the four. Browse sits apart at the top left, and the file details button at the top right; the details panel shows the folder and the position too, in place of the label over the picture, and has a close button.
- One star shows on the bar at rest (with the rating beside it); under the pointer the bar grows to hold all five, lit up to the one a click would give.
- With several panes there is one bar, in the chosen pane, and none when that pane is empty.
- rosier holds much less memory: one 12 MP photo opened peaks at about 610 to 670 MB instead of about 1,050 MB. The C libraries' allocator keeps two arenas instead of one per thread, and rosier's own allocator hands freed memory back at once.
- A narrow window or pane leaves out the controls that do not fit (first the slideshow's, then favourite and stars) instead of letting them overlap.
- AVIF, HEIC and JPEG XL pictures, and the thumbnails of videos and these formats, no longer wait up to 0.2 s for mpv to close after the picture is ready. A 12 MP AVIF opens in 0.30 s instead of 0.30 to 0.52 s (most often 0.5 s), and its thumbnail takes 0.34 s instead of up to 0.54 s.

### Fixed

- The filmstrip no longer keeps every thumbnail it slid past: they stayed marked as on screen, so the thumbnail cache never let them go and memory grew the longer the strip moved (a slideshow with the strip, too).
- Near the ends of the filmstrip the thumbnails no longer jump as they slide past the pointer; the first or last picture stays inside the strip.
- A pane reading folders as a book (two pages side by side) keeps doing so when it steps on into the next folder. A folder's remembered book view still applies when it is opened from the library.
- Vertical scroll and two pages side by side go together: the column shows two pages a row. Vertical scroll is now on or off apart from one page or two in the book menu.
- Two pages side by side now come in two kinds in the book menu: "Two pages" pairs from the first page on (a folder of pictures shows two at once), and "Comic (cover alone)" keeps the first page alone as a cover, as before. B turns on two pages for a folder and the comic view for a book; book views saved before keep the cover alone.
- The filmstrip slides only while the pointer rests on its very ends (the outer 24 pixels), not anywhere over the end thumbnails, so moving over them to compare them does not push them aside.
- The first screen (picking folders) has the window's own dark ground; on Windows the desktop showed through it.
- A picture no longer shows a one-pixel line of another picture's colour along its edges (the GPU blended in its neighbour in the texture atlas, which the filmstrip's thumbnails made likely).
- Clicking a button on the player bar twice quickly (the slideshow interval, next) no longer counts as a double click on the pane under it, which went full screen.

## [0.5.2] - 2026-12-05

### Changed

- An animated GIF or WebP shows its first frame at once and starts playing when every frame is decoded. Before, nothing showed until the last frame was read: a 100-frame 800 x 600 GIF took about 0.6 s to appear, now under 10 ms.

### Fixed

- On Linux without a running PipeWire server, a video sometimes stayed black: mpv's PipeWire audio output (directly, or through ALSA's default device) could wait forever for the missing server. Rosier now leaves those outputs out when no PipeWire server is running.

## [0.5.1] - 2026-12-04

### Changed

- Rosier draws its own dark title bar on every system: KDE, other Linux desktops, Windows and macOS (where the traffic lights stay), so the window no longer wears a light gray strip from the desktop's theme. Snapping and the window menu keep working on Windows. An X11 session without a compositor still gets the desktop's title bar.
- The release binaries are optimized as one unit (link-time optimization): the Linux binary went from 41 MB to 31 MB, with the same speed.
- A photo opened from the file manager or the command line shows sooner: it no longer waits for the rest of its folder to be read into the library, and it decodes while the window opens. On the README's test machine a 12 MP JPEG went from 0.18 s to 0.11 s, a 50 MP JPEG from 0.26 s to 0.13 s.
- HEIC photos and the thumbnails of formats decoded through mpv are scaled on one thread, which was faster than spreading one picture over every core: a 12 MP HEIC opens in 0.17 s instead of 0.31 s.
- Reading a folder into the library looks at its files on every core: a folder of 20,000 photos is read in about half the time, and 200,000 files in 0.23 s instead of 0.53 s.

### Fixed

- A video put back paused at launch sometimes showed its controls without the frosted glass behind them.

## [0.5.0] - 2026-12-04

### Added

- Homebrew: `brew install --cask nao1215/tap/rosier` on macOS (Apple silicon and Intel); the cask is updated with every release.
- The Alpine packages are signed; the public key is published with each release (`rosier-apk.rsa.pub`) for `/etc/apk/keys`.
- Packages for Linux: a `.deb` (Debian, Ubuntu) and an `.rpm` (Fedora, openSUSE) that install Rosier with its menu entry and icons and bring in libmpv, an `.apk` for Alpine Linux, and an AppImage with libmpv inside that runs on any distribution, all for x86_64 and aarch64. Windows on ARM and Intel Macs get builds of their own. A `.dmg` for macOS holds the same app as the `.zip`. Installed from a package, Rosier does not add a second menu entry of its own; run from an AppImage, its menu entry points at the AppImage file.
- Motion photos: a Pixel or Samsung motion photo, or an iPhone Live Photo (the still with its .MOV beside it), plays its few seconds of motion once, muted, when it is opened, then rests on the still; LIVE in its corner plays it again. A Live Photo's .MOV is no longer listed as a separate video. Looking for the motion adds about 0.3 ms to opening a photo and happens after the photo is on screen.
- Vertical scroll for books: "Vertical scroll" in the book menu puts the pages one under another, as comics made for phones are read. The wheel or a touchpad scrolls the column, the arrow keys move most of a screen, and past the last page the next item opens. Pages are decoded as they come near the screen. Kept per folder and per book like the other book views.

### Changed

- The panes put back at launch come back paused: the video or slideshow on screen when Rosier was closed no longer starts playing by itself. Space or the play button resumes it.

## [0.4.0] - 2026-12-04

### Added

- Books: comic archives (ZIP, CBZ) and picture EPUBs show as one tile with their cover, a book mark and the page count, and open as a book: the cover alone, then two pages side by side, read right to left. B or the book button on the player bar switches between one page and two, and the menu sets the reading direction. A folder of scans can be read the same way (B turns book view on for it). The choice is kept per folder and per book. Text EPUBs, RAR and 7z are not read.
- SVG pictures, drawn sharp at the size they are shown.
- Photoshop files (PSD and PSB) show the flattened picture saved with them (RGB or grayscale, 8 or 16 bit).
- Camera RAW files (CR2, NEF, ARW, DNG) show the JPEG preview the camera stored in them, turned upright.
- Stars: Ctrl+1 to Ctrl+5 (or the stars on the player bar) give a file 1 to 5 stars, Ctrl+0 takes them away. Tiles show them, and "3 stars and up" in the sidebar lists the best, the most stars first. Favorites stay as they are, apart from stars.
- Locked view: Z (or the lock on the player bar) keeps zoom and position for the next picture, to compare the same spot across a series. The next picture is decoded as sharp as the zoom needs. Videos still start fitted. Kept per pane between sessions.
- Color profiles: pictures with an embedded ICC profile (Display P3 from phones, Adobe RGB from cameras, ProPhoto from editors) are converted to sRGB, in the viewer and in thumbnails, so wide-gamut photos no longer look dull or shifted. JPEG, PNG, WebP and TIFF; sRGB pictures and pictures without a profile are left as they are.
- Zoomed in past 2 screen pixels per picture pixel, pictures are enlarged without smoothing, so pixel art, line art and fine detail stay crisp instead of going soft. Fitted pictures and animations are drawn as before.
- Panes in sync: Y (or the link in the toolbar, shown with 2 or 4 panes) zooms and pans every pane showing a picture together, to compare shots side by side. Turning it on gives the others the view of the pane that was zoomed. Kept between sessions.
- Sorting by date taken: "Taken" orders pictures by the date the camera wrote into them (Exif), newest first, so copied or re-saved photos still line up as shot; files without one go by their modification time. The dates are read once in the background and kept. The old "Date" sort is now labelled "Modified".
- Info panel: I (or the button on the player bar) shows the file name, pixel size and file size, and what the camera recorded: camera, lens, aperture, shutter speed, ISO, focal length and when it was taken.
- Transparent parts of pictures (PNG, WebP, GIF, TIFF, SVG, PSD) show a dark checkerboard, in the viewer and on the tiles, instead of vanishing into the black background.
- Pictures larger than 8K show their own pixels when zoomed in: past what the whole view holds, the visible part is cut from the full-size picture at screen resolution and follows zoom and pan (up to 250 megapixels; larger ones at that size).
- Every pane plays its own sound; the speaker button (or M) mutes a pane and lets it be heard again. Before, only the selected pane played sound and the speaker could not be clicked.
- Resting the pointer on a button says what it does.
- The status bar says when files were added to or removed from the library while Rosier runs.
- Fit menu on the player bar: Fit (the whole picture), Fill (the pane filled, the overflow cut), Stretch (the pane filled, proportions ignored) or Actual size, kept per pane. Zoom starts from the chosen fit, and 0 goes between it and actual size.

### Changed

- Stepping to the next or previous picture shows it at once; the cross-fade is kept for slideshows. A step to a picture already decoded ahead used to take 0.35 s to finish fading in.
- Opening a picture starts about 20 ms sooner: libmpv is loaded only once a video, or a picture format it decodes, is opened (opening a 12 MP JPEG from the command line: 0.145 s to 0.126 s).
- Resizing the tiles keeps the thumbnails on screen until the sharper ones replace them, instead of showing empty tiles.
- The wheel goes to the previous or next picture or video, the way it does in most viewers; Ctrl + wheel zooms. Over the seek bar the wheel seeks 5 s, and over the volume slider it changes the volume by 5. A touchpad swipe has to travel a little before it moves on, so it does not skip several pictures.
- 4K and 8K videos play every frame: mpv no longer drops 10-20% of 4K60 frames as late. Videos start showing in about 0.1 s instead of 0.3 s at 4K.
- Videos are decoded on the GPU on macOS (VideoToolbox) and Windows (D3D11VA) as well, not only on Linux.
- AVIF, HEIC and JPEG XL pictures, video thumbnails and video lengths each come about 0.2 s sooner; 4K HEIC pictures open in 0.14 s instead of 0.68 s.
- Still WebP pictures are decoded with libwebp, scaled while decoding: an 8K WebP opens in 0.21 s instead of 0.59 s.
- HDR videos (PQ and HLG, such as phone videos and 4K HDR films) are tone-mapped to the screen: the bright parts no longer all come out white. The tone mapping runs on the GPU (libplacebo through Vulkan), so 4K60 HDR plays every frame on about 2 cores; where that is not available it runs on the CPU.

### Fixed

- A damaged or crafted Photoshop file could make Rosier try to allocate gigabytes, or misread where the picture starts, and crash. Sizes the file cannot hold are now refused before anything is allocated. Found by the new fuzz tests.
- Clicking the fit, audio and subtitle, or language button a second time left its menu open; it now closes it.
- The sidebar's counts follow the photo / video filter, so "Photos only" shows how many photos each folder holds.
- The info panel shows the whole file name, wrapped, and the folder it is in, instead of cutting the name off.
- Opening a picture with Rosier (a double-click, "Open with", or `rosier photo.jpg`) showed the library instead of the picture. The picture now opens in the viewer, and its folder joins the library. A folder that is already inside one in the library is no longer added a second time.
- A file added while the library was being rescanned could stay out of the library until something else changed on disk.
- Tiles no longer show a thin line of a neighboring picture's color along their edges.
- On Linux, adding Rosier to the app menu made it the default app for opening folders: `xdg-open` on a folder, a browser's "show in folder" and other apps' "open containing folder" all opened Rosier. Its menu entry no longer lists folders among the types it opens. Starting the fixed version rewrites an entry an older version added; a default you chose yourself in your file manager or `mimeapps.list` is left as it is. Folders still open in Rosier from the command line (`rosier <folder>`) and by dropping them on the window.

## [0.3.0] - 2026-12-03

### Added

- Animated GIF and WebP pictures play in the player.
- AVIF, HEIC/HEIF and JPEG XL pictures show in the library and the player. libmpv decodes them, so they need an FFmpeg that can (HEIC needs FFmpeg 7 or newer).
- Video speed from 0.25× to 4× with `<` and `>` (Backspace goes back to normal), and frame by frame with `,` and `.`.
- rosier opens where you left off: the panes, the file each pane showed, its shuffle, interval, volume and speed, and the library's folder, filters, sort and tile size.
- Drop a folder or a picture or video on the window to open it. A file dropped on a pane plays there; one from outside the library brings its folder in first. On the first screen, dropped folders (or a file's folder) join the list to open.
- Every release archive carries the licenses of what is built into it: THIRD_PARTY_LICENSES.html for the Rust crates, and third_party/ for libjpeg-turbo, the GPL and LGPL texts of libmpv and FFmpeg, and links to the source of the bundled libmpv and its libraries (checked to open when the release is built).
- Videos start where you stopped them. Ones stopped part way are listed under Continue watching in the sidebar, the most recent first; a video watched to the end starts over next time.
- Video tiles show the length, read once in the background, and a bar for how far you got.
- Audio tracks and subtitles can be switched from the button in the video controls, or with C (subtitles) and A (audio). Track names show the language by name.
- A video tile plays, muted, while the pointer rests on it in the library (one at a time).
- Hovering the seek bar shows the frame at that point. Chapters show as notches on the seek bar, and PgUp / PgDn jump between them.
- The seek bar shows which parts of a video you watch most, from your own viewing: a ridge appears once part of it has been watched again.
- Pictures cross-fade into the next one, in slideshows and when stepping. A button in the picture controls turns it off, and the choice is remembered.
- Releases come with a cosign signature of `checksums.txt`, SLSA provenance and a CycloneDX SBOM; README has the commands to verify them.
- A sponsor button (the heart next to Add folder) says in one line that rosier is free and that development can be supported on GitHub Sponsors, which it opens in the browser.

### Changed

- The crates.io install in the README is now `cargo install rosier`.
- A new icon: a camera and a photo on a glass disc.

## [0.2.0] - 2026-12-03

### Added

- rosier can be installed from crates.io with `cargo install rosier`.
- Files added, changed or removed in your folders while rosier runs show up in the library without a restart.
- In the player, 0 switches between fit and actual size (one picture pixel per screen pixel).

### Changed

- The next picture in a pane is decoded ahead, and the last one is kept, so stepping forward or back shows it at once.

### Fixed

- Photos are shown upright: the EXIF orientation that phones and cameras write is applied in the grid and the player. Thumbnails made before are rebuilt.
- In a slideshow, a video that played to its end showed "Can't play this file" instead of moving on to the next item.
- With picture in picture open and the library in the main window, slideshows in the PiP panes stopped moving on and the video clock stopped updating.
- Hiding a folder or removing a source no longer fails silently: the status bar shows the error.

## [0.1.0] - 2026-12-03

### Added

- A picture and video viewer that stays fast on folders with tens of thousands of files.
- One, two or four panes, each with its own folder, slideshow and video playback.
- Picture in picture: the panes keep playing in a small window while you browse.
- Favorites, and folders you can hide from the library.
- The interface in 11 languages.
- Builds for Linux, Windows and macOS.

[Unreleased]: https://github.com/nao1215/rosier/compare/v0.27.0...HEAD
[0.27.0]: https://github.com/nao1215/rosier/compare/v0.26.0...v0.27.0
[0.26.0]: https://github.com/nao1215/rosier/compare/v0.25.2...v0.26.0
[0.25.2]: https://github.com/nao1215/rosier/compare/v0.25.1...v0.25.2
[0.25.1]: https://github.com/nao1215/rosier/compare/v0.25.0...v0.25.1
[0.25.0]: https://github.com/nao1215/rosier/compare/v0.24.0...v0.25.0
[0.24.0]: https://github.com/nao1215/rosier/compare/v0.23.1...v0.24.0
[0.23.1]: https://github.com/nao1215/rosier/compare/v0.23.0...v0.23.1
[0.23.0]: https://github.com/nao1215/rosier/compare/v0.22.0...v0.23.0
[0.22.0]: https://github.com/nao1215/rosier/compare/v0.21.0...v0.22.0
[0.21.0]: https://github.com/nao1215/rosier/compare/v0.20.0...v0.21.0
[0.20.0]: https://github.com/nao1215/rosier/compare/v0.19.0...v0.20.0
[0.19.0]: https://github.com/nao1215/rosier/compare/v0.18.0...v0.19.0
[0.18.0]: https://github.com/nao1215/rosier/compare/v0.17.0...v0.18.0
[0.17.0]: https://github.com/nao1215/rosier/compare/v0.16.0...v0.17.0
[0.16.0]: https://github.com/nao1215/rosier/compare/v0.15.0...v0.16.0
[0.15.0]: https://github.com/nao1215/rosier/compare/v0.14.0...v0.15.0
[0.14.0]: https://github.com/nao1215/rosier/compare/v0.13.0...v0.14.0
[0.13.0]: https://github.com/nao1215/rosier/compare/v0.12.0...v0.13.0
[0.12.0]: https://github.com/nao1215/rosier/compare/v0.11.0...v0.12.0
[0.11.0]: https://github.com/nao1215/rosier/compare/v0.10.2...v0.11.0
[0.10.2]: https://github.com/nao1215/rosier/compare/v0.10.1...v0.10.2
[0.10.1]: https://github.com/nao1215/rosier/compare/v0.10.0...v0.10.1
[0.10.0]: https://github.com/nao1215/rosier/compare/v0.9.2...v0.10.0
[0.9.2]: https://github.com/nao1215/rosier/compare/v0.9.1...v0.9.2
[0.9.1]: https://github.com/nao1215/rosier/compare/v0.9.0...v0.9.1
[0.9.0]: https://github.com/nao1215/rosier/compare/v0.8.0...v0.9.0
[0.8.0]: https://github.com/nao1215/rosier/compare/v0.7.0...v0.8.0
[0.7.0]: https://github.com/nao1215/rosier/compare/v0.6.0...v0.7.0
[0.6.0]: https://github.com/nao1215/rosier/compare/v0.5.2...v0.6.0
[0.5.2]: https://github.com/nao1215/rosier/compare/v0.5.1...v0.5.2
[0.5.1]: https://github.com/nao1215/rosier/compare/v0.5.0...v0.5.1
[0.5.0]: https://github.com/nao1215/rosier/compare/v0.4.0...v0.5.0
[0.4.0]: https://github.com/nao1215/rosier/compare/v0.3.0...v0.4.0
[0.3.0]: https://github.com/nao1215/rosier/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/nao1215/rosier/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/nao1215/rosier/releases/tag/v0.1.0
