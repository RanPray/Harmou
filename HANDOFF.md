# Harmou 0.1 handoff

## Start here

- Repository: [RanPray/Harmou](https://github.com/RanPray/Harmou). Keep working on branch **`harmou`**. The old `harmou-0.1` branch was renamed.
- Owner's working convention: use **Codex** as the author and committer for Codex work, keep contributor credit, commit and push each completed change, and update this handoff. Preserve user changes.
- [Download the latest signed Android preview](https://github.com/RanPray/Harmou/releases/download/v0.1-preview-r4/harmou-0.1-arm64-rust-preview-r4.apk). It is **r4**, package `app.harmou.android`, version name `0.1`, version code `4`. The source commit for the APK is [`12cab7d`](https://github.com/RanPray/Harmou/commit/12cab7de0931074ec2e7daeef3667666c3f4550f).

## Current scope

The APK is a **Rust device-check preview**. It reads real processor, architecture, Android version, Linux kernel, RAM and available storage. It does not download or unpack firmware, and it does not boot HarmonyOS. **Harker** is the Rust user-space runtime project. Its current implementation only checks the host kernel version. It is not a replacement for the Android host kernel.

The app and Harker must be implemented in Rust. The user approved existing Android NDK and native Adreno/Mesa or other GPU driver dependencies. The first support target is Snapdragon ARM64 with Adreno, Android 12+, Linux 4.19+, phones sold with at least 6 GB RAM, and **at least 30 GB free for new setup**. A spec match alone is not proof of driver or boot compatibility. The 30 GB check is for preparing the system, not reopening an installed container.

The UI should keep Harmou's own fluid design: a crimson storage/readiness panel, warm background, separated device details and motion tied to real state. The user rejected the earlier Droidmony-like screen, green accents, and Liquid Glass effects. Androi's UI and Droidmony's workflow were reviewed as references. The Rust app follows the phone's locale, with English fallback and UI strings in English, Indonesian, Arabic, Japanese, Vietnamese, Simplified Chinese and Traditional Chinese.

## Code map

| Path | Role |
| --- | --- |
| [`rust/android/src/lib.rs`](rust/android/src/lib.rs) | Rust `NativeActivity`, framework views and motion, hardware and locale readings |
| [`rust/src/device.rs`](rust/src/device.rs) and [`rust/src/locale.rs`](rust/src/locale.rs) | Device checks and ordered locale recognition |
| [`rust/harker/`](rust/harker/) | Harker host-kernel version check; firmware boot runtime remains to be implemented |
| [`app/src/main/res/values/`](app/src/main/res/values/) and sibling language directories | `harmou.xml` strings consumed by Rust |
| [`rust/android/build-apk.sh`](rust/android/build-apk.sh) and [`rust/android/sign-apk.sh`](rust/android/sign-apk.sh) | Build, align, sign and verify the ARM64 APK |
| [`app/`](app/) and upstream runtime folders | Compose/Droidmony comparison baseline, not the Rust release path |

Keep the existing AGPL-3.0 license and upstream credits. The legacy workflow is manual and produces a comparison build. Keep Huawei firmware separate from the APK and repository. The selected phone firmware is **Pura 70 Pro+, HarmonyOS 7.0.0.130 SP6**, approximately **7.12 GB**. Its manufacturer CDN URL and model metadata are in [`Firmware.kt`](shared/src/jvmMain/kotlin/Firmware.kt). It is a device update package. Availability and import are not verified in the Rust app.

## Build, signing and GitHub

Use Android SDK platform 35, build-tools 35.0.0, NDK r29 and Rust target `aarch64-linux-android`. Set `ANDROID_HOME` and, if needed, `ANDROID_NDK_HOME`.

```sh
rustup target add aarch64-linux-android
cargo check --workspace --locked --manifest-path rust/Cargo.toml --target aarch64-linux-android
bash rust/android/build-apk.sh
```

For signing, point `HARMOU_SIGNING_KEY` to the existing PKCS12 keystore and `HARMOU_SIGNING_PASSWORD_FILE` to its private passphrase file. The original signing key was preserved for r4, and its public certificate fingerprint is pinned in [`signing-cert.sha256`](rust/android/signing-cert.sha256). Preserve the package ID and signing certificate, and increase `versionCode` for each new distributable APK. Never commit the key or passphrase. The protected files are outside the checkout in `/workspace/scratch/harmou-signing` on the original machine. If they are unavailable in a new environment, recover the same key from the repository owner instead of generating a replacement. `bash rust/android/build-apk.sh --unsigned` can produce an aligned intermediate without a key; keep it separate from installable releases.

The [Rust APK workflow](https://github.com/RanPray/Harmou/actions/workflows/rust.yml) needs repository Actions secrets `HARMOU_SIGNING_KEY_B64` and `HARMOU_SIGNING_PASSWORD` for the existing signer. The integration received HTTP 403 on the Actions Secrets API, so an administrator still has to configure these secrets. The workflow fails before signing when they are missing.

The [r4 publication run](https://github.com/RanPray/Harmou/actions/runs/53140232607) succeeded. It verified and attached the already signed local APK. It did not sign anything or provision Actions Secrets. Direct asset upload through the workspace integration returned HTTP 401; the repository workflow identity could publish the asset.

## Verification and next steps

- **Verified:** local Android ARM64 release build; APK signature and 16 KiB alignment; r3/r4 certificate match; r4 version code and package; GitHub release asset. r4 APK SHA-256: `209f7f683c5b0470d29c16d981b8609253e3397b33248dff9459effad79a7577`.
- **Still needs a real phone:** r4 launch and rendering, storage and locale display, and updating over r3. If Android rejects the update, establish where the installed APK came from before suggesting an uninstall. Early CI builds used a different signer. An uninstall removes app data.
- **Black screen history:** The first preview was reported to open black. r2 cleared the surface and input queue that `NativeActivity` claims so Android views can render. r4 retains the fix, but it has not been confirmed on a phone. If it recurs, record device model and Android version and capture `adb logcat -d -s Harmou AndroidRuntime` immediately after launch.
- **Next feature milestone:** validate the preview on Snapdragon, then wire firmware download/import and verified installation progress into the Rust app. Implement Harker process loading and host integration, then bring up display and touch and verify first boot on real Adreno hardware. Avoid promising boot or firmware support before observing it.
