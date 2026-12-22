These five small AVIF files come from AOMediaCodec/libavif `tests/data`
at commit `117993187dd24c6ba9cc59c95d1a0467ca0611ae`.
Each is explicitly licensed "same as libavif" in its entry in
https://github.com/AOMediaCodec/libavif/blob/main/tests/data/README.md.
The applicable BSD 2-Clause notice is reproduced in LICENSE here.

- `clop_irot_imor.avif`: rotation, with unknown nonessential crop/mirror properties.
- `clap_irot_imir_non_essential.avif`: clean aperture, rotation, reflection.
- `abc_color_irot_alpha_irot.avif`: color and alpha items both rotated.
- `color_grid_alpha_grid_tile_shared_in_dimg.avif`: two grids sharing a tile.
- `sofa_grid1x5_420.avif`: five horizontal strips, with visibly different contents.

Tests also alter dimg order and reuse cells in copies of the sofa fixture,
and remove transformation associations in copies for pixel comparisons.
The 2 MB iPhone photo is deliberately not included.

The ignored `heif::tests::local_ffprobe_mapping` audit compares the parser's
item-to-video-track mapping with `ffprobe -show_streams -show_stream_groups`.
Set `ROSIER_HEIF_PROBE_ROOTS` to a platform path list of fixture files/directories
and run that test with `--ignored --nocapture`. This audit needs FFmpeg 8;
normal unit tests need neither ffprobe nor the external corpus.

The `p3-*.heic` files are rosier's own, made by `make_p3.py`.
