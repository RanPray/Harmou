# Harmou

Harmou 0.1 targets a Rust Android app with [Harker](rust/harker), a Rust user-space runtime that uses the Android host kernel. Native GPU drivers are allowed dependencies. The Android package is `app.harmou.android`. The current branch retains the [Droidmony](https://github.com/NarYuki/Droidmony) integration as a reference baseline under [AGPL-3.0](LICENSE). It has not yet been replaced by Harker.

The first trial targets Snapdragon ARM64 with Adreno, Android 12 or newer, Linux 4.19 or newer and at least 6 GB RAM. New installations require 30 GB free. The installer offers the Pura 70 Pro+ HarmonyOS 7.0.0.130 SP6 firmware separately; the APK contains no Huawei firmware.

Harmou follows the Android system language by default. Android 13+ can override it under App language. New screens are translated into English, Indonesian, Arabic, Japanese, Vietnamese, and Simplified and Traditional Chinese; inherited screens may use English fallback.

See [HANDOFF.md](HANDOFF.md) for build and device test status.

## Contributors

- **Codex (OpenAI)** — Harmou implementation, UI and build integration.
- **Droidmony contributors** — upstream runtime and Android integration. See [Droidmony](https://github.com/NarYuki/Droidmony).
