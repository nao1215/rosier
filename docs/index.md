---
title: Rosier
---

# Rosier

Rosier is a desktop viewer for pictures, videos and comics on Windows, macOS and Linux. It is quick with folders of tens of thousands of files, shows up to four panes at once, and never moves, renames or uploads a file.

[Download Rosier](https://github.com/nao1215/rosier/releases) · [Features](features) · [Speed against other comic viewers](comic-viewers) · [User guide and source](https://github.com/nao1215/rosier) · [Privacy policy / プライバシーポリシー](privacy/)

![A tour of rosier: browsing the library, stepping through owl photos and zooming in, a video, reading a comic two pages at a time, four slideshows at once, and picture in picture over the library](images/tour.webp)

## Install

| OS | |
|:--|:--|
| Windows | [Microsoft Store](https://apps.microsoft.com/detail/9mzhbm21ch39), or `scoop bucket add nao1215 https://github.com/nao1215/scoop-bucket` and then `scoop install rosier` |
| macOS | `brew install --cask nao1215/tap/rosier` |
| Debian, Ubuntu, Fedora, Alpine | the `.deb`, `.rpm` or `.apk` on [Releases](https://github.com/nao1215/rosier/releases) |
| Arch Linux | `yay -S rosier-bin mpv` ([AUR](https://aur.archlinux.org/packages/rosier-bin)) |
| Other Linux | the AppImage on [Releases](https://github.com/nao1215/rosier/releases) |

[More ways, and the first start on macOS](https://github.com/nao1215/rosier#install)

## Speed

![Seconds from launching with a photo to the photo on screen, for a 12 MP JPEG, a 50 MP JPEG and a 12 MP HEIC: rosier 0.11, 0.16, 0.19; nsxiv 0.11, 0.28, 0.63; imv 0.12, 0.28, 0.66; pqiv 0.26, 0.60, 0.76; feh 0.12, 0.40, 0.64; qimgv 0.25, 0.39, cannot open HEIC; qView 0.27, 0.56, 0.77; geeqie 0.38, 0.47, 0.86; Gwenview 0.48, 0.61, 1.33; Loupe 0.51, 0.69, 0.97](images/bench-open.png)

The [README](https://github.com/nao1215/rosier#faster-than-the-viewers-you-know) has the same for a folder of 20,000 photos and for memory, and says how it was measured.

![Seconds until the first page of a 200-page book shows, as CBZ, CBR, CB7 and PDF: Rosier 0.09, 0.09, 0.09, 0.09; YACReader 0.23, 0.23, 0.23, 0.30; MComix 0.35, 0.35, 0.39, 0.73; OpenComic 0.91, 0.91, 0.97, 1.19](images/bench-comics-open.png)

[More about the comic viewers](comic-viewers)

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

Sources for the Yes (paid) and No cells: Microsoft's [Photos support page on HEIC and HEVC files](https://support.microsoft.com/en-us/windows/photos-app-video-editor-error-can-t-view-this-file-type-173ae0be-2b7d-d413-589e-84ccca0de02e), the [HEVC Video Extensions](https://apps.microsoft.com/detail/9nmzlz57r3t7) in the Microsoft Store, and an answer in Microsoft's community on [converting many pictures with Photos](https://techcommunity.microsoft.com/discussions/windows11/how-can-i-bulk-convert-png-to-jpg-on-windows-11-with-the-photos-app/4238381). Gwenview's cells come from its source code ([archives](https://invent.kde.org/graphics/gwenview/-/blob/master/lib/archiveutils.cpp), [compare mode](https://invent.kde.org/graphics/gwenview/-/blob/master/app/viewmainpage.cpp), [video](https://invent.kde.org/graphics/gwenview/-/blob/master/lib/documentview/videoviewadapter.cpp), [settings](https://invent.kde.org/graphics/gwenview/-/blob/master/lib/gwenviewconfig.kcfg)). XnView MP's No cells are open requests on its forum: [book mode](https://newsgroup.xnview.com/viewtopic.php?t=38963) and [picture in picture](https://newsgroup.xnview.com/viewtopic.php?t=50352).
