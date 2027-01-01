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

The Rust workspace contains device eligibility and ordered Android locale selection. Harker currently owns the Linux host version check. These are shared policy modules. They do not yet launch the Android UI, unpack firmware, or start HarmonyOS. The original APK workflow is a manually invoked reference build. It must not be treated as a Harker release.

Next integration: connect the Rust host checks and locales to a Rust Android activity; connect the approved firmware download/import and installation states; implement Harker process loading and host integration; then exercise display, touch, first boot, restart and errors on an Adreno phone. Only package a Rust APK for testing once it has an Android entry point. A firmware boot needs Harker integration and a real Snapdragon device.
