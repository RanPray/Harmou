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
| Import, check and unpacking | yes | CI: a made-up package in the emulator; HUAWEI's real package whole, all sums right, in 76 s on ARM64 Linux | no |
| Sharing of logs | yes | the ZIP's form only | no |
| Harker's first part | yes | ARM64 Linux: HarmonyOS' own `sh`, `toybox`, `param` and `hilog` run from the real firmware (`harker/tests/harmony.sh`), and the cases of `guest.sh` | no |
| HarmonyOS starts, home screen | **no** | no | no |
| Turnip and PanVK in the APK | **no** | no | no |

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
| [`app/`](app/) and the other folders | Droidmony's code, for comparison; not in the APK |

`cargo run --example shot -- FOLDER LANGUAGE` draws every page into PNGs. `cargo run --example install -- PACKAGE.zip FOLDER` unpacks a firmware as the app does.

On the phone: `files/harmony/root` is HarmonyOS' "/", `files/harmony/installed` marks a finished install, `files/{harmou,harmou.prev,harker}.log` are the logs.

## Build, signing and CI

Android SDK platform 35, build-tools 35.0.0, NDK r29, Rust targets `aarch64-linux-android` and `aarch64-unknown-none-softfloat`.

```sh
cargo test --workspace --locked --manifest-path rust/Cargo.toml   # erofs-utils and e2fsprogs for the image tests
bash rust/android/build-apk.sh --unsigned                         # an intermediate, never to be handed out
```

[`rust.yml`](.github/workflows/rust.yml) runs on each push: tests and pictures, Harker on ARM64, the app in an emulator, and the APK signed with the Actions secrets `HARMOU_SIGNING_KEY_B64` and `HARMOU_SIGNING_PASSWORD`. With `[firmware]` in the commit message, or started by hand, it also loads HUAWEI's package, unpacks it and runs its programs in Harker. Nothing of the firmware is kept as an artifact; keep it so, and out of the repository.

**Nothing goes to GitHub Releases until 0.1 is stable** (the owner, 2027-01-01). Until then share the `harmou-apk` artifact of a run on branch `harmou`, and raise `versionCode` in `rust/android/AndroidManifest.xml` before each shared build. r5 was shared from run 53149449838; it lacks the links of HarmonyOS' "/", so its programs do not start there, and r6 makes the files again. r6 was shared from run 53152348596. For the release: write [`RELEASE.md`](rust/android/RELEASE.md) and have a tag `v0.1-preview-rN` with the same number pushed; the workflow publishes only when all tests pass. Claude's cloud sessions may push branches, not tags.

## Next

1. A result from a real phone: does r6 open (an early preview was black), does Harker's check pass, does the import end, does Settings, Test Harker run HarmonyOS' shell. The emulator test did not get the app into Arabic with Android's setting for one app's language; the phone's own language was not tried. Logs come from Settings, Share logs.
2. Harker toward HarmonyOS' init. Done: who a process is, whose a folder is, sockets that are files. Seen in CI next: `init` ends at once (it wants to be process 1), `samgr` and `sa_main` end with 255 (no binder), all miss `/dev/kmsg`. To do: init's number, mounts for each process, stand-ins for `/dev` and `/proc`, then binder with shared memory and access tokens. Droidmony's `docs/how-it-works.md` says what each needs.
3. Speed: calls of HarmonyOS' C library go through a signal now. Rewriting them at install to jump into Harker saves that.
4. Display, touch and sound drivers; Turnip and PanVK (`drivers/mesa`, `drivers/mali` build them) into the APK when there is something to draw.
5. Android's downloader cannot pause, so the app offers only cancel.
