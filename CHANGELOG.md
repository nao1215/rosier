# Changelog

All notable changes to this project are documented in this file.
The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- rosier can be installed from crates.io with `cargo install rosier`.

### Fixed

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

[Unreleased]: https://github.com/nao1215/rosier/compare/v0.1.0...HEAD
[0.1.0]: https://github.com/nao1215/rosier/releases/tag/v0.1.0
