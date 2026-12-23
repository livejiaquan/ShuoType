<div align="center">

<img src="docs/images/icon.png" width="128" alt="ShuoType icon">

# ShuoType

**Speak Mandarin the way you normally do. English terms stay English.**

Hold a hotkey, talk, release, and the text is pasted at the cursor.<br>
Open-source dictation for macOS, on-device or with your own cloud API keys.

[繁體中文](README.md) · **English** · [Changelog](CHANGELOG.md) · [Privacy](#privacy)

[![Download for macOS](https://img.shields.io/badge/Download-macOS%20%C2%B7%20Apple%20Silicon-4966e9?style=for-the-badge&logo=apple&logoColor=white)](https://github.com/livejiaquan/ShuoType/releases/latest)

[![Release](https://img.shields.io/github/v/release/livejiaquan/ShuoType?include_prereleases&style=flat-square)](https://github.com/livejiaquan/ShuoType/releases)
[![macOS 11+](https://img.shields.io/badge/macOS-11%2B-555?style=flat-square)](#install)
[![MIT License](https://img.shields.io/badge/license-MIT-555?style=flat-square)](LICENSE)
[![No analytics](https://img.shields.io/badge/analytics-none-555?style=flat-square)](#privacy)

<br>

<img src="docs/images/demo.webp" width="900" alt="ShuoType demo: ordering speech services in Settings, opening Add Cloud Service to read Deepgram's free tier and data use, then expanding a history entry whose data receipt shows the audio went to api.groq.com">

<sub>Demo footage: the real interface with sample data. The interface is in Traditional Chinese.</sub>

</div>

> [!NOTE]
> **Before you install:** this is the first public preview. The download is Apple Silicon only and **not notarized by Apple**. The interface is Traditional Chinese only, and recognition and output are fixed to Taiwanese Mandarin (Traditional script).

ShuoType is an open-source macOS dictation app built for Mandarin and mixed Chinese/English speech.

## How it works

1. **Hold** `fn` (🌐). A recording pill appears at the bottom of the screen.
2. **Speak**, mixing Mandarin and English terms as you normally would.
3. **Release**, and the text is pasted wherever your cursor is.

## Why ShuoType

<table>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/images/feature-services.webp" alt="The speech service list in Settings: Groq, Google Gemini, then on-device Whisper, used top to bottom">
      <h3>You choose the order</h3>
      On-device Whisper is always the last fallback. Add Groq, Deepgram, Gemini and others with your own keys; when one runs out of quota, is busy, or has a key problem, the next one takes the next sentence.
    </td>
    <td width="50%" valign="top">
      <img src="docs/images/feature-guide.webp" alt="The Add Cloud Service panel with Deepgram expanded: free tier, credit card, data use, Chinese support">
      <h3>Know what you are signing up for</h3>
      Free tiers, whether a credit card is needed, and whether audio may be used for training are listed for each service, with links to the official pages. A service gets your audio only after you add it and confirm.
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/images/feature-receipt.webp" alt="An expanded history entry: the original words, the cleaned-up text, and a data receipt listing api.groq.com and Gemini">
      <h3>A receipt for every entry</h3>
      What was sent, to which domain, and how long it took. With AI clean-up on, the original words are kept too, and <code>⌃⌘Z</code> swaps the pasted text back to them.
    </td>
    <td width="50%" valign="top">
      <img src="docs/images/feature-dictionary.webp" alt="The dictionary page adding the word Kubernetes, with FedAvg, non-IID and other saved terms behind it">
      <h3>Teach a term once</h3>
      Add names and jargon such as FedAvg, non-IID or Kubernetes so recognition gets them right, or set fixed replacements for words that keep coming out wrong.
    </td>
  </tr>
</table>

## Features

- **On-device or bring-your-own-key cloud.** Speech recognition runs on-device with Whisper, or through ElevenLabs, Google Gemini, Groq, Deepgram, OpenAI, or Mistral with your own API key.
- **Nothing leaves your Mac by default.** API keys live in the macOS Keychain.
- **Optional AI clean-up, translation and rewriting** (Google Gemini, or an OpenAI-compatible endpoint you configure). If clean-up fails, or would add numbers or drop a negation, the raw transcript is pasted instead.
- **Never lose a dictation.** If the text cannot be pasted, a card offers to copy it; `⌃⌘V` pastes the last result again.

## Install

1. Download the `.dmg` from [Releases](https://github.com/livejiaquan/ShuoType/releases) (Apple Silicon only) and drag ShuoType into Applications.
2. The app is ad-hoc signed and **not notarized by Apple**, so macOS blocks the first launch. Open **System Settings → Privacy & Security**, scroll down, and click **Open Anyway**.
3. ShuoType then walks you through granting Microphone (to record) and Accessibility (to catch the hotkey and paste) access.

On Intel Macs, build from source; the steps are in the [Chinese README](README.md#從原始碼建置).

## Privacy

There is no analytics and no account. Audio and screen text stay on your Mac unless you add a cloud service and confirm it. The only other network request is the update check against GitHub's release API. The full breakdown, including what each cloud service receives, is in the [Chinese README](README.md#隱私與資料去向).

## Limitations

- The interface is Traditional Chinese only; recognition and output are fixed to Taiwanese Mandarin (Traditional script).
- Tested on macOS 26 only, although the app declares macOS 11 as the minimum.
- The `fn` key works only on Apple keyboards. Pick another hotkey if you use a third-party keyboard.

## Feedback

- Bugs and suggestions: open an [issue](https://github.com/livejiaquan/ShuoType/issues). In the app, **? → 回報問題…** copies the version, system and diagnostic log for you to paste; it contains no dictated text, audio or keys.
- Security issues: report privately as described in [SECURITY.md](SECURITY.md), not in a public issue.
- Code contributions: see [CONTRIBUTING.md](CONTRIBUTING.md).

## Acknowledgments

ShuoType uses these open-source projects:

- [transcribe.cpp](https://github.com/handy-computer/transcribe.cpp) and ggml: the on-device speech engine that runs Whisper models.
- [Tauri](https://tauri.app/): the desktop app framework.
- [OpenCC](https://github.com/BYVoid/OpenCC) (via ferrous-opencc): conversion to Taiwanese Traditional Chinese wording.
- [Opus](https://opus-codec.org/): compresses audio before upload.
- [handy-keys](https://github.com/handy-computer/handy-keys): global hotkey listening.
- [Handy](https://github.com/cjpais/Handy): the build script for the Apple Intelligence bridge is adapted from its `build.rs`.
- [OpenTypeless](https://github.com/tover0314-w/opentypeless): the AI clean-up prompt rules are adapted from it.

The full list with license texts is in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md), and in the app under Settings → About.

## License

[MIT](LICENSE)
