# 0002. GPUI on Web and Android

## Decision

Keep desktop on crates.io GPUI 0.3.0. Share the Rust model, item IDs,
assets and interaction contract. Keep desktop screens in desktop.
Both new hosts can run the same GPUI fixture, so Web and Android share
the client views in `rosier-ui`. On Web, we will add a DOM layer over the
canvas to expose the names of the search field and buttons to assistive
technology.

| Target | Support for #562 | Choice for client screens |
|:--|:--|:--|
| Desktop | Existing desktop suites | Keep GPUI and offline operation. |
| Web, Chrome on Linux | Run the fixture on WebGL2. | Keep the GPUI canvas and add a thin DOM layer that names its controls for assistive technology. |
| WebGPU | Diagnostic only. Headless Chrome produced blank frames. | Leave off by default. |
| Android x86_64 | Run the fixture on the API 36 emulator with Vulkan. | Keep GPUI behind the Android host while testing density changes and TalkBack. |
| Android arm64-v8a | Build and package only. No phone was connected. | Require a device run before adopting the adapter. |
| Other browsers, Android ABIs and iOS | Untested | No support decision yet. |

If the Android device fails input or accessibility, use native Android views
with the same model. Neither remote host is ready for release.

## Reproduce the experiment

Run from the repository root with Rust 1.100.0. Use a fresh target directory.
The measurements are from 1 January 2027. Each build time is one wall clock
sample on Linux. The builds used six Cargo jobs, CPUs 0 through 11, a 10 GiB
limit and nice level 10. Target outputs were empty. Host tools, crate downloads
and Gradle dependencies were cached. Other work shared the machine.

```sh
export CARGO_BUILD_JOBS=6
rustup target add wasm32-unknown-unknown aarch64-linux-android x86_64-linux-android
cargo install cargo-ndk --version 4.1.2 --locked
cargo fetch --locked
scripts/build-web.sh
python3 scripts/web/check.py
```

The Linux x86_64 script fetches wasm-bindgen CLI 0.2.131 if needed.
Serve the output with the [local HTTP server](../development.md#server-web-and-android-builds).
For Android, set the SDK and NDK paths as described there. The test used
JDK 17.0.2, SDK Platform 37.0, Build Tools 37.0.0, NDK 30.0.16248370,
Gradle 9.9.4 and Android Gradle Plugin 9.5.3.

```sh
scripts/build-android.sh --max-workers=3
adb install -r "${CARGO_TARGET_DIR:-target}/android/outputs/apk/debug/app-debug.apk"
adb shell am start -S -W -n io.github.nao1215.rosier/dev.gpui.mobile.GpuiInputActivity
```

The test used emulator 37.3.10 with KVM, a Pixel 6 profile and
`system-images;android-36;google_apis;x86_64` revision 7. Start the AVD with
`-no-window -no-snapshot -no-audio -no-boot-anim -gpu swiftshader -cores 2 -memory 3072`.
The APK targets API 37. Its minimum rose from 21 to 26 to match the adapter.
The timed run used Gradle's `--offline` flag after a first build.

## Measurements

| Measure | WebGL2 | Android x86_64 |
|:--|:--|:--|
| Build | 80.4 s including wasm-bindgen | 236.6 s for both ABIs including Gradle |
| Download | 17,385,725 bytes of Wasm and 158,346 bytes of JS | 40,952,116 bytes for the debug APK with release Rust libraries |
| Cold start | 416.5 ms from navigation to the GPUI frame callback | 752 ms in `am start -W` TotalTime after install |
| Before and after ten preview cycles | Wasm linear memory stayed at 16,973,824 bytes | Process PSS rose from 60,509 to 62,615 KiB |
| Scroll | 37.1 ms median, 44.8 ms p90 to the second animation frame | SurfaceFlinger reported 40 app frames at 35.6 fps |

Chrome 158.0.8127.88 used a fresh profile on localhost at 800 by 600.
The Wasm file alone took 5,142,639 bytes with `gzip -n`. HTTP served raw bytes.
Measure memory with `memory.buffer.byteLength` on the wasm-bindgen instance
and `adb shell dumpsys meminfo io.github.nao1215.rosier` on Android.
These measures cover different allocations. The grid screenshots matched
before and after the ten cycles on each host.

Chrome received 20 wheel events of 140 pixels at 150 ms intervals.
The first item changed from 0000 to 0100. The timing counts two
`requestAnimationFrame` callbacks from each wheel event. It does not
measure presentation. Android used `input swipe 440 1800 440 530 600`
at 1080 by 2400 and 420 dpi. The first item became 0008. Read the activity
layer in `dumpsys SurfaceFlinger --timestats` through the end of the fling.
Both runs used software graphics.

## Web findings

A library containing `pub fn view() -> gpui::Div { gpui::div() }` built with
`gpui = "=0.3.0"` and default features off. The first
`cargo build --target wasm32-unknown-unknown` took 45.8 s in the dev profile.
The [Web platform](https://github.com/zed-industries/gpui/tree/531fd5df2f7fb9c6f8406f885c5254dfa5755ba9/crates/gpui_platform_web)
ships in the same release. The registry packages `gpui`, `gpui_platform`,
`gpui_platform_web` and `gpui_renderer_wgpu` are all 0.3.0. They use wgpu
31.0.1. No fork or nightly toolchain was needed.

Disable default features and pass `false` for threading. Serve Wasm as
`application/wasm` and JS as a JavaScript module. No COOP or COEP headers
were needed. Use localhost or HTTPS for clipboard access. The bundled
[IBM Plex Sans Regular](https://github.com/zed-industries/gpui/tree/531fd5df2f7fb9c6f8406f885c5254dfa5755ba9/assets/fonts/ibm-plex-sans)
uses the SIL Open Font License 1.1. Canvas fallback supplied the Japanese
glyphs from the browser. The test machine had Noto Sans CJK JP.

* Open `/?backend=auto` with `--headless --enable-unsafe-swiftshader`.
  GPUI fell back to WebGL2 when Chrome had no WebGPU adapter. Adding
  `--enable-unsafe-webgpu` selected WebGPU. Chrome then lost the device.
  Add `--use-angle=vulkan --enable-features=Vulkan --use-vulkan=swiftshader --disable-vulkan-surface`.
  The frame callback ran but the screenshot was black. This result applies
  to this headless setup.
* Inspect the default page with `Accessibility.getFullAXTree`. Chrome
  exposed a canvas and an unnamed textbox. The GPUI search label and
  photo buttons were absent. We will add a DOM layer over the canvas
  to provide those names.
* Chrome DevTools Protocol composed `ゆうひ` with `Input.imeSetComposition`
  and committed `夕日` with `Input.insertText`. Focus left the field on
  preview and returned on click. Pasting ` 0001` after `夕日`
  left one result. Resizing to 420 by 620 preserved it. This did not test
  a physical Japanese keyboard or candidate window.

## Android findings

The [registry package](https://docs.rs/crate/gpui-mobile/0.1.0/source/src/lib.rs)
exports only `momentum`. Put `gpui-mobile = "=0.1.0"` in a new library
and `use gpui_mobile::android::jni;` in its source.
`cargo check --target x86_64-linux-android` fails with E0432.
It cannot resolve `android`. Use [the pinned source](https://github.com/itsbalamurali/gpui-mobile/tree/247d46235e3f5b09db8ef69c216d5ce3b354ce4e)
at `247d46235e3f5b09db8ef69c216d5ce3b354ce4e`. It also calls itself 0.1.0.
It pins the official GPUI and wgpu renderer to 0.3.0. Cargo.lock selects
android-activity 0.6.2 and accesskit_android 0.7.5. Gradle takes the Java
input and lifecycle helpers from that same checkout.

The project merged Android fixes on 30 December 2026. It had no release
tag at review. Its CI covers arm64. Upstream lists x86_64 and armv7 as untested.
The [manifest](https://github.com/itsbalamurali/gpui-mobile/blob/247d46235e3f5b09db8ef69c216d5ce3b354ce4e/Cargo.toml)
offers Apache 2.0, GPL 3 or later, or AGPL 3 or later.
Choose Apache 2.0 for this experiment. The pinned LICENSE-APACHE ends at
section 4. Confirm the complete notice before distributing an APK.
Android Lint warns about a static FrameLayout in GpuiPlatformView.
The fixture creates no embedded platform views.

* Remove `--release` from the Cargo invocation in Gradle and launch the APK.
  The emulator reported success, then crashed in
  `vulkan.ranchu.so!vk_common_SetDebugUtilsObjectNameEXT` during device
  creation. This precedes the first view. Release Rust reached the grid.
* A tap opened Gboard. Numeric input filtered the grid. A temporary test
  IME sent `setComposingText` twice and `commitText` through InputConnection.
  UI Automator exposed the Japanese text and button labels. Its XML said
  `clickable=false`, yet UiAutomation performed `ACTION_CLICK` on the first
  result and on the close button. TalkBack remains untested.
* Rotate with a preview open. Go Home and launch again. The logs showed
  TerminateWindow and InitWindow. The same process restored the surface,
  preview and scroll position. Changing density with `adb shell wm density 320`
  left two columns. A cold launch at 320 dpi showed three. Live density
  changes still need work.

## Input for kago in #562

Drive the real page and APK. Wait for the grid in the captured pixels.
A successful launch or a frame callback alone missed failures here.
The [shared fixture](../../crates/rosier-ui/src/lib.rs) uses virtual rows
for 10,000 IDs and one generated 1024 by 768 image. It needs no server.
Focus `写真を検索`, compose `ゆ` then `ゆうひ` and commit `夕日`.
Expect 5,000 matches starting at `夕日 0001`. Open it, verify the full
image and tap `閉じる`. Check the query and scroll position. Repeat after
resize or rotation and resume. Keep separate browser and device baselines.
Check accessibility actions alongside screenshots.
