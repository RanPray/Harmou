# Harmou 0.1 handoff

## What is in this checkout

- Original Harmou Compose screens for the compatibility check, home, firmware selection and import, with an opaque red theme and a new launcher mark.
- Upstream Droidmony runtime and installation jobs, with AGPL notices kept. Harmou uses Android's current locale and offers the Android app-language settings on Android 13+.
- `app.harmou.android`, version name `0.1`, version code `1`. The internal Kotlin/Java namespace is retained for native bindings.
- First target: ARM64 Snapdragon/Adreno, Android 12+, Linux 4.19+, 6 GB RAM and 30 GB free for setup. A matching specification alone does not establish that the installed driver can start HarmonyOS.
- Firmware is obtained separately. Harmou preserves Huawei's stock activation and protected-content handling. Device boot and availability of individual Huawei services need real-device checks.

## Build and trial

The [Build workflow](https://github.com/RanPray/Harmou/actions/workflows/build.yml) prepares the native components, builds the Android APK and uploads `harmou-0.1-arm64`. The APK is signed for initial testing; keep the same private signing key for future updates. A per-build fallback key is not suitable for in-place upgrades.

On a supported Snapdragon phone, install the APK, confirm the first screen reports storage and kernel correctly, then use Download or Import. After setup, start HarmonyOS and note which stage and device model appear if the first frame never arrives. Check that HarmonyOS opens a second time and that a device locale change switches the new Harmou labels.

No physical Snapdragon phone is connected to this workspace. Live build and artifact status are recorded in GitHub Actions.

## Rust migration

The working branch is `harmou`. The owner confirmed Rust for the app and **Harker**, the user-space runtime. Android's kernel and NDK, Adreno/Mesa and other GPU driver dependencies can remain native. Neither the Compose UI nor the inherited C/C++ runtime satisfies the Rust release requirement.

The Rust workspace contains device eligibility and ordered locale selection. Harker currently owns the Linux host version check. The Android preview uses NativeActivity with its UI constructed entirely from Rust through the Android framework. On open/resume, it reads real processor, ABI, Android version, Linux version, RAM and free space. Its app text follows the Android locale list and falls back to English. No firmware will be downloaded or run in this preview.

Build with `bash rust/android/build-apk.sh` after installing the Android SDK build tools, platform, NDK and Rust target `aarch64-linux-android`. The [Harmou Rust workflow](https://github.com/RanPray/Harmou/actions/workflows/rust.yml) publishes `harmou-0.1-arm64-rust-preview`. This preview uses a test signing key. A real device is still needed to validate launch and visuals.

Next integration: connect firmware download/import and installation states, implement Harker process loading and host integration, then bring up display and touch before trying first boot on an Adreno phone. The original Compose APK workflow is a manually invoked reference build and does not count as a Harker release.

### Local preview build verification

The signed ARM64 preview was built locally from commit `7fcad40` with Android NDK r29 and SDK build-tools 35.0.0. The APK is at `build/rust-android/harmou-0.1-arm64-rust-preview.apk` in the build workspace. Its SHA-256 is `f86d9c7236937ca1ad9b7ebfcd314a9eaf603e11e9fe8a5a1c271ca24110ba1c`.

`apksigner verify` passed. AAPT reported package `app.harmou.android`, version `0.1` / code 1, Android 12 minimum and ARM64 native code. The packaged library exports the NativeActivity entry point and passes the APK alignment check. Installation and screen rendering have not been tested on a physical phone. The local build and the CI build may have different preview signing keys.

The original Rust APK Actions run failed because the runner did not expose `sdkmanager` on PATH. The workflow now uses the same official Google platform, build-tools and NDK archives as the verified local build, with no dependency on an installed `sdkmanager`.

### Rust preview r2: possible black screen on startup

A device reported a black screen when opening the Rust preview. Android's NativeActivity calls `takeSurface(this)` and `takeInputQueue(this)` before loading the native entry point. The preview renders Android widgets, so its first Rust callback now clears these handlers and restores an RGBA window before the decor attaches. JNI setup failures now produce an error view and a `Harmou` log entry where possible. See [NativeActivity](https://github.com/aosp-mirror/platform_frameworks_base/blob/main/core/java/android/app/NativeActivity.java) and [ViewRootImpl](https://github.com/aosp-mirror/platform_frameworks_base/blob/main/core/java/android/view/ViewRootImpl.java).

The rebuilt local APK is `build/rust-android/harmou-0.1-arm64-rust-preview-r2.apk` (SHA-256 `2b902addc3fb3ffa56d3e1978c5a8e781ed431ea63c313467913f26955338da2`). Cargo compiled the Android ARM64 target and APK signature/alignment checks passed. This local APK uses the same signing certificate as the previous local preview, with version code 2 and version name 0.1. No physical-device confirmation yet. If the screen still fails, capture `adb logcat -d -s Harmou AndroidRuntime` after launch and note the device and Android version.

### Rust preview r3: Harmou visual layout

Replaced the generic spec-check screen with Harmou's storage-led layout: a solid crimson readiness panel, measured storage progress toward 30 GB and a separate device details section on a warm canvas. Motion follows Android's animator setting; the panel and details enter at different speeds without delaying the checks. The Rust NativeActivity retains Android's window/input ownership fix from r2. App copy follows the system locale with seven languages.

Local artifact: `build/rust-android/harmou-0.1-arm64-rust-preview-r3.apk` (SHA-256 `7b896f0f3f07f093a7ca608cad112792c402e4352a20647151bbdadac0a47972`). Android ARM64 Cargo check, release build, APK signature and 16 KiB alignment verified. Version name is 0.1, version code 3, and the signing certificate matches the local r2 preview. The screen and motion still need device verification. The APK is the compatibility UI preview; Harker firmware setup and boot are still pending.

### Rust preview r4: stable APK signing

r4 retains package ID `app.harmou.android`, version name `0.1`, and advances the Android version code from 3 to 4. The existing r3 private key was preserved and imported into a password-protected PKCS12 keystore. The release script pins its public SHA-256 certificate in `rust/android/signing-cert.sha256`, fails if signing material is missing or mismatched, and verifies the finished APK's certificate and alignment before publishing the build output.

Local build: point `HARMOU_SIGNING_KEY` to the existing PKCS12 keystore and `HARMOU_SIGNING_PASSWORD_FILE` to its private passphrase file, then run `bash rust/android/build-apk.sh` with the Android SDK and Rust tools configured. Keep both credential files outside the checkout with restricted permissions. Back up the PKCS12 keystore and passphrase separately under the repository owner's control. For this workspace they are in the private directory `/workspace/scratch/harmou-signing`. Do not generate a substitute key for the same package. Increase `versionCode` for each new distributable build.

GitHub Actions expects Actions secrets `HARMOU_SIGNING_KEY_B64` (base64 of that same PKCS12 file) and `HARMOU_SIGNING_PASSWORD`. Configure both using repository-admin access on a trusted machine that has the signing files. For example, pipe the base64-encoded PKCS12 file to `gh secret set HARMOU_SIGNING_KEY_B64 --repo RanPray/Harmou`, and use `gh secret set HARMOU_SIGNING_PASSWORD --repo RanPray/Harmou < /path/to/private/passphrase`. This integration received HTTP 403 when listing Actions secrets and requesting the repository encryption key, so CI signing is not yet provisioned. The job fails clearly rather than uploading a differently signed APK.

Verified local artifact: `build/rust-android/harmou-0.1-arm64-rust-preview-r4.apk`, SHA-256 `209f7f683c5b0470d29c16d981b8609253e3397b33248dff9459effad79a7577`. APK signature and 16 KiB alignment passed, r3/r4 certificate fingerprints match, and missing-key signing fails. An in-place update hasn't been tested on a device. APKs produced by the old ephemeral CI key may need a one-time uninstall before switching to this signer.

### GitHub delivery of preview r4

The signed r4 APK is delivered as the asset of GitHub prerelease `v0.1-preview-r4`. Direct uploads with the workspace integration were rejected at the GitHub uploads endpoint; the one-time publication workflow verifies the already signed APK against its recorded SHA-256 and attaches it using the repository workflow identity. It does not receive signing credentials. Check the workflow and the prerelease asset before sharing the link.
