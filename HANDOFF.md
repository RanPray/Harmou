# Harmou 0.1 handoff

## Start here

- Repository: [RanPray/Harmou](https://github.com/RanPray/Harmou). Work on branch **`harmou`**, commit and push each finished change, and update this file. Keep contributor credit and the owner's changes. The old line "use Codex as author and committer" was meant for Codex' own work.
- Package `app.harmou.android`, version name `0.1`. Every shared APK gets a higher `versionCode`. Releases: [GitHub Releases](https://github.com/RanPray/Harmou/releases).
- **New signer since r5 (2027-01-01).** The owner replaced r4's key on purpose. r4 has to be uninstalled once; from r5 on every version installs over the one before. The new key stays for good: never make another, never ask for it or its password. Its certificate is pinned in [`signing-cert.sha256`](rust/android/signing-cert.sha256).

## What works, and where it was seen

| | Built | Tested on a computer or in CI | Seen on a phone |
| --- | --- | --- | --- |
| Interface, all pages, 7 languages | yes | pictures of each page; the app itself in an Android 15 emulator | no |
| Download of the firmware | yes | the address works from CI (curl); Android's own download was not tried | no |
| Import, check and unpacking | yes | CI: a made-up package in the emulator; HUAWEI's real package whole, all sums right, in 76 s on ARM64 Linux | r7 completed preparation in 98.7 s on the reported Xiaomi. |
| Sharing of logs | yes | the ZIP's form only | r7 exported logs after the app relaunched. |
| Harker's first part | yes | ARM64 Linux: HarmonyOS' own `sh`, `toybox`, `param` and `hilog` run from the real firmware (`harker/tests/harmony.sh`), and the cases of `guest.sh` | no |
| HarmonyOS' init and services in Harker | yes | ARM64 Linux, real firmware: about 130 of its processes up together after 75 s, its apps registered (`bms.main.bundles.ready`) | no |
| Screen: memory for pictures and the composer, in Rust (`rust/drivers`) | yes | more than 500 pictures of HarmonyOS in a row, 720x1600. Seen in them: its status bar with the clock, and a small part of its first-start guide; the rest was black | no |
| Start button and Android compositor | yes | compiled | r7 produced the first 1280×2772 frame on Xiaomi 25053RT47C (Android 16, Adreno 825), then aborted in the release-fence callback. The fix needs a device retest. |
| Touch in HarmonyOS | yes | the blue control of the guide's first page was pressed and the language page came (run 53302694080) | not verified |
| Turnip and PanVK in the APK | built by `native.yml` | no | no |
| Home screen | **no** | its home app and lock screen report ready (`bootevent.launcher.ready`), not seen in a picture yet | no |

Claim a start of HarmonyOS only after it was seen on a real phone.

## What the owner wants

- The app and Harker in Rust. The Android NDK and native GPU drivers are fine. Droidmony's code is for ideas only: copy little, give credit, and be faster than it, measured on the same phone.
- ARM64, Android 12+, Linux 4.19+, 6 GB RAM, 30 GB free for the first setup. Adreno (Turnip) and, since 2027-01-01, Mali too (PanVK).
- The interface of 2027-01-01, approved from a picture: laid out like Androi, fluid like ColorOS 17, solid crimson on cream, motion that follows the real state. No Liquid Glass, no green, no Droidmony look. The phone's language by default.
- Share logs as in Androi, more of Androi's features where they fit, and a start test in CI, in the end up to the home screen.

## Code map

| Path | Role |
| --- | --- |
| [`rust/src/ui.rs`](rust/src/ui.rs) | All pages and their motion, drawn by the app itself; gives `Event`s, is told the state. TalkBack cannot read it yet |
| [`rust/src/gfx.rs`](rust/src/gfx.rs), `atlas.rs`, `text.rs`, `shape.wgsl` | Renderer on wgpu (Vulkan, GL), letters and icons, texts from `app/src/main/res/values*/harmou.xml` |
| [`rust/src/firmware.rs`](rust/src/firmware.rs) | The firmware's address, the package (ZIP64, sums of each image), install and remove. A package is known by its contents, never by its name |
| [`rust/src/image.rs`](rust/src/image.rs) | Takes files out of EROFS and ext4 images |
| [`rust/src/device.rs`](rust/src/device.rs), `locale.rs`, `logs.rs` | Device checks, languages, the logs' ZIP |
| [`rust/android/src/`](rust/android/src/) | The app: window, threads, and all calls to Android (`android.rs`) |
| [`rust/android/dex/`](rust/android/dex/) | Writes the one small class the APK needs for the file picker's answer |
| [`rust/harker/src/path.rs`](rust/harker/src/path.rs) | Where a path of HarmonyOS lies for Android |
| [`rust/harker/runtime/`](rust/harker/runtime/) | Harker itself, in the APK as `libharker.so`: loads a program and its loader, catches calls with seccomp and answers them |
| [`rust/harker/runtime/src/binder.rs`](rust/harker/runtime/src/binder.rs), `shared.rs`, `mounted.rs`, `stand_in.rs` | Binder between processes, the memory they share and the keeper that ends all with init, mounts for each process, and what answers for files and devices that Android does not show |
| [`rust/src/machine.rs`](rust/src/machine.rs) | Folders, model, input devices and parameters that HarmonyOS finds at its start; fingers and keys |
| [`rust/drivers/`](rust/drivers/) | HarmonyOS' side: `link` (the protocol with the app), `buffers`, `screen`; `native.sh` lays out what Mesa's builds give |
| [`rust/android/src/harmony.rs`](rust/android/src/harmony.rs), `screen.rs` | Starts it, follows its progress, shows its layers with Android's compositor |
| [`app/`](app/) and the other folders | Droidmony's code, for comparison; not in the APK |

`cargo run --example shot -- FOLDER LANGUAGE` draws every page into PNGs. `cargo run --example install -- PACKAGE.zip FOLDER` unpacks a firmware as the app does.

On the phone: `files/harmony/root` is HarmonyOS' "/", `files/harmony/installed` marks a finished install, `files/{harmou,harmou.prev,harker}.log` are the logs.

## Build, signing and CI

Android SDK platform 35, build-tools 35.0.0, NDK r29, Rust targets `aarch64-linux-android` and `aarch64-unknown-none-softfloat`.

```sh
cargo test --workspace --locked --manifest-path rust/Cargo.toml   # erofs-utils and e2fsprogs for the image tests
bash rust/android/build-apk.sh --unsigned                         # an intermediate, never to be handed out
```

[`rust.yml`](.github/workflows/rust.yml) runs on each push: tests and pictures, Harker on ARM64, the app in an emulator, and the APK signed with the Actions secrets `HARMOU_SIGNING_KEY_B64` and `HARMOU_SIGNING_PASSWORD`. With `[firmware]` in the commit message, or started by hand, it also loads HUAWEI's package, unpacks it and runs its programs in Harker. `[trace]` beside it also writes down each call. [`native.yml`](.github/workflows/native.yml) builds Mesa and the security chip into the cache that the firmware job and the APK take `build/native` from. Nothing of the firmware is kept as an artifact; keep it so, and out of the repository.

**Nothing goes to GitHub Releases until 0.1 is stable** (the owner, 2027-01-01). Until then share the `harmou-apk` artifact of a run on branch `harmou`, and raise `versionCode` in `rust/android/AndroidManifest.xml` before each shared build. r5 was shared from run 53149449838; it lacks the links of HarmonyOS' "/", so its programs do not start there, and r6 makes the files again. r6 was shared from run 53152348596. For the release: write [`RELEASE.md`](rust/android/RELEASE.md) and have a tag `v0.1-preview-rN` with the same number pushed; the workflow publishes only when all tests pass. Claude's cloud sessions may push branches, not tags.

## Next

1. Retest r9 over r7/r8 on the reported Xiaomi, keeping its prepared firmware. Press Start and verify that the app stays alive beyond the first compositor transaction. Record whether the whole screen and touch work separately. If it exits or stays black, export Settings → Share logs again.
2. The home screen in CI. render_service draws with Mesa's lavapipe (`harker/tests/lavapipe.sh`, `lavapipe.c`). On the first start HarmonyOS installs its apps (all succeed since aef41b4), activates user 100 and has appspawn start `com.ohos.sceneboard` in a room of its own; a child goes on with the binder its parent opened (`child` in `binder.rs`), though appspawn must not open it at all: an app would keep appspawn's identity. HarmonyOS' libraries tell appspawn by `/proc/self/cmdline`, which therefore shows a program its own words (`own_words`). Pictures come as `SHEET` lines in the firmware job's log and HarmonyOS' own log as `HILOG` lines (base64, xz). `lavapipe.c` also changes what lavapipe cannot take: it drops `ArrayStride 0` from shaders and lets each colour picture be read. That is for CI only; the phone's drivers come from `drivers/mesa`. A context manager is visible from its next binder call on or 50 ms later (`named`), because samgr crashed once at its start; without the 50 ms samgr and init waited 50 s for each other on the phone. `[fault NAME]` in the commit message attaches gdb to that program and tells where it faults (`harker/tests/fault.py`). `[rounds N]` stops after N times 10 seconds, and `[look]` runs only `harker/tests/look.sh`, for questions about HarmonyOS' files.
3. Speed: calls of HarmonyOS' C library go through a signal now. Rewriting them at install to jump into Harker saves that.
4. Sound, network, sensors and the other devices of HarmonyOS. A notification that keeps the app alive in the background.
5. Android's downloader cannot pause, so the app offers only cancel.

### r7 crash at the first Android frame

The r7 log export records import, a passing Harker self-test, guest readiness milestones and the first 1280×2772 frame. The Harmou process then received SIGABRT on a Binder thread. The abort message is `ASurfaceControl not found` in `ASurfaceTransactionStats_getPreviousReleaseFenceFd`. The standalone native-crash attachment is a different process and is not evidence for this failure.

In r7, completion queried every preallocated layer, but Android provides stats only for layers it reports for that transaction. The r9 fix keeps each displaced buffer alive with its layer and queries a fence only if the callback's stats include that layer. It retains compositor completion and the existing fence wait before acknowledging the frame. No physical-device retest yet. This change addresses the host crash; the earlier partial-frame observation in the CI guest remains open.

The signed r9 retest APK is in [Actions artifact 18420279487](https://github.com/RanPray/Harmou/actions/runs/53186977699/artifacts/18420279487) from commit `1ed6f76`. Android ARM64 Cargo check and the CI signed APK, logic/UI and Harker jobs passed. Install it as an update over a matching r7/r8 APK without clearing app data. This is for retesting the compositor crash on the Xiaomi; CI does not reproduce that physical-device abort.

### r9 black screen and r10 display work

On the same Xiaomi (SM8735 / Adreno 825, Android 16), r9 logged service readiness, opened the guest screen at 1280×2772 and received a one-layer frame. Harmou stayed alive through Enter, StopBoot and ShareLogs. The older SIGABRT in this export was from the prior r7 session. The r9 signed job restored the native graphics cache and packaged its driver tree. The Qualcomm Vulkan adapter logged at app startup describes Harmou's own UI renderer; it does not identify the Vulkan driver that HarmonyOS used.

r10 keeps the UI swapchain attached during fullscreen guest display and avoids presenting or resizing that swapchain while the guest is visible. It waits for a frame with a registered Android hardware buffer before switching to the guest UI. Incoming layer geometry and buffer matches are logged for the first frames. Signed CI now requires Turnip, PanVK, the Vulkan bridge, EGL, and both display modules. The Android emulator test submits a pattern through the real hardware-buffer and SurfaceControl path and checks four colored screen regions. The synthetic test does not boot HarmonyOS or exercise physical Adreno or Mali. Keep the known partial guest render and phone GPU verification open until a real device shows the full UI.

### r11: Adreno 825 profile

The owner has Adreno 825. r11 requests Turnip's system-memory rendering mode (`TU_DEBUG=sysmem`) for exactly that model and logs the selection. The Android host UI driver and other GPU models are unaffected. A separate project observed this mode correcting Adreno 825 GMEM corruption on hardware. That evidence is not confirmation of the same root cause or a fix on this phone. Recheck first frame, full screen and touch on the reported device. [Adreno 825 driver evidence](https://github.com/xishanp/Husk/blob/75fc8d027dfd72edb5fe8d0a7503450167a53269/docs/design/gpu-chip-patches.md)

The signed [r11 ARM64 APK](https://github.com/RanPray/Harmou/actions/runs/53189019642/artifacts/18420464697) passed the CI driver inventory, signing job and logic/UI and Harker tests. The emulator's fixed r10 compositor code produced a visible red/green/blue/yellow pattern on its real Android surface ([screenshot artifact](https://github.com/RanPray/Harmou/actions/runs/53188817845/artifacts/18421666241)). The automated sample in that run hit Android's fullscreen tutorial overlay. Pixels outside the overlay confirmed all four regions. Commit `5be10fa` configures the emulator to dismiss the tutorial before the test; [rerun](https://github.com/RanPray/Harmou/actions/runs/53189423137) status should be checked separately. No device boot or Turnip/PanVK rendering claim is made from the synthetic pattern.

### r12: replace vendor graphics symlinks

The r10 real-firmware test completed and reached launcher-ready, but its last captured screen was mostly black with a blue control at the bottom. The driver's post-overlay listing still had `libEGL_impl.so -> libhvgr_v200.so`. A local fixture reproduced that `cp -a` can follow pre-existing destination symlinks and overwrite the same vendor file for different EGL/GLES inputs. CI now replaces destination symlinks and compares the four guest Mesa libraries byte-for-byte with the native cache. Android removes the stock EGL/GLES paths before extracting the driver overlay and checks that the replacements are nonempty regular files before recording the overlay version. This change keeps the installed firmware and applies on next start. The extent of any improvement to actual guest rendering still needs verification.

The signed [r12 ARM64 APK](https://github.com/RanPray/Harmou/actions/runs/53189779368/artifacts/18421518989) is available for in-place update over r9–r11 with the same signer. The [corrected Android emulator regression](https://github.com/RanPray/Harmou/actions/runs/53189423137/job/164711093999) passed and logged `Android compositor: all four quadrants visible`. This covers a real Android surface and hardware-buffer replacement with a synthetic image. The [r12 real-firmware run](https://github.com/RanPray/Harmou/actions/runs/53189779368) additionally checks the guest library installation; check its captured guest frames separately before claiming a fully drawn UI.

### r13: keep boot controls visible and verify firmware frames

The [r12 firmware job](https://github.com/RanPray/Harmou/actions/runs/53189779368/job/164712404176) passed service startup and driver installation. Its final capture `seen-00059.ppm` still showed a small blue control on a black screen. The guest log records repeated `vkCreateImage` failures in `render_service` for format 1000156003 (NV12). Those errors came from the software Vulkan test and occurred before launcher-ready. The cause of the final near-black frame and the exact failure on physical Adreno 825 are open. The APK already contains the HarmonyOS Vulkan bridge, Turnip, PanVK and Mesa EGL/GLES. The owner's Androi archive also uses Turnip and PanVK, behind its Metal-to-Vulkan bridge.

Harmou now leaves its boot page open when the first registered guest buffer arrives. **Open HarmonyOS** is explicit, and **Share logs** and **Stop** stay on the boot page. The compositor preserves acquire fences when it presents a frame queued before entering. Android's DMA-buffer descriptor search now rejects fds when the size query fails. A log export during boot includes a bounded guest `hilog` dump filtered to Vulkan bridge and Skia tags. Export it while the guest is still running after returning to Harmou with Android Back.

The emulator test checks that a synthetic first frame leaves Harmou visible until Enter, then checks four colors through the Android compositor. The real-firmware test waits for acquire fences before reading its frames and fails when the last capture is missing or less than 5% of pixels rise above black. Passing this check only establishes visible output. Verify the specific guest screen, touch and the physical GPU separately.

The r12 guide also logged `WelcomeComp:The first video did not finish playing`. The opt-in `[guide tap]` test uses the normal virtual touch device to tap the visible blue control after the guide reports boot complete. It records the frame before the tap. Compare later frames and guide logs to see whether the next screen can draw. This diagnostic uses the software-rendered ARM64 guest.

The [signed r13 APK](https://github.com/RanPray/Harmou/actions/runs/53223377536/artifacts/18435805265) was built on commit `c4c7371` with the persistent key. The [r13 ARM64 firmware test](https://github.com/RanPray/Harmou/actions/runs/53223377536/job/164819282679) reached `bootevent.launcher.ready`. Its final frame `seen-00055.ppm` showed the blue welcome control and only 2.5% of pixels above black, so the visual check failed. Use the r13 boot-page log export after returning from the black guest screen on the Xiaomi. The CI result establishes that software rendering still has the problem.

### r14: Xiaomi r13 retest

The Xiaomi 25053RT47C remained black on r13. The owner's `harmou-logs-1798850437.zip` records Adreno 825, the Mesa overlay installed, Turnip's requested `sysmem` profile, and exactly two 1280×2772 submissions with registered Android buffers. Harmou stayed alive through repeated Enter and Back. The session's kmsg shows the real `bootevent.bms.main.bundles.ready` parameter write but no `bootevent.launcher.ready` write. The r13 UI reported launcher-ready early because it matched init's registration of that parameter.

r14 advances progress only on actual parameter writes. The two distinct questions for the physical retest are whether the first frame contains colored pixels and whether the guest keeps submitting frames. Harmou now logs a small grid count of lit and nontransparent pixels from initial hidden RGBA buffers after their acquire fence is ready. It exports recent filtered graphics and setup-guide lines from the guest's own compressed HiLog rotations if the live query has no graphics output, including after a stopped boot. Neither the r13 requested Turnip profile nor the firmware CI's software rendering verifies the GPU path on the phone.

The [r13 guide experiment](https://github.com/RanPray/Harmou/actions/runs/53224284109/job/164822253609) sent the virtual tap, but still ended on `seen-00015.ppm`, the frame from before the tap, at 0.7% lit coverage. It did not demonstrate a guide-page transition. The [signed r14 APK](https://github.com/RanPray/Harmou/actions/runs/53224691003/artifacts/18435890818) uses the existing signer. The failed emulator fixture screenshot showed the Arabic Open button on the right. The follow-up test uses that position after checking the frame has not opened automatically.

The [r14 real-firmware run](https://github.com/RanPray/Harmou/actions/runs/53224691003/job/164823623149) reached a real launcher-ready parameter write. Its opt-in guide tap left the final capture unchanged at `seen-00172.ppm` (2.5% lit), so the visual check failed again. This is a separate observation from the Xiaomi r13 boot, which did not reach the launcher-ready parameter write. No full guest screen is verified.

The [corrected r14-code Android emulator test](https://github.com/RanPray/Harmou/actions/runs/53225132153/job/164824821822) passed. It keeps the guest closed until the mirrored Arabic Open button is tapped and then verifies all four synthetic quadrants on Android. The guest-firmware and physical Snapdragon issues remain open.

### r15: return to the guest, GPU settings, and frame rate

The Xiaomi r14 export `harmou-logs-1798852497.zip` showed three full-size RGBA buffers with 0/576 lit samples and 576/576 nontransparent samples each. Android received black pixels before entering the guest. This session reached `bootevent.bms.main.bundles.ready` but did not log an actual launcher-ready parameter write. The device export followed Stop, and had no matching persisted graphics lines. Keep the rendering and launcher problems open.

The Android presenter now retains the last guest buffer references and acquire fences whether the guest is visible or hidden. Re-entering replays the retained frame, including when the guest submits no new frames. Suspending detaches the guest window and returning shows Harmou's controls. Back from boot can open Harmou pages without creating a second guest; Stop still ends it. The status reports a wait for the next boot milestone after 45 seconds instead of advancing past 85% without evidence.

Settings offers Auto, the compatible bundled Turnip or PanVK, and Imported. Raw ARM64 HarmonyOS ICDs and ZIPs containing the correct library basename are accepted. Ordinary Bionic Android drivers are unsupported. The names are `vulkan.tu.so`, `vulkan.mali.so` or `vulkan.mali.jm.so` depending on the phone. The selected imported driver replaces only that guest ICD, is applied on the next boot, and can be switched back to the bundled driver. Renderer GPU is available. System Android Vulkan and the guest CPU renderer are displayed as unavailable. The test-only Lavapipe stack has no supported phone distribution here.

The optional Androi-style overlay is a short, low-left pill showing completed Android guest transactions per second and the configured guest driver, e.g. `60 FPS · Turnip`. The label identifies the selected ICD path, so it alone does not prove a Vulkan device initialized. The emulator regression checks a synthetic frame survives Back and reopen without resubmitting it.

The [signed r15 APK](https://github.com/RanPray/Harmou/actions/runs/53229471894/artifacts/18437187301) was built from `6f6743a` with the persistent signing key. Sixteen host Rust tests and the production ARM64 Cargo check passed. The [r15 run](https://github.com/RanPray/Harmou/actions/runs/53229471894) also contains the GPU settings screenshots. The correction after the first r15 build localizes the GPU settings labels and retains the boot page until an in-progress Stop finishes.

The [r15 Android emulator](https://github.com/RanPray/Harmou/actions/runs/53229471894/job/164838877847) showed the four synthetic color quadrants before Back, after re-entry with the cached frame, and after Home and Activity resume. The screenshot sheet also shows the low-left FPS pill. This verifies Android's presentation lifecycle with synthetic pixels. The earlier [firmware run](https://github.com/RanPray/Harmou/actions/runs/53229352422/job/164838736393) from the r15 re-entry implementation reached the launcher-ready parameter write but failed the visible-frame check at 2.5% lit.

The final [r15 firmware job](https://github.com/RanPray/Harmou/actions/runs/53229471894/job/164839099311) likewise reached launcher-ready, but its last captured frame was only 2.5% lit. The black guest render still needs a physical-device retest and a renderer fix. No release was published.

### r16: fix the r15 boot regression on Xiaomi

The owner's `harmou-logs-1798855027.zip` shows Android 16 SELinux denied the app's attempt to create a hard link to `vulkan.tu.so`. Harmou logged EACCES immediately after installing the graphics overlay, before preparing or launching the guest. The kmsg in that export was from r14. This is separate from the previous black guest frames.

r16 leaves the bundled ICD untouched for ordinary Auto, Turnip, or PanVK boots. Imported drivers use regular-file copies and an atomic rename. Returning to the bundled selection restores the backup by rename. No firmware reimport or permissions change is required. New boot attempts clear kmsg before graphics setup so a pre-boot failure cannot report old guest milestones. CI now exercises bundled → imported → bundled under the normal Android app UID before testing the compositor, while Rust tests cover a failed import, repeated imports, and the unchanged bundled file on default startup. The guest renderer's black-screen issue remains independently open.

The [signed r16 APK](https://github.com/RanPray/Harmou/actions/runs/53232791385/artifacts/18438138546) is the ARM64 build from `31061eb` and uses the persistent signing key. It installs over r15 with app data retained. Local workspace tests (20 total) and Cargo checks for Android ARM64 and the x86_64 emulator target passed.

The [r16 Android emulator](https://github.com/RanPray/Harmou/actions/runs/53232791385/job/164849554259) passed bundled → imported → bundled selection under the app UID and the existing four-quadrant re-entry check. The [r16 firmware run](https://github.com/RanPray/Harmou/actions/runs/53232791385/job/164849773290) failed the visible-frame threshold. No physical retest of the new APK was available.

### r17: display clock and launcher diagnostics

The Xiaomi r16 export `harmou-logs-1798855898.zip` confirms the hard-link boot regression is fixed on that phone. The guest reached the bundle-ready write and delivered two opaque black frames before the display was opened. The export ended about 168 seconds after Start without a write to either account-ready or launcher-ready. The guest output is black independently of the Android activity's attach/detach events.

The display protocol sent refresh before finishing its startup handshake, and the guest ran the compositor's external vsync callback directly on the socket receiver that also handles releases. r17 sends HELLO first, drops refresh packets when the peer's socket is full, and runs callbacks from a separate worker that coalesces queued refreshes to the latest timestamp. Presentation acknowledgements cannot move backwards. This fixes concrete display scheduling issues. The traces do not establish that those issues caused the account or launcher stall on the Xiaomi.

Harmou samples hidden boot buffers periodically, waits for visible content before enabling Open, and uses launcher-ready only when no buffer could be sampled. Boot progress separately tracks the guest's account-ready write. Share Logs now queries live HiLog without tag arguments before filtering display, app spawn, and launcher events locally, and reuses the same filters for on-disk rotations.

The [signed r17 APK](https://github.com/RanPray/Harmou/actions/runs/53234697988/artifacts/18439417445) is the ARM64 build from `dcc9e86`. It uses Harmou's persistent signer and can update r16 in place. The app/Harker workspace, driver workspace, and Android target checks passed locally.

The [r17 Android emulator job](https://github.com/RanPray/Harmou/actions/runs/53234697988/job/164855778750) passed its synthetic compositor and re-entry checks. The [r17 real-firmware job](https://github.com/RanPray/Harmou/actions/runs/53234697988/job/164856031852) wrote both account-ready and launcher-ready, but the last capture `seen-00007.ppm` was still only 2.5% above black and failed the visual check. No r17 physical Xiaomi result was available.

### r18: preserve distinct guest process identities

The Xiaomi r17 export `harmou-logs-1798857329.zip` stayed at bundle-ready for roughly 4½ minutes, publishing that same key 11 times. There was no account-ready or launcher-ready write. The early black frames are still present. The partial persisted HiLog includes a guest account lookup error. The same message also occurs early in the working-account Linux CI boot, so the message alone is inconclusive. The repeated ioctl 0xf546 is a database file-monitor probe that public OpenHarmony SQLite treats as optional when it fails.

There is a Harker process identity collision in the phone trace. `bms_event` (PID 18107) and `msdp` (PID 26299) use the same slot with the old modulo-8192 indexing. This could discard the earlier process's identity from socket credential and exec lookups. r18 uses one slot per actual Linux PID in a sparse region after the Binder buffers. Reads and writes share a lock so callers get a coherent identity snapshot. The change fixes process identity collisions. Its effect on Xiaomi account activation and guest rendering awaits device testing.

The opt-in `[warm boot]` CI run starts the real firmware, then starts it again with the same guest data. It archives only the first session's diagnostics inside the runner and checks for account-ready and launcher-ready on restart. The display gate checks the second boot's last frame.

The [signed r18 APK](https://github.com/RanPray/Harmou/actions/runs/53254950963/artifacts/18449090067) is the ARM64 build from `b4614b9`. It uses the persistent signer and updates r17 in place. The workspace regression tests, local ARM64 source/build checks, and the hosted Harker ARM64 test passed.

The [r18 Android emulator job](https://github.com/RanPray/Harmou/actions/runs/53254950963/job/164920566104) passed the Android presentation and re-entry checks. The [r18 real-firmware job](https://github.com/RanPray/Harmou/actions/runs/53254950963/job/164920735822) reached both account-ready and launcher-ready on the initial boot and after restarting with the same guest data. The final frame after restart, `seen-00018.ppm`, still had only 2.5% of pixels above black and failed the visual check. The Linux firmware job uses its own Vulkan setup. Whether r18 clears 85% or displays the launcher on the physical Xiaomi with Turnip is still unverified. On the next phone export, compare account-ready and launcher-ready writes with its display-frame diagnostics.


### r20 on the Xiaomi: HarmonyOS starts, and hears no finger

r21 (run 53312333886, 7c34a0e, all jobs green with `/dev/input` closed) has both fixes below and no longer waits 25 s in init. Not tried on a phone yet. The next shared build is r22.

Seen on the phone on 2027-01-02 (25053RT47C, Adreno 825, Android 16, the owner's screenshots): HarmonyOS reaches `bootevent.launcher.ready` about 125 s after Start on a first start, and the first page of its setup guide (a blue button on black, whose background would be a video that is not in the firmware) is drawn by Turnip. Nothing happened on a tap, for two reasons:

1. **No input service.** Its programs log `MultimodalInputConnectManager: CHKPF(sa) is null`, and `multimodalinput` never publishes SA 3101. It asks for news of `/dev/input` with `inotify_add_watch`, which Harker did not catch, so Android was asked about its own `/dev/input` and refused (`avc: denied { read } for name="input"`). Call 27 is now put in HarmonyOS' folder. A runner's `/dev/input` is open, so CI did not show it; `harmony.sh` closes it now.
2. **The screen sleeps after 30 s without a finger**, and a finger does not wake it. This was also why the picture stood still in run 53310219928. While its screen is seen, the app presses KEY_WAKEUP (143) every 15 s (`harmony::run`).

### r19: what stopped the Xiaomi at 85%

The r18 export `harmou-logs-1798896333.zip` has the whole kmsg of a start that was stopped after 410 s. Two faults are in it that the tests could not show:

**Answered by r19's log (fixed in r20, confirmed on the phone):** `harmony-reports.txt` shows `installs` failing `OpenEncryptionHandle` with `Error loading shared library system/lib/libcode_crypto_metadata_process_utils.z.so: No such file or directory` for app after app. That path has no "/" in front, so it is meant from the working directory. The app gives Harker `/data/user/0/app.harmou.android/...`, the phone's kernel answers `getcwd` and `/proc/self/fd` with `/data/data/app.harmou.android/...`, and Harker compared the two: each relative path and each path from an open folder went wrong. So the apps were installed and removed again, and the user with them. Harker now starts again under the kernel's own name for its root. `guest.sh` and `harmony.sh` go through a root with a link in its name, as on the phone. Proved in CI with such a root: without the fix (run 53309571473) the user is made again after each `bundles.ready` with the same `OpenEncryptionHandle` error, with it (run 53309870636) `account.ready` and `launcher.ready` come. init also waited five times five seconds for devices that never come (`wait` in its cfg); Harker tells it they are there since 5f5cc4d, which is not in r20 (run 53309870636): in its first CI run (53310219928) the guide took the tap but the picture did not change, and whether that is by chance is open. Stop now keeps HarmonyOS' log as `harmony-now.txt` when the home screen was not reached. HarmonyOS' compressed logs are binary: a record is length (u16), `18 xx`, seconds, nanoseconds, boot seconds, pid, tid (u32 each), 4 more bytes, then `process/Tag`, a zero and the arguments; the format strings are left out.

1. **User 100 was made again and again.** `GenerateUserKeys ... user=100` and `bootevent.bms.main.bundles.ready` come nine times, about 35 s apart, each with all apps installed anew, and no `bootevent.account.ready`. Each round has `SetQuotaPrjId: get xattr failed, errno=13`: Android's SELinux refuses an app that ioctl (`FS_IOC_FSGETXATTR`). Harker now answers it and its counterpart itself, tells a program that Android refused an ioctl "not known" (ENOTTY) in place of "permission denied", and makes a copy where `linkat` is refused. **These refusals are not the cause:** under `android.c` HarmonyOS made its user also without the answers (run 53304006130). In CI `bootevent.bms.main.bundles.ready` is written when `CreateNewUser` ends, and accountmgr writes `account.ready` 0.3 s later (run 53306314605), so on the phone something fails between those two or `CreateNewUser` answers with an error. A start that is cut off while it installs, and then a second one, makes its user too (`[cut boot]`, run 53305008282). The cause is open; r19's `harmony-now.txt` of a start that hangs should name it: look at accountmgr (`AccountMgrService`, `AccountCommonFwk`) and `BundleUserMgr` after each `bundles.ready`.
2. **50 s of waiting at the start.** init ran `sdc ... init_main_user` and waited; storage_daemon waited for samgr; samgr had named itself binder's manager and waited for init's parameter service before its next binder call, and only that call made it visible to others (since 98e8a05). It is visible after 50 ms now.

`harker/tests/android.c` refuses in the tests what Android refuses an app (`linkat` and the file ioctls); `harmony.sh` runs all of HarmonyOS under it. Add there what a phone's log shows next.

HarmonyOS refused the touch screen until r18 ("Invalid path /dev/input/event0"): its pipes now look like the devices 13:64 and 13:65 (mode bits set by `machine.rs`, read in `owner`). The guide's first page is black with a blue control because its video `welcome_port_one.mp4` is not in the firmware's package; `check-frame.py` fails on that page although it is drawn whole. Some icons are still drawn as boxes by lavapipe.

"Share logs" has two more files: `harmony-now.txt`, all of HarmonyOS' log while it runs, and `harmony-reports.txt`, its stored logs and reports of crashes and freezes.

Since r19 a first start that ended before `account.ready` is begun anew: `machine::begin` empties `data` except its logs until `harmony/lived` exists. `refused.log` has each call that ended with EPERM, EACCES or ENOSYS, once for each kind (program, number of the call, error, ioctl, path); the firmware job prints its own as `REFUSED` lines, so a phone's can be compared with it. Only calls that Harker catches are in it.

Keep the start running while "Share logs" is pressed: HarmonyOS' own log is read from its service, which is gone after Stop.
