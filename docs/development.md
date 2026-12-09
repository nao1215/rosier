# Development

## Screenshot tests

The specs in `tests/screens` drive rosier with real keyboard and mouse input and compare each shot with the approved image in `tests/screens/__screens__`. They run with [kago](https://github.com/nao1215/kago). The **Screenshots** workflow runs them on every pull request in three places, each with its own images: X11 and Wayland on a headless Linux compositor with software rendering (`linux-x11-*`, `linux-wayland-*`), and the desktop of a macOS runner (`macos-*`). `tests/screens/displays.kago-vars.yaml` holds the one coordinate that differs between them, where rosier's content starts below its title bar. `titlebar.kago.yaml` clicks the buttons rosier draws in its title bar, which only X11 has, and runs there only.

To run them locally, install kago and its compositor:

```sh
go install github.com/nao1215/kago/cmd/kago@v0.5.0
```

```sh
sudo apt-get install labwc xwayland wlr-randr mesa-vulkan-drivers fonts-noto-cjk
```

Build with devtools and point `ROSIER_BIN` at the binary. Run one spec, or the whole directory:

```sh
cargo build --release --locked --features devtools
```

```sh
ROSIER_BIN=$PWD/target/release/rosier kago run tests/screens/player.kago.yaml
```

Each scenario indexes `tests/screens/library` into its own database and starts from an empty or a written session. A failing shot leaves its actual, approved and diff images under `.kago/`.

Fonts and rendering differ between machines, so approve new images on the CI runner, not locally:

```sh
gh workflow run screens.yml --ref <branch> -f approve=true
```

Add `-f spec=<name>` to approve one spec. The run uploads one artifact per place, `screens-approved-x11`, `screens-approved-wayland` and `screens-approved-macos`, laid out as in the repository. Look at the images, then copy them into the branch:

```sh
gh run download <run id> -n screens-approved-macos -D /tmp/approved
```

```sh
cp -R /tmp/approved/tests .
```

If the artifact holds `deleted-files.txt`, remove the images it names with `git rm`.

## Benchmarks

`scripts/bench/bench.py` compares opening files in different viewers using screenshots; `soak.py` exercises long sessions and samples memory. The **baseline bench** in `scripts/bench/ops/` measures rosier's GUI operations using timestamps inside the application. `rosier bench` remains the non-GUI scan/decode benchmark.

### Operation latency locally

Build with devtools and install the headless dependencies:

```sh
sudo apt-get install libturbojpeg0-dev labwc xwayland grim wlr-randr xdotool mesa-vulkan-drivers python3-pil python3-xlib fonts-noto-cjk
cargo build --release --locked --features devtools
scripts/bench/ops/run.sh target/release/rosier opbench-results
```

Use a new, empty output directory for each run. The default is one discarded warmup round and 20 measured rounds per flow. Each operation therefore has at least 20 samples; repeated blocks yield more. For a smoke run:

```sh
scripts/bench/ops/run.sh target/release/rosier opbench-smoke --rounds 1 --warmup 0 --flow grid
```

The library generator uses Pillow and fixed seeds. It persists 12 MP JPEGs, 24 MP JPEGs, PNGs, TIFFs, WebP stills, GIF, SVG, a 20-page CBZ and the repository's video fixtures under `~/.cache/rosier-opbench/v1`. A separate directory holds 20,000 hard links. Set `ROSIER_OPBENCH_CACHE` to change the cache parent. Missing files or a changed generator/fixture digest trigger regeneration; successful later runs reuse it. To prepare it separately:

```sh
python3 scripts/bench/ops/make_library.py
```

Every process gets fresh application caches, database, configuration and session state. The GPU shader cache is shared within a run; the OS file cache is not flushed. Thus `startup.*.cold` means **cold application state**, not cold storage. Startup includes indexing, metadata and first-screen work. Ordinary thumbnail concurrency and backdrop rendering stay enabled.

For A/B measurement, both binaries must contain operation tracing:

```sh
scripts/bench/ops/run.sh /path/to/new/rosier opbench-ab --base /path/to/base/rosier
python3 scripts/bench/ops/compare.py opbench-ab/base.json opbench-ab/new.json --percent 25 --ms 8
```

The runner alternates base/head order per flow and round. It prints and saves tables, individual samples and summaries (`n`, median, nearest-rank p90, min, max, all in milliseconds). It retains raw JSONL traces and application logs under `raw/`. `compare.md` flags a regression only when the median increases by **more than 25% AND more than 8 ms**, and exits 1 if any operation regresses. Both limits are configurable in the runner and comparison tool. Missing operations, incomplete runs and incompatible metadata are errors. Timeouts never become fast samples.

A `workflow_dispatch`-only workflow, **Operation latency**, accepts a PR number, resolves its head/base SHAs, builds both and runs the same A/B driver. Tables go to the summary and artifacts. The initial instrumentation PR needs to establish the baseline first: an uninstrumented base cannot supply GUI timestamps, and the workflow reports that explicitly.

### Trace and flow contract

```sh
ROSIER_OPTRACE=/path/to/trace.jsonl target/release/rosier /path/to/photo.jpg
```

Tracing exists only with `devtools`. Each completed input produces `{"input":"key:right","ms":12.3,"t":1.2,"seq":4}`. `t` is the input's start time in seconds since the startup epoch; `ms` ends after painting. `seq` starts at zero for startup and increases for every key down, mouse down and wheel event. Overlapping inputs each retain their start and finish at the next common settled frame. Mouse presses cannot finish while held. Media failures time out; failed grid thumbnails may settle with their failure mark.

Readiness requires `busy_reason()` to be empty, the correct picture at sufficient decoded resolution in every pane (including completed sharpen/crop work), the exact decoded book spread or decoded visible vertical rows, the current video's first frame or a frame following seek completion, and thumbnails/failure marks for all visible grid tiles. Fades, vertical glide and filmstrip slide block completion. Zoom and grid wheel movement currently have no easing in rosier. Ongoing video/GIF playback is media content, not a UI transition. Two next-frame callbacks check readiness after layout, force the next paint and then record its completion, rechecking readiness and input sequence. This measures frame-complete UI latency, not physical display scanout or a GPU fence.

The Linux runner supplies a monotonic epoch immediately before process creation, so startup includes launch and loader overhead. With `ROSIER_OPTRACE` alone, the portable fallback starts at the first statement of `main`; standalone tracing omits pre-main loader time.

Flows accept `scripts/screens/capture.sh`'s `session`, `onboarding`, `key`, `click`, `move`, `drag`, `wheel`, `ctrlwheel`, `wait`, `idle`, `shot`, `record`, and `stop` steps. Additional directives:

```text
library @LIB@/jpeg12
launch @LIB@/jpeg12/000.jpg
startup startup.jpeg12.cold
prefetch off
repeat 2
  op jpeg.next key Right
end
```

`@LIB@` is the small library; `@LARGE@` is the hard-link library. `op NAME STEP...` waits for matching trace records. Timed keys take one chord; wheel bursts span first wheel input through the last completion and therefore include the specified 80 ms inter-notch spacing. `idle` injects an untimed F24 barrier. `prefetch off` disables speculative picture/spread decode in devtools; already viewed pictures can still be reused when going back. `first-next` measures the first step; `next` waits one second before each forward step to give normal prefetch time to finish. Diagnostic screenshots/recordings are optional and never decide completion; leave them out of timing runs.

Pure checks:

```sh
python3 -m unittest discover -s scripts/bench/ops -v
cargo test --release --locked --features devtools optrace::
```
