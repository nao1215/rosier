# Development

## The crates

| Folder | What it is |
|:--|:--|
| `crates/rosier` | the app, with its database, its texts and its pictures |
| `crates/rosier-media` | what reads pictures, videos and books, for other programs in this repository too |

The compiler keeps `rosier-media` from using anything of an app. Both are on crates.io, since rosier can only be published with what it uses. They share the version in the root `Cargo.toml`, and rosier asks for exactly that version of `rosier-media`.

## Server, Web and Android builds

The private crates use the Rust 1.100.0 toolchain in `rust-toolchain.toml`. Install extra targets with rustup from the repository root only for the builds you need. The desktop remains the default for `cargo run` and `cargo test`. The scripts below use `target/` or `$CARGO_TARGET_DIR` if set.

| Command | Prerequisites beyond Rust | Output |
|:--|:--|:--|
| `scripts/build-server.sh` | None | `debug/rosier-server` prints its version and exits. |
| `scripts/build-web.sh` | `rustup target add wasm32-unknown-unknown` and the CLI below | `web/index.html` loads `rosier_web.js` and `rosier_web_bg.wasm`. |
| `scripts/build-android.sh` | `rustup target add aarch64-linux-android x86_64-linux-android` and the tools below | `android/outputs/apk/debug/app-debug.apk` contains both arm64-v8a and x86_64 libraries. |
| `scripts/check-targets.sh` | Desktop build prerequisites and all three Rust targets | Runs `cargo check --locked` separately for desktop, server, Web and each Android ABI. |

On Linux x86_64 the Web script uses curl, sha256sum and tar to fetch wasm-bindgen 0.2.131 into the build directory if needed. Elsewhere run `cargo install wasm-bindgen-cli --version 0.2.131 --locked`.

Serve the Web output with `python3 -m http.server --bind 127.0.0.1 --directory "${CARGO_TARGET_DIR:-target}/web"` and open <http://127.0.0.1:8000/>. The loading message disappears on a GPUI frame callback.

For Android, use JDK 17, curl, sha256sum and unzip. Run `cargo install cargo-ndk --version 4.1.2 --locked`. Set `ANDROID_HOME` to the SDK with Platform 37.0 and Build Tools 37.0.0, and `ANDROID_NDK_HOME` to NDK 30.0.16248370. The first build downloads the wrapper jar, Gradle 9.9.4 and Android Gradle Plugin 9.5.3. Once cached, use `scripts/build-android.sh --offline`. The debug APK targets API 37 and requires API 26. Both hosts run the [GPUI fixture](decisions/0002-gpui-on-web-and-android.md) with release builds of the Rust code.

### Run the headless server

Use a local disk and run as the library owner. Choose both files explicitly with
`--database` and `--config` or the variables below. The server never resolves the
desktop default. To use an existing desktop library, supply its actual database
path. The file commands `info DATABASE`, `init DATABASE` and `migrate DATABASE`
also work without a server config.

```sh
scripts/build-server.sh
server="${CARGO_TARGET_DIR:-target}/debug/rosier-server"
work=$(mktemp -d)
export ROSIER_SERVER_DATABASE="$work/library.db" ROSIER_SERVER_CONFIG="$work/server.json"
"$server" init
"$server" check-config
"$server" serve
```

From another terminal, run the empty probe and unauthenticated library checks with
`ROSIER_TEST_URL=http://127.0.0.1:8787 runn run crates/rosier-server/tests/api/probes.yml`
(runn 1.12). See [owner administration](server/owner.md) for authenticated requests. Each probe response
has a server-generated `X-Request-Id`. Keep the service on loopback. The JSON
settings are `bind`, `workers` (default 2, range 1–32), `scan_interval_secs`
(default 300) and optional `credential_env`. The last setting checks for
a nonempty environment variable at startup. Public use requires an explicit
proxy, dedicated credential and MFA. See the [security review](server/security-review.md)
and the [source grant rules](server/visibility.md).

Use the same file arguments for local administration. `source share DIRECTORY`
registers an exact public root and prints its number. `source list` shows the
numbers. `source unshare ID` waits for active scans and keeps the library rows.
`source rescan [ID]` queues a refresh or runs it locally if stopped. The service
scans on startup and periodically. Reconnect missing drives or unshare them
before starting. `status` reports local disk space, worker use and scan errors.
Stop with Ctrl-C or SIGTERM.

The adjacent `.shares.json` stores grants and rescan requests by library and
source ID. A missing file means nothing is shared. Leave the adjacent lock
files in place, including after a crash. The OS releases the locks on exit.
Run `cargo test --locked -p rosier-server -p rosier-server-handlers` for the
binary integration tests.

## Changing the API

Update [OpenAPI](api/v1/openapi.json), `crates/rosier-api` and the [examples](api/v1/examples/) together. Within v1 keep operation IDs stable, add only optional fields and leave closed enums unchanged. Register new bodies in `src/contract.rs` and cover each success status and problem code. Run `ROSIER_API_SCHEMAS=/tmp/rosier-schemas.json cargo test --locked -p rosier-api` to inspect the schemas generated from Rust.

On Linux x86_64 with the three targets above, Node.js 22 or 24+ and npm, run `scripts/check-api.sh origin/main` against an up-to-date base. It checks the crate and examples, builds all three targets and validates OpenAPI with checksum-pinned oasdiff. Spectral uses [locked packages](../scripts/spectral/) and fails on [OAS or OWASP errors](../.spectral.yaml). When the base contains v1, oasdiff and `scripts/api_compat.py` also check compatibility.

## Which modules may use which

`crates/rosier/src` has three layers, and `crates/rosier/tests/architecture.rs` checks them with [ArchUnitRust](https://github.com/LukasNiessen/ArchUnitRust) on every `cargo test` on Linux.

| Layer | Files | May use |
|:--|:--|:--|
| Parts | every file not listed below | other parts, but not in a circle, and not gpui |
| Screen | `app`, `viewer`, `pane`, `ui*` and the others in `SCREEN` | parts, other screen files and gpui |
| Entry | `main`, `cli`, `bench` | everything |

A new file counts as a part. One that draws is named `ui_*.rs` or added to `SCREEN` in the test. Code inside `#[cfg(test)]` may use anything.

When the test fails, move the shared code down to a part instead of adding the file to `SCREEN`, unless the file really draws.

The library is at the bottom, with the files, their marks and what is known of them. The library screen, the viewer and the boards stand on it and should not know each other, though some older code still goes through `both.rs`. A change to one of them is one of its methods. A change to several is a function in `src/flows`, which borrows only what it changes and returns what is left to do in the window. `flows/hide.rs` hides a file and `flows/lists.rs` changes the favorites.

A pane goes through a list of the library, which may not be the one on screen. `lists.rs` makes those lists. One from before a change has another type than one after it, so what the grid still shows does not pass for what the library has now. `viewer/routes.rs` says which panes follow their lists and what new, hidden and replaced files do to them. It knows nothing of the window. What it returns tells `viewer/follow.rs` which panes to read again.

The test checks that flows do not name gpui, the window, `Rosier`, `Base`, `Viewer` or `Saver`, and do not wait for anything. `Rosier` can reach everything, so its number of methods is written down in `METHODS_OF_ROSIER` and only goes down.

## Lints

`[workspace.lints]` in `Cargo.toml` lists what clippy checks beyond its default set, and the CI runs it on Linux, Windows and macOS with warnings as errors. Say why an `unsafe` block is sound in a `// SAFETY:` comment above it. An `allow`, `expect` or `ignore` needs a `reason`.

```sh
cargo clippy --workspace --locked --all-features --all-targets -- -D warnings
```

A test that writes files takes a folder from `test_dir::TempDir`, which removes it when the test ends, also when it fails.

## Which checks run

From the repository root, compare two commits and run the selection tests with Python 3.11 or later.

```sh
python3 scripts/ci_changes.py HEAD^ HEAD
python3 -m unittest discover -s scripts -p test_ci_changes.py
```

The Rust and Screenshots workflows compare a pull request's merge commit with its base. Cargo identifies the packages that own the changed files and the packages that depend on them. For changes to workspace dependencies or the lockfile, the classifier compares the resolved inputs offline. If Cargo lacks a package or a path has no known owner, all checks run. A release pull request, from a `release/` branch of this repository, runs none of these checks. main runs them after the merge, and Release Smoke builds the archives there.

The required **rust ok** check waits for every selected job. The `rust` flag runs desktop tests, Clippy and formatting. The other flags select independent Linux jobs.

| Flag | What the job checks |
|:--|:--|
| `api` | Checks the wire crate, examples and OpenAPI compatibility with `scripts/check-api.sh`. |
| `server` | Builds the headless server, checks its version and runs the server tests. |
| `web` | Builds the WebAssembly module and checks how the page loads it. When Chrome or Chromium is installed, it also checks the page reports a successful start. |
| `android` | Builds the debug APK, checks both native libraries and runs Android Lint with `scripts/build-android.sh :app:lintDebug`. |

Changes to a client host select just that client. Changes to the API crate, `docs/api/` or server handlers select all four Linux jobs. Changes to `rust.yml` exercise all jobs in that workflow. See [the dependency rules](decisions/0001-client-server-boundaries.md) and add fixtures in `scripts/test_ci_changes.py` when adding a package or sharing an input outside Cargo.

## Models

The files in `tests/models` say in [Quint](https://quint-lang.org) what rosier has to show and save, in whatever order the work under way ends. They describe what is right for the user. Where rosier does otherwise, one of the two has a bug. There are four models.

| Model | What it is about | Replayed in |
|---|---|---|
| `library` in `library.qnt` | Reads of the database, scans of the folders and saves of one rosier | `ui_tests/models.rs` |
| `scans` in `library.qnt` | Two rosiers on one library. A scan looks at the disk and writes to the database later, and the other one may write in between. Places in a video wait to be saved. | `ui_tests/models/scans.rs` |
| `writers` in `library.qnt` | Desktop and server save from overlapping reads, drop stale replies and restart during scans. | `ui_tests/models/writers.rs` |
| `board` in `board.qnt` | A picture read for the board, renamed meanwhile by this rosier or another, Undo, Redo, saves and restarts | `ui_tests/models/on_board.rs` |

Each model has its traces in `tests/models/<model>.json`, and each trace goes on until nothing is under way. `cargo test` has rosier take their steps with a real database and real files. After each step it compares rosier with the model. That needs no Quint.

After you change a model, write the traces anew and check it. You need Docker. Quint is a program of many npm packages, so it runs in a container that has no network and can write to nothing but the folder for the traces.

```sh
python3 scripts/models.py traces
python3 scripts/models.py check
```

Name a model to do one only, as in `python3 scripts/models.py traces board`. `check` looks through about 20,000 random traces of each model for one that breaks what has to hold, which takes about a minute. CI does so for a pull request that changes a model, and looks through 400,000 more of each once a week. Finding none is no proof that there is none.

## Proofs

`tests/proofs` has rules of rosier written in [Lean](https://lean-lang.org), with proofs that they do what they should for any input. `Pages.lean` is about pages two by two, `Merge.lean` about changes that two rosiers save, and `Files.lean` about marks for a file that was written over since.

A proof is about what is written in Lean, not about the Rust code. So Lean also writes out every small case to a `.txt` file beside the proof, and `cargo test` compares rosier with those (`crates/rosier/src/proofs.rs`). That needs no Lean.

After you change a rule, change it in both places, write the cases anew and run the tests. You need Docker. Lean runs in a container without a network and writes nothing to your disk.

```sh
python3 scripts/proofs.py cases
python3 scripts/proofs.py check
```

## Screenshot tests

### Web and Android

Use Linux x86_64, the [client build tools](#server-web-and-android-builds), kago v0.18.0 and the desktop X11 compositor packages below. Run from the repository root.

```sh
scripts/screens/hosts.sh web
scripts/screens/hosts.sh android
```

* Web needs Node 22 or later, Chrome 158.0.8127.88 (`CHROME` can name a Chrome for Testing binary) and Noto Sans CJK Regular 2.004. Each scenario gets a clean profile. Chrome loads the release Wasm from a temporary loopback server and uses SwiftShader at scale 1. The wide scenario also resizes the compositor. Since kago requires the launch size at each shot, it clicks at phone width and restores the wide view to check the selected ID. A separate scenario compares the phone frames.
* Android needs KVM, emulator 37.3.10, `system-images;android-36;google_apis;x86_64` revision 7 and a free emulator port 5584. The run creates a 540×900 Pixel 2 AVD at 240 dpi in kago's temporary home. It installs the real debug APK and a separate test keyboard and instrumentation APK. Only the system bars are masked. The AVD goes away with the scenario.

Both suites wait for the rendered grid, compose Japanese in stages and check the results, preview and return to the grid. Chrome DevTools and Android's InputConnection supply composition. The fixture uses generated data and needs no library server.

A failed shot leaves actual, approved and diff images under `.kago/web` or `.kago/android`. Append `--update` to explicitly replace the images under `tests/screens/<target>/__screens__`. Review every changed frame before committing. On CI the `web` and `android` flags select the corresponding jobs for **screens ok**. To collect a set for review, use `gh workflow run screens.yml --ref <branch> -f spec=web -f approve=true` or substitute `android`.

### Desktop

The specs in `tests/screens` drive rosier with real keyboard and mouse input and compare each shot with the approved image in `tests/screens/__screens__`. They run with [kago](https://github.com/nao1215/kago). When selected, the **Screenshots** workflow runs them on X11, Wayland and Windows. Outside pull requests it also runs them on macOS. X11 and Wayland run on a headless Linux compositor with software rendering (`linux-x11-*`, `linux-wayland-*`), and Windows and macOS on the desktop of a runner (`windows-*`, `macos-*`). `tests/screens/displays.kago-vars.yaml` holds the one coordinate that differs between them, where rosier's content starts below its title bar. `titlebar.kago.yaml` clicks the buttons rosier draws in its title bar, which only X11 has, and runs there only.

To run them locally, install kago and its compositor:

```sh
go install github.com/nao1215/kago/cmd/kago@v0.16.2
```

```sh
sudo apt-get install labwc xwayland wlr-randr mesa-vulkan-drivers fonts-noto-cjk
```

Build with devtools and point `ROSIER_BIN` at the binary. The approved images are of the dark scheme, so `ROSIER_APPEARANCE=dark` keeps rosier dark on a light desktop. Run one spec, or use `tests/screens/*.kago.yaml` for the desktop specs only:

```sh
cargo build --release --locked --features devtools
```

```sh
ROSIER_BIN=$PWD/target/release/rosier ROSIER_APPEARANCE=dark kago run tests/screens/player.kago.yaml
```

Each scenario indexes `tests/screens/library` into its own database and starts from an empty or a written session. A failing shot leaves its actual, approved and diff images under `.kago/`.

On the CI, when kago fails, `scripts/screens/kago-retry.sh` reads its report. When every scenario that went wrong stopped on a runner fault (KGO4005, the window never took its size, or KGO4002 with Windows' "assumed buffer larger than it is" error), it runs their specs once more, with the traces under `screens/retry/`. Any other error, or a shot that differs, fails the run. Until gpui has the fix for #284, a macOS run that fails, on a different shot or on an error in kago itself, only warns and uploads the images. The required **screens ok** check still waits for every selected job to finish successfully.

The scenarios that show the library, the first screen or a dialog also run in the light scheme. `tests/screens/light.txt` names them, and `scripts/screens/light-specs.sh` writes a `<spec>.light.kago.yaml` copy of each spec with only those scenarios, renamed `<scenario>-light`, and `ROSIER_APPEARANCE=light`. The CI runs the copies with the specs. To run one locally:

```sh
bash scripts/screens/light-specs.sh tests/screens/library.kago.yaml
```

```sh
ROSIER_BIN=$PWD/target/release/rosier kago run tests/screens/library.light.kago.yaml
```

Fonts and rendering differ between machines, so approve new images on the CI runner, not locally:

```sh
gh workflow run screens.yml --ref <branch> -f approve=true
```

Add `-f spec=<name>` to approve one spec. Every job uploads an artifact named `screens-approved-<place>-<job>`, laid out as in the repository. Look at the images, then copy them into the branch:

```sh
gh run download <run id> -p 'screens-approved-*' -D /tmp/approved
```

```sh
for d in /tmp/approved/*/; do cp -R "$d/tests" .; done
```

If an artifact holds `deleted-files.txt`, remove the images it names with `git rm`.

Each place splits the specs over several jobs. `scripts/screens/pick-specs.sh` hands them out by the seconds in `tests/screens/times.txt`, so the jobs end at about the same time. When those are out of date, write them again from the timings of a pull request's run:

```sh
gh run download <run id> -p 'screens-times-*' -D /tmp/times
```

```sh
scripts/screens/spec-times.py /tmp/times
```

## Licenses in the app

The settings window lists the licenses of the libraries rosier is built with. They are in `crates/rosier/assets/licenses.json.gz`. A test fails when `Cargo.lock` has other crates than that file. Update the file with this script, which needs cargo-about 0.9.2:

```sh
python3 packaging/app-licenses.py
```

## Benchmarks

`scripts/bench/bench.py` compares opening files in different viewers using screenshots; `soak.py` exercises long sessions and samples memory. The **baseline bench** in `scripts/bench/ops/` measures rosier's GUI operations using timestamps inside the application. `rosier bench` remains the non-GUI scan/decode benchmark.

`bench.py`, `library.py`, `readers.py` and `ops/run.py` refuse to run on a machine that would skew the times. `python3 scripts/bench/ready.py` says why. It looks at the CPU governor, the power profile, the clock a busy CPU reaches, free memory, the GPU and what other programs use. A CPU that just worked hard gets up to three tries, five seconds apart, to reach its clock. When another program disturbs a run, `bench.py` throws it away and makes it again. `library.py` saves what it has and stops, because each of its steps builds on the one before. `ops/run.py` looks again at the governor and the power profile before each round and stops if they changed. The results keep the machine's state under `machine`. `BENCH_ANYWAY=1` measures all the same on a busy or hot machine, but not in another governor or power profile, or with the top clock lowered, as those numbers compare with nothing.

`readers.py` times comic viewers on the books that `books.py` makes. It covers opening, turning pages, 40 quick presses and going to the last page. Each page carries its number as a band of colored cells, which the script reads off the screen, so every viewer is timed up to the page asked for. `readers_chart.py` draws the charts and prints the table of [comic-viewers.md](comic-viewers.md).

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
python3 -m unittest discover -s scripts/bench -v
cargo test --release --locked --features devtools optrace::
```

## Microsoft Store releases

The **Windows packages** workflow builds the same native x64 and ARM64 binaries, libmpv and third-party notices used by the portable Windows release. A release tag or Release Smoke selects the portable ZIPs. A manual run builds unsigned Store packages with Windows SDK MakeAppx and uploads them as Actions artifacts.

### Build a submission

1. Once the workflow is on the default branch, open **Actions → Windows packages → Run workflow**. Choose the branch containing the code to submit. Enter a Store version such as `1.0.0.0`. The Store version is independent of the Cargo version. Use the same version on both architectures and increase it for each update. The first three components are integers up to 65535, the first is positive, and the fourth is always zero. Record the version and workflow commit with the submission.
2. Download the two artifacts named `store-<version>-x86_64` and `store-<version>-aarch64` from the run summary. Extract `Rosier_<version>_x64.msix` and `Rosier_<version>_arm64.msix` from their ZIPs. Keep both files unsigned for upload. Microsoft signs the accepted packages. Building them requires neither a release tag nor a signing credential. [Microsoft’s package and version requirements](https://learn.microsoft.com/en-us/windows/apps/publish/publish-your-app/msix/app-package-requirements)
3. Before submission, test on a clean supported Windows desktop with the matching architecture. For sideload testing, sign a **copy** with a locally trusted test certificate whose subject matches the manifest publisher. Install the declared Desktop VC runtime framework, install the copy, and run the Windows App Certification Kit. Check Start launch, Explorer’s Open with, `rosier info`, a JPEG and an MP4, the privacy policy in the settings and uninstall. Keep the unsigned originals for Partner Center. [MSIX signing guide](https://learn.microsoft.com/en-us/windows/msix/package/sign-msix-package-guide) · [Store readiness checklist](https://learn.microsoft.com/en-us/windows/apps/publish/store-readiness-checklist)

### Submit in Partner Center

1. Open **Apps and games → Rosier** (Store ID `9MZHBM21CH39`) and start the first submission. In **Packages**, upload both extracted MSIX files. Check that validation shows `nao1215.Rosier`, publisher `CN=6F4F0898-AE87-4C36-B70A-4CA8E3AE3792`, display publisher `nao1215`, family `nao1215.Rosier_wb73yn57mpncc`, and Windows Desktop. Resolve any validation errors before continuing. [Upload app packages](https://learn.microsoft.com/en-us/windows/apps/publish/publish-your-app/msix/upload-app-packages)
2. Complete pricing and availability, category, age ratings and Store listings. Provide localized descriptions and representative screenshots for the listing languages. In **Properties**, disclose access to personal information (the user’s media and viewing history), enter the public privacy URL, and open it while signed out to check both languages. The app shows the same policy in **Settings · About Rosier**, from `docs/privacy/index.html`. For a branch-published project site the Pages source is `main`, `/docs`. [Privacy policy (English / 日本語)](https://rosierviewer.com/privacy/) · [Microsoft Store Policies §10.5.1](https://learn.microsoft.com/en-us/windows/apps/publish/store-policies#105-personal-information) · [App Developer Agreement §4 and §9](https://learn.microsoft.com/en-us/legal/windows/agreements/app-developer-agreement)
3. Explain the restricted capability in **Submission options**. Suggested text: “Rosier is a native Win32 desktop viewer. It needs runFullTrust to read the media folders the user selects, maintain a local SQLite index and launch its own media decoder helper with libmpv. It runs as the signed-in user and requires no administrator privileges.” The VC runtime comes from the Store framework dependency. The package contains libmpv, the matching Vulkan loader and their notices. [Capability declarations](https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/app-capability-declarations) · [Desktop VC runtime](https://learn.microsoft.com/en-us/troubleshoot/cpp/c-runtime-packages-desktop-bridge)
4. In **Notes for certification**, ask the reviewer to launch Rosier, add a folder containing a JPEG and MP4, open the photo and play the video. No account is required. Select the publishing schedule (manual **Publish now** if you want to control launch), review and submit for certification. Monitor the certification report before publishing. [Create an MSIX submission](https://learn.microsoft.com/en-us/windows/apps/publish/publish-your-app/create-app-submission?pivots=store-installer-msix)

### Updates after the first certification

Updates are submitted by hand. No workflow signs in to Partner Center, and the release workflow does not build Store packages.

1. After the GitHub release, run **Actions → Windows packages → Run workflow** and pick the release tag under **Use workflow from**. Tags before v0.10.3 cannot build Store packages. In Partner Center, open **Packages** of the published submission and read its version. Enter a higher one, normally by raising the third component (`1.0.1.0` becomes `1.0.2.0`). Partner Center rejects a package whose version is not higher than the published one.
2. From the run summary, download `store-<version>-x86_64` and `store-<version>-aarch64`, and extract the MSIX from each. The listing ships both x64 and ARM64.
3. In Partner Center, open Rosier and start a new submission. It starts as a copy of the published one. In **Packages**, remove the two old MSIX files and upload the two new ones. Listings, properties and certification notes carry over; change them only when the release changes what they describe. Submit, then publish once certification passes. [Create an MSIX submission](https://learn.microsoft.com/en-us/windows/apps/publish/publish-your-app/create-app-submission?pivots=store-installer-msix)
