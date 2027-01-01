# Harmou

Harmou 0.1 runs HarmonyOS in an Android app using the [Droidmony](https://github.com/NarYuki/Droidmony) runtime. The Android package is `app.harmou.android`. Harmou is an independent project and keeps the upstream notices and [AGPL-3.0 license](LICENSE).

The first trial targets Snapdragon ARM64 with Adreno, Android 12 or newer, Linux 4.19 or newer and at least 6 GB RAM. New installations require 30 GB free. The installer offers the Pura 70 Pro+ HarmonyOS 7.0.0.130 SP6 firmware separately; the APK contains no Huawei firmware.

Harmou follows the Android system language by default. Android 13+ can override it under App language. New screens are translated into English, Indonesian, Arabic, Japanese, Vietnamese, and Simplified and Traditional Chinese; inherited screens may use English fallback.

See [HANDOFF.md](HANDOFF.md) for build and device test status.

## Contributors

- **Codex (OpenAI)** — Harmou implementation, UI and build integration.
- **Droidmony contributors** — upstream runtime and Android integration. See [Droidmony](https://github.com/NarYuki/Droidmony).
