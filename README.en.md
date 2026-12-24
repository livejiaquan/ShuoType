<div align="center">

<img src="docs/images/icon.png" width="128" alt="ShuoType icon">

# ShuoType

**Open-source dictation for macOS, built for Mandarin and mixed Chinese–English speech.**

Hold a hotkey, speak, and release. The text is pasted at the cursor.<br>
Speech recognition runs on your Mac, or through cloud services with your own API keys.

[繁體中文](README.md) · **English** · [Changelog](CHANGELOG.md) · [Privacy](#privacy)

[![Download for macOS](https://img.shields.io/badge/Download-macOS%20%C2%B7%20Apple%20Silicon-4966e9?style=for-the-badge&logo=apple&logoColor=white)](https://github.com/livejiaquan/ShuoType/releases)

[![Release](https://img.shields.io/github/v/release/livejiaquan/ShuoType?include_prereleases&style=flat-square)](https://github.com/livejiaquan/ShuoType/releases)
[![macOS 11+](https://img.shields.io/badge/macOS-11%2B-555?style=flat-square)](#install)
[![MIT License](https://img.shields.io/badge/license-MIT-555?style=flat-square)](LICENSE)
[![No analytics](https://img.shields.io/badge/analytics-none-555?style=flat-square)](#privacy)

<br>

<img src="docs/images/demo.webp" width="900" alt="ShuoType demo: reordering speech services in Settings, opening Add Cloud Service to view Deepgram's free tier and data use, then expanding a history entry whose data receipt shows the audio was sent to api.groq.com">

<sub>The demo shows the actual interface with sample data. The interface is in Traditional Chinese.</sub>

</div>

> [!NOTE]
> This is the first public preview. The download supports Apple Silicon only and is not notarized by Apple. The interface is available in Traditional Chinese only, and recognition and output are fixed to Taiwanese Mandarin in Traditional Chinese.

## How it works

1. Hold `fn` (🌐). A recording indicator appears at the bottom of the screen.
2. Speak. Mandarin and English terms can be mixed in the same sentence.
3. Release the key. The text is pasted into the app where your cursor is.

## Highlights

<table>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/images/feature-services.webp" alt="The speech service list in Settings: Groq, Google Gemini, then on-device Whisper, used top to bottom">
      <h3>Multiple speech services in a custom order</h3>
      On-device Whisper is always kept as the last fallback. Cloud services such as Groq, Deepgram, and Gemini can be added with your own keys and are used in the order you set. If a service runs out of quota, is busy, or has a key problem, the next sentence goes to the next service.
    </td>
    <td width="50%" valign="top">
      <img src="docs/images/feature-guide.webp" alt="The Add Cloud Service panel with Deepgram expanded: free tier, credit card, data use, Chinese support">
      <h3>Cost and data use shown before you add a service</h3>
      The Add Cloud Service panel lists each provider's free tier, whether a credit card is required, and whether audio may be used for training, with links to the official pages. A service receives your audio only after you add it and confirm.
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/images/feature-receipt.webp" alt="An expanded history entry: the original words, the cleaned-up text, and a data receipt listing api.groq.com and Gemini">
      <h3>A data receipt for each dictation</h3>
      The history records what was sent, to which domain, and how long it took. When AI cleanup is on, the original transcript is kept as well, and <code>⌃⌘Z</code> replaces the pasted text with it.
    </td>
    <td width="50%" valign="top">
      <img src="docs/images/feature-dictionary.webp" alt="The dictionary page adding the word Kubernetes, with FedAvg, non-IID, and other saved terms behind it">
      <h3>Personal dictionary</h3>
      Names and technical terms such as FedAvg, non-IID, or Kubernetes can be added so that recognition uses them as hints. Fixed replacements can be set for words that are often misrecognized.
    </td>
  </tr>
</table>

## Features

- **Speech recognition**: runs on-device with Whisper, or through ElevenLabs, Google Gemini, Groq, Deepgram, OpenAI, or Mistral with your own API key.
- **Local by default**: audio and text stay on your Mac unless you add a cloud service. API keys are stored in the macOS Keychain.
- **AI cleanup, translation, and rewriting** (optional): uses Google Gemini or an OpenAI-compatible endpoint that you configure. If cleanup fails, adds numbers that were not in the transcript, or drops a negation, the raw transcript is pasted instead.
- **Recovery when pasting fails**: if the text cannot be pasted, a card offers to copy it, and `⌃⌘V` pastes the last result again.

## Install

1. Download the `.dmg` and the matching `.sha256` file from [Releases](https://github.com/livejiaquan/ShuoType/releases) (Apple Silicon only). Checking the download in Terminal is recommended. Continue only if it prints `OK`:
   ```bash
   cd ~/Downloads && shasum -a 256 -c ShuoType_<version>_aarch64.dmg.sha256
   ```
   Then open the `.dmg` and drag ShuoType into Applications.
2. The app is not notarized by Apple, so macOS blocks the first launch. Open ShuoType once, and click **Done** when macOS says it cannot be opened. Then go to **System Settings → Privacy & Security**, scroll to the bottom, click **Open Anyway** next to ShuoType, and confirm with your login password. You only need to do this once.
3. On first launch, ShuoType asks for Microphone access (to record) and Accessibility access (to receive the hotkey and paste text).
4. Before you use the `fn` (🌐) key, go to **System Settings → Keyboard** and set **Press 🌐 key to** to **Do Nothing**. Otherwise, macOS opens the emoji picker or its own dictation when you press the key.
5. Later versions install from inside the app. When a new version is available, the home page shows a notice with an update button. You do not need to grant the permissions again.

For Intel Macs, build from source. The steps are in the [Chinese README](README.md#從原始碼建置).

## Privacy

ShuoType has no analytics and no accounts. Audio and screen text stay on your Mac unless you add a cloud service and confirm it. The only other network request is the update check against GitHub. An update is downloaded only when you click the update button, and it is installed only after its signature is verified. A full description, including what each cloud service receives, is in the [Chinese README](README.md#隱私與資料去向).

## Limitations

- The interface is available in Traditional Chinese only. Recognition and output are fixed to Taiwanese Mandarin in Traditional Chinese.
- ShuoType has been tested only on macOS 26, although the app declares macOS 11 as the minimum.
- The `fn` key often does not reach macOS on non-Apple keyboards. Choose another hotkey in that case.

## Feedback

- Report bugs and suggestions in [Issues](https://github.com/livejiaquan/ShuoType/issues). In the app, **? → 回報問題…** (Report an Issue) copies the version, system information, and diagnostic log so that you can paste them into the issue. The copied text does not include dictated text, audio, or API keys.
- Report security issues privately as described in [SECURITY.md](SECURITY.md), not in a public issue.
- For code contributions, see [CONTRIBUTING.md](CONTRIBUTING.md).

## Acknowledgments

ShuoType uses the following open-source projects:

- [transcribe.cpp](https://github.com/handy-computer/transcribe.cpp) and ggml: the on-device speech engine, used to run Whisper models.
- [Tauri](https://tauri.app/): the desktop application framework.
- [OpenCC](https://github.com/BYVoid/OpenCC) (via ferrous-opencc): converts output to Taiwanese Traditional Chinese wording.
- [Opus](https://opus-codec.org/): audio compression before upload.
- [handy-keys](https://github.com/handy-computer/handy-keys): global hotkey listening.
- [Handy](https://github.com/cjpais/Handy): the build script for the Apple Intelligence bridge is adapted from Handy's `build.rs`.
- [OpenTypeless](https://github.com/tover0314-w/opentypeless): the AI cleanup prompt rules are adapted from OpenTypeless.

The full list and license texts are in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md). They can also be viewed in the app under Settings → About → Open Source Licenses (**設定 → 關於 → 開源授權**).

## License

ShuoType is released under the [MIT License](LICENSE). Third-party licenses are listed in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
