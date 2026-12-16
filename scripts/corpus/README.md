# Corpus runs

rosier opens every file of a large set of public test pictures and books,
one process a file, and the run records which ones open, which it cannot
read, and which crash or hang.

```sh
python3 scripts/corpus/fetch.py
```

```sh
python3 scripts/corpus/gen.py
```

```sh
cargo build --release --features devtools
```

```sh
python3 scripts/corpus/run.py --rosier target/release/rosier
```

`fetch.py` takes the sources in `sources.json` (repository, fixed commit,
folders, license) into `~/rosier-bench/corpus`. Nothing from them is kept
in this repository. `gen.py` adds pictures no corpus has: very large, very
thin, and headers that claim far more pixels than their data holds.

`run.py` writes `results.json` and `summary.md` under
`~/rosier-bench/corpus-runs/<date>`. The summary lists crashes, hangs and
the slowest files, and the files whose result changed since the run before.
It runs `rosier decode`, the decode the viewer and the tiles use. It does
not draw the window.

With the corpus fetched, an ignored test checks how rosier tells animated
JPEG XL files from stills against what ffprobe reads them as:

```sh
ROSIER_JXL_PROBE_ROOT=$HOME/rosier-bench/corpus cargo test --release --features devtools -- --ignored jxl::
```

Another reads the prompts in the AI-generated pictures of sd-parsers:

```sh
ROSIER_AI_META_ROOT=$HOME/rosier-bench/corpus/sd-parsers/tests/resources/parsers cargo test --release --features devtools -- --ignored ai_meta::
```
