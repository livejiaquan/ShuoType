# Third-party notices

ShuoType's MIT license does not replace the licenses of its dependencies or separately downloaded models. This inventory was generated from local files and offline Cargo metadata. The native components, OpenCC dictionaries, and model weights below were additionally checked against their upstream repositories at the pinned commits / revisions in 2026-11 (links point to those fixed commits). As of that check no entry is marked **(unverified)**; residual gaps that upstream itself does not record (for example, which whisper.cpp or OpenCC revision code or dictionaries were taken from) are stated in the relevant section. The dependency tables include declared license expressions, not a conclusion that every dependency is compiled into every release.

## Bundled native components compiled into the app

### transcribe.cpp, whisper.cpp / ggml

`transcribe-cpp` 0.1.1 and `transcribe-cpp-sys` 0.1.1 declare MIT in their Cargo manifests. The speech engine is [transcribe.cpp](https://github.com/handy-computer/transcribe.cpp), a multi-model speech-to-text library on the ggml runtime (not a GitHub fork of whisper.cpp), and its vendored ggml. Both crates were packaged from transcribe.cpp commit [`d89ecb7`](https://github.com/handy-computer/transcribe.cpp/tree/d89ecb75062e8457681c563994675dc60e31db80) (per their `.cargo_vcs_info.json`). The following notices are copied from `transcribe-cpp-0.1.1/LICENSE` and `transcribe-cpp-sys-0.1.1/ggml/LICENSE` in the local Cargo registry; in 2026-11 they were confirmed byte-identical to upstream [`LICENSE` at `d89ecb7`](https://github.com/handy-computer/transcribe.cpp/blob/d89ecb75062e8457681c563994675dc60e31db80/LICENSE) and to [ggml `LICENSE` at `707321c`](https://github.com/ggml-org/ggml/blob/707321c4cf6d21cb4bc831aa8b687dbf01a521ce/LICENSE), the ggml snapshot recorded in transcribe.cpp's [`ggml/UPSTREAM`](https://github.com/handy-computer/transcribe.cpp/blob/d89ecb75062e8457681c563994675dc60e31db80/ggml/UPSTREAM). transcribe.cpp's [`THIRD-PARTY-LICENSES.md`](https://github.com/handy-computer/transcribe.cpp/blob/d89ecb75062e8457681c563994675dc60e31db80/THIRD-PARTY-LICENSES.md) at that commit lists only ggml and miniz as vendored components.

```text
MIT License

Copyright (c) 2026 The transcribe.cpp authors

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

```text
MIT License

Copyright (c) 2023-2026 The ggml authors

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

whisper.cpp / llama.cpp attribution: transcribe.cpp does not vendor whisper.cpp, but its source comments say the mel-spectrogram FFT algorithm was lifted from whisper.cpp (`src/transcribe-mel.cpp`) and that parts of its Unicode pre-tokenizer were ported / adapted from llama.cpp (`src/transcribe-unicode.cpp`). Upstream does not record which whisper.cpp revision was used. whisper.cpp has been MIT-licensed since its first LICENSE commit; its LICENSE was last changed in [`0e219eb`](https://github.com/ggml-org/whisper.cpp/blob/0e219ebf89382291f495cdc32f2c83575bf8d21f/LICENSE) (2026-02-02), before transcribe.cpp `d89ecb7` (2026-07-03), and that text — unchanged on whisper.cpp `master` as of 2026-11-05 — is byte-identical to the "Copyright (c) 2023-2026 The ggml authors" MIT notice reproduced above. (Earlier whisper.cpp LICENSE versions read "Copyright (c) 2023-2024 The ggml authors" from [`c7dc37f`](https://github.com/ggml-org/whisper.cpp/blob/c7dc37f97c9a09c544143a99446d5c8dd73d5469/LICENSE) and "Copyright (c) 2023 Georgi Gerganov" at [`7727a40`](https://github.com/ggml-org/whisper.cpp/blob/7727a40dc9d3888f3efc9297d3c64fb6ff408b9d/LICENSE).) The llama.cpp notice for the adapted code is the same MIT text, reproduced in the llama.cpp section below. Preserve any additional notices when refreshing the native sources.

The vendored miniz notice (`transcribe-cpp-sys-0.1.1/src/third_party/miniz/LICENSE`) is also retained:

```text
Copyright 2013-2014 RAD Game Tools and Valve Software
Copyright 2010-2014 Rich Geldreich and Tenacious Software LLC

All Rights Reserved.

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in
all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN
THE SOFTWARE.
```

### llama.cpp via llama-cpp-2

`llama-cpp-2` 0.1.150 and `llama-cpp-sys-2` 0.1.150 declare `MIT OR Apache-2.0` in their Cargo manifests. This is the bindings' license expression; llama.cpp itself uses MIT. The installed `llama-cpp-sys-2` contains native sources but omits the top-level llama.cpp LICENSE and the bindings' full license files, so the notices below were taken from upstream at the pinned commits (checked 2026-11):

- Both crates were packaged from [utilityai/llama-cpp-rs](https://github.com/utilityai/llama-cpp-rs) commit [`5459e4d`](https://github.com/utilityai/llama-cpp-rs/tree/5459e4dfe57bdb0de41bead8c7e8386ea7961368) (per their `.cargo_vcs_info.json`). At that commit the `llama-cpp-sys-2/llama.cpp` submodule points to [ggml-org/llama.cpp `9e3b928`](https://github.com/ggml-org/llama.cpp/tree/9e3b928fd8c9d14dbf15a8768b9fdd7e5c721d66) (2026-06-07), which also carries the vendored ggml (`llama.cpp/ggml`, no separate LICENSE in that tree).
- The llama.cpp notice below is the [`LICENSE` at `9e3b928`](https://github.com/ggml-org/llama.cpp/blob/9e3b928fd8c9d14dbf15a8768b9fdd7e5c721d66/LICENSE). That tree has no NOTICE file at its root.
- The bindings are dual-licensed: [`LICENSE-MIT`](https://github.com/utilityai/llama-cpp-rs/blob/5459e4dfe57bdb0de41bead8c7e8386ea7961368/LICENSE-MIT) (copyright holder "Dial AI", reproduced below) and [`LICENSE-APACHE`](https://github.com/utilityai/llama-cpp-rs/blob/5459e4dfe57bdb0de41bead8c7e8386ea7961368/LICENSE-APACHE) (the standard Apache-2.0 terms reproduced at the end of this file, with no appended copyright statement). The repository root at `5459e4d` has no NOTICE file.

llama.cpp `LICENSE` at `9e3b928`:

```text
MIT License

Copyright (c) 2023-2026 The ggml authors

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

llama-cpp-rs `LICENSE-MIT` at `5459e4d`:

```text
Copyright (c) Dial AI

Permission is hereby granted, free of charge, to any
person obtaining a copy of this software and associated
documentation files (the "Software"), to deal in the
Software without restriction, including without
limitation the rights to use, copy, modify, merge,
publish, distribute, sublicense, and/or sell copies of
the Software, and to permit persons to whom the Software
is furnished to do so, subject to the following
conditions:

The above copyright notice and this permission notice
shall be included in all copies or substantial portions
of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF
ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED
TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A
PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT
SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY
CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION
OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR
IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER
DEALINGS IN THE SOFTWARE.
```

The vendored cpp-httplib notice (`llama-cpp-sys-2-0.1.150/llama.cpp/vendor/cpp-httplib/LICENSE`) is retained here for source redistribution; its presence alone does not establish that this optional component is linked into ShuoType:

```text
The MIT License (MIT)

Copyright (c) 2017 yhirose

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

### libopus 1.6.1 via opus / opusic-sys

Cloud speech uploads are compressed to Ogg Opus. `opus` 0.4.0 (MIT/Apache-2.0) wraps `opusic-sys` 0.7.9 (BSD-3-Clause), whose default `bundled` feature compiles the vendored libopus 1.6.1 sources into the app, so no system library is required. The Ogg container is written with the pure-Rust `ogg` 0.9.2 crate (BSD-3-Clause). The following notice is copied from `opusic-sys-0.7.9/opus/COPYING` in the local Cargo registry (checked 2026-11-29).

```text
Copyright 2001-2023 Xiph.Org, Skype Limited, Octasic,
                    Jean-Marc Valin, Timothy B. Terriberry,
                    CSIRO, Gregory Maxwell, Mark Borgerding,
                    Erik de Castro Lopo, Mozilla, Amazon

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions
are met:

- Redistributions of source code must retain the above copyright
notice, this list of conditions and the following disclaimer.

- Redistributions in binary form must reproduce the above copyright
notice, this list of conditions and the following disclaimer in the
documentation and/or other materials provided with the distribution.

- Neither the name of Internet Society, IETF or IETF Trust, nor the
names of specific contributors, may be used to endorse or promote
products derived from this software without specific prior written
permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS
``AS IS'' AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT
LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR
A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT OWNER
OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL,
EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO,
PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR
PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF
LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING
NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF THIS
SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.

Opus is subject to the royalty-free patent licenses which are
specified at:

Xiph.Org Foundation:
https://datatracker.ietf.org/ipr/1524/

Microsoft Corporation:
https://datatracker.ietf.org/ipr/1914/

Broadcom Corporation:
https://datatracker.ietf.org/ipr/1526/
```

## OpenCC dictionaries via ferrous-opencc

`ferrous-opencc` 0.4.0 declares Apache-2.0 in its Cargo manifest. Attribution: [ferrous-opencc](https://github.com/apoint123/ferrous-opencc), by apoint123 (manifest author), implements [Open Chinese Convert (OpenCC)](https://github.com/BYVoid/OpenCC); its README identifies OpenCC as the source of dictionaries and configuration files. Dictionary headers (including `STCharacters.txt` and `TWVariants.txt`) explicitly say `License: Apache-2.0 (see LICENSE)` and identify `https://github.com/ByVoid/OpenCC` as their source.

The installed crate (packaged from ferrous-opencc commit [`bd557af`](https://github.com/apoint123/ferrous-opencc/tree/bd557afbf2fd07f0bc55371159d7006629dfd935), per its `.cargo_vcs_info.json`) contains dictionary assets but no LICENSE or NOTICE file; the ferrous-opencc repository root at that commit has none either. ferrous-opencc does not record which OpenCC revision its dictionaries were copied from. Upstream checks in 2026-11:

- [BYVoid/OpenCC](https://github.com/BYVoid/OpenCC) is Apache-2.0: its README's "License" section says "Apache License 2.0", and its [`LICENSE`](https://github.com/BYVoid/OpenCC/blob/fae2a0a911c30764e669a7d8b0591cd8e852934a/LICENSE) (checked at `master` commit `fae2a0a`, 2026-10-29; the file has not changed since `c56f6c7`, 2013-04-11) is the standard Apache-2.0 terms with no appended copyright statement.
- OpenCC has no NOTICE file: none at the repository root or in `data/` at `fae2a0a`, and the GitHub commit history has no commit touching `NOTICE` or `data/NOTICE`. Section 4(d) therefore adds no NOTICE text to carry.
- The dictionary files carry no copyright lines (none of the 16 dictionary files in `ferrous-opencc-0.4.0/assets/dictionaries/` contains "copyright"); their headers only state `License: Apache-2.0 (see LICENSE)` and the OpenCC source URL. OpenCC's [`AUTHORS`](https://github.com/BYVoid/OpenCC/blob/fae2a0a911c30764e669a7d8b0591cd8e852934a/AUTHORS) names Carbo Kuo (BYVoid) as author, followed by a list of contributors.

Apache-2.0 section 4 requires a copy of the license, prominent notices on modified files, and preservation of applicable copyright, patent, trademark, and attribution notices. If an upstream distribution includes a NOTICE file (OpenCC currently does not), section 4(d) requires a readable copy of its applicable attribution notices in the distributed NOTICE, source/documentation, or customary third-party notice display. This paragraph is an explanation, not a substitute for that upstream NOTICE. The full standard Apache-2.0 text is included below.

## handy-keys（修改後隨原始碼收錄）

`desktop/src-tauri/vendor/handy-keys/` 是 [handy-keys](https://github.com/handy-computer/handy-keys) 0.2.4（MIT）發布版的原始碼副本，由 `desktop/src-tauri/Cargo.toml` 的 `[patch.crates-io]` 取代 crates.io 上的同版本。發布版記錄的上游 commit 為 `6ebd7a468271a7bb5541e97b7dfa2002330ff685`（見該目錄 `.cargo_vcs_info.json`）。ShuoType 只修改 `src/platform/macos/listener.rs`：fn 鍵的按下／放開改由當下的 CGEventFlags 判斷（原版以「上次狀態取反」推算，漏收一次 fn 放開後，之後的按下與放開都會顛倒），並加上對應的單元測試；其餘檔案與發布版相同。原 LICENSE 保留在該目錄：

```text
MIT License

Copyright (c) 2026 handy-computer

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## AI 整理規則（改寫自 OpenTypeless）

`desktop/src-tauri/src/polish/intent.rs` 的 intent-v1 整理規則改寫自 OpenTypeless 的 `src-tauri/src/llm/prompt.rs`（BASE_PROMPT 與 THOUGHT_AWARE_RULES）。未引用選取文字編輯模式。

來源：https://github.com/tover0314-w/opentypeless （MIT），參考版本 `72914e8db005d1811f46f2dc50bfd91d1660ae01`。

MIT License

Copyright (c) 2025 OpenTypeless Contributors

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.

## Apple Intelligence 橋接的建置腳本（改寫自 Handy）

`desktop/src-tauri/build.rs` 的 `build_apple_intelligence_bridge()`（把 Swift 橋接檔編成靜態庫、SDK 沒有 FoundationModels 時改編 stub、以弱連結讓舊版 macOS 仍能啟動）改寫自 [Handy](https://github.com/cjpais/Handy)（MIT）`src-tauri/build.rs` 的同一段建置邏輯。當時參考的上游 commit 沒有記錄；下面的授權文字取自 Handy `main` 在 commit `da0efb5e43273ce8bd5901362079726b9843d62d`（2026-12-09）的 `LICENSE`。Swift 橋接檔（`desktop/src-tauri/swift/`）是 ShuoType 自己寫的。

```text
MIT License

Copyright (c) 2025 CJ Pais

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## Model weights available separately (not bundled)

The catalog below comes from `desktop/src-tauri/src/stt/registry.rs` and `desktop/src-tauri/src/llm.rs`. Model downloads require user action. Runtime code licenses do not determine weight licenses. Preview entries may be disabled in the current catalog.

| Catalog entries | Source / conversion repository | Weight license and conditions |
| --- | --- | --- |
| Whisper `large-v3-turbo`, `large-v3-turbo-q5_0`, `large-v3`, `large-v3-q5_0`, `medium`, `small` | [ggerganov/whisper.cpp](https://huggingface.co/ggerganov/whisper.cpp), revision `5359861c739e955e79d9a303bcbc70fb988958b1` | MIT. The model card at this revision ([README.md](https://huggingface.co/ggerganov/whisper.cpp/blob/5359861c739e955e79d9a303bcbc70fb988958b1/README.md)) declares `license: mit` and describes the files as OpenAI's Whisper models converted to ggml format; the repository has no LICENSE or NOTICE file. Original weights: [OpenAI Whisper LICENSE](https://github.com/openai/whisper/blob/6e3be77e1a105e59086e3e21ff5f609fd6fa89a5/LICENSE) (MIT, "Copyright (c) 2022 OpenAI", reproduced below; unchanged since 2022-09-21). Checked 2026-11. |
| `qwen3-4b-instruct-2507` (Q4_K_M) | [unsloth/Qwen3-4B-Instruct-2507-GGUF](https://huggingface.co/unsloth/Qwen3-4B-Instruct-2507-GGUF), revision `a06e946bb6b655725eafa393f4a9745d460374c9` | Apache-2.0. The model card at this revision ([README.md](https://huggingface.co/unsloth/Qwen3-4B-Instruct-2507-GGUF/blob/a06e946bb6b655725eafa393f4a9745d460374c9/README.md)) declares `license: apache-2.0`, `base_model: Qwen/Qwen3-4B-Instruct-2507`, and links the Qwen LICENSE; the repository has no LICENSE or NOTICE file of its own. Base model [Qwen/Qwen3-4B-Instruct-2507](https://huggingface.co/Qwen/Qwen3-4B-Instruct-2507) [LICENSE at `cdbee75`](https://huggingface.co/Qwen/Qwen3-4B-Instruct-2507/blob/cdbee75f17c01a7cc42f958dc650907174af0554/LICENSE): standard Apache-2.0 terms with the appendix notice "Copyright 2024 Alibaba Cloud"; no NOTICE file in that repository. Checked 2026-11. |
| `qwen3-asr-1.7b-q8_0` (preview, currently unavailable) | [handy-computer/Qwen3-ASR-1.7B-gguf](https://huggingface.co/handy-computer/Qwen3-ASR-1.7B-gguf), revision `92282af1610a2db19d66f2bef1e260f5deca782d` | Apache-2.0. The model card at this revision ([README.md](https://huggingface.co/handy-computer/Qwen3-ASR-1.7B-gguf/blob/92282af1610a2db19d66f2bef1e260f5deca782d/README.md)) declares `license: apache-2.0`, `base_model: Qwen/Qwen3-ASR-1.7B` (quantized), and its License section says the license is inherited from the base model; the repository has no LICENSE or NOTICE file. The base model card [Qwen/Qwen3-ASR-1.7B](https://huggingface.co/Qwen/Qwen3-ASR-1.7B) (checked at `7278e1e`) also declares `license: apache-2.0` and has no LICENSE or NOTICE file. Checked 2026-11. |
| `qwen3-asr-0.6b-q8_0` (preview, currently unavailable) | [handy-computer/Qwen3-ASR-0.6B-gguf](https://huggingface.co/handy-computer/Qwen3-ASR-0.6B-gguf), revision `e4e16599b900eb0cb36e524514756bb92eb092b7` | Apache-2.0. The model card at this revision ([README.md](https://huggingface.co/handy-computer/Qwen3-ASR-0.6B-gguf/blob/e4e16599b900eb0cb36e524514756bb92eb092b7/README.md)) declares `license: apache-2.0`, `base_model: Qwen/Qwen3-ASR-0.6B` (quantized), and its License section says the license is inherited from the base model; the repository has no LICENSE or NOTICE file. The base model card [Qwen/Qwen3-ASR-0.6B](https://huggingface.co/Qwen/Qwen3-ASR-0.6B) (checked at `5eb1441`) also declares `license: apache-2.0` and has no LICENSE or NOTICE file. Checked 2026-11. |

OpenAI Whisper's MIT notice (upstream LICENSE linked above):

```text
MIT License

Copyright (c) 2022 OpenAI

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## Apache License 2.0 — full standard text

Copied from the installed serde crate's `LICENSE-APACHE`; [canonical text](https://www.apache.org/licenses/LICENSE-2.0.txt). Generic application instructions at the end are part of the standard text.

```text
                              Apache License
                        Version 2.0, January 2004
                     http://www.apache.org/licenses/

TERMS AND CONDITIONS FOR USE, REPRODUCTION, AND DISTRIBUTION

1. Definitions.

   "License" shall mean the terms and conditions for use, reproduction,
   and distribution as defined by Sections 1 through 9 of this document.

   "Licensor" shall mean the copyright owner or entity authorized by
   the copyright owner that is granting the License.

   "Legal Entity" shall mean the union of the acting entity and all
   other entities that control, are controlled by, or are under common
   control with that entity. For the purposes of this definition,
   "control" means (i) the power, direct or indirect, to cause the
   direction or management of such entity, whether by contract or
   otherwise, or (ii) ownership of fifty percent (50%) or more of the
   outstanding shares, or (iii) beneficial ownership of such entity.

   "You" (or "Your") shall mean an individual or Legal Entity
   exercising permissions granted by this License.

   "Source" form shall mean the preferred form for making modifications,
   including but not limited to software source code, documentation
   source, and configuration files.

   "Object" form shall mean any form resulting from mechanical
   transformation or translation of a Source form, including but
   not limited to compiled object code, generated documentation,
   and conversions to other media types.

   "Work" shall mean the work of authorship, whether in Source or
   Object form, made available under the License, as indicated by a
   copyright notice that is included in or attached to the work
   (an example is provided in the Appendix below).

   "Derivative Works" shall mean any work, whether in Source or Object
   form, that is based on (or derived from) the Work and for which the
   editorial revisions, annotations, elaborations, or other modifications
   represent, as a whole, an original work of authorship. For the purposes
   of this License, Derivative Works shall not include works that remain
   separable from, or merely link (or bind by name) to the interfaces of,
   the Work and Derivative Works thereof.

   "Contribution" shall mean any work of authorship, including
   the original version of the Work and any modifications or additions
   to that Work or Derivative Works thereof, that is intentionally
   submitted to Licensor for inclusion in the Work by the copyright owner
   or by an individual or Legal Entity authorized to submit on behalf of
   the copyright owner. For the purposes of this definition, "submitted"
   means any form of electronic, verbal, or written communication sent
   to the Licensor or its representatives, including but not limited to
   communication on electronic mailing lists, source code control systems,
   and issue tracking systems that are managed by, or on behalf of, the
   Licensor for the purpose of discussing and improving the Work, but
   excluding communication that is conspicuously marked or otherwise
   designated in writing by the copyright owner as "Not a Contribution."

   "Contributor" shall mean Licensor and any individual or Legal Entity
   on behalf of whom a Contribution has been received by Licensor and
   subsequently incorporated within the Work.

2. Grant of Copyright License. Subject to the terms and conditions of
   this License, each Contributor hereby grants to You a perpetual,
   worldwide, non-exclusive, no-charge, royalty-free, irrevocable
   copyright license to reproduce, prepare Derivative Works of,
   publicly display, publicly perform, sublicense, and distribute the
   Work and such Derivative Works in Source or Object form.

3. Grant of Patent License. Subject to the terms and conditions of
   this License, each Contributor hereby grants to You a perpetual,
   worldwide, non-exclusive, no-charge, royalty-free, irrevocable
   (except as stated in this section) patent license to make, have made,
   use, offer to sell, sell, import, and otherwise transfer the Work,
   where such license applies only to those patent claims licensable
   by such Contributor that are necessarily infringed by their
   Contribution(s) alone or by combination of their Contribution(s)
   with the Work to which such Contribution(s) was submitted. If You
   institute patent litigation against any entity (including a
   cross-claim or counterclaim in a lawsuit) alleging that the Work
   or a Contribution incorporated within the Work constitutes direct
   or contributory patent infringement, then any patent licenses
   granted to You under this License for that Work shall terminate
   as of the date such litigation is filed.

4. Redistribution. You may reproduce and distribute copies of the
   Work or Derivative Works thereof in any medium, with or without
   modifications, and in Source or Object form, provided that You
   meet the following conditions:

   (a) You must give any other recipients of the Work or
       Derivative Works a copy of this License; and

   (b) You must cause any modified files to carry prominent notices
       stating that You changed the files; and

   (c) You must retain, in the Source form of any Derivative Works
       that You distribute, all copyright, patent, trademark, and
       attribution notices from the Source form of the Work,
       excluding those notices that do not pertain to any part of
       the Derivative Works; and

   (d) If the Work includes a "NOTICE" text file as part of its
       distribution, then any Derivative Works that You distribute must
       include a readable copy of the attribution notices contained
       within such NOTICE file, excluding those notices that do not
       pertain to any part of the Derivative Works, in at least one
       of the following places: within a NOTICE text file distributed
       as part of the Derivative Works; within the Source form or
       documentation, if provided along with the Derivative Works; or,
       within a display generated by the Derivative Works, if and
       wherever such third-party notices normally appear. The contents
       of the NOTICE file are for informational purposes only and
       do not modify the License. You may add Your own attribution
       notices within Derivative Works that You distribute, alongside
       or as an addendum to the NOTICE text from the Work, provided
       that such additional attribution notices cannot be construed
       as modifying the License.

   You may add Your own copyright statement to Your modifications and
   may provide additional or different license terms and conditions
   for use, reproduction, or distribution of Your modifications, or
   for any such Derivative Works as a whole, provided Your use,
   reproduction, and distribution of the Work otherwise complies with
   the conditions stated in this License.

5. Submission of Contributions. Unless You explicitly state otherwise,
   any Contribution intentionally submitted for inclusion in the Work
   by You to the Licensor shall be under the terms and conditions of
   this License, without any additional terms or conditions.
   Notwithstanding the above, nothing herein shall supersede or modify
   the terms of any separate license agreement you may have executed
   with Licensor regarding such Contributions.

6. Trademarks. This License does not grant permission to use the trade
   names, trademarks, service marks, or product names of the Licensor,
   except as required for reasonable and customary use in describing the
   origin of the Work and reproducing the content of the NOTICE file.

7. Disclaimer of Warranty. Unless required by applicable law or
   agreed to in writing, Licensor provides the Work (and each
   Contributor provides its Contributions) on an "AS IS" BASIS,
   WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or
   implied, including, without limitation, any warranties or conditions
   of TITLE, NON-INFRINGEMENT, MERCHANTABILITY, or FITNESS FOR A
   PARTICULAR PURPOSE. You are solely responsible for determining the
   appropriateness of using or redistributing the Work and assume any
   risks associated with Your exercise of permissions under this License.

8. Limitation of Liability. In no event and under no legal theory,
   whether in tort (including negligence), contract, or otherwise,
   unless required by applicable law (such as deliberate and grossly
   negligent acts) or agreed to in writing, shall any Contributor be
   liable to You for damages, including any direct, indirect, special,
   incidental, or consequential damages of any character arising as a
   result of this License or out of the use or inability to use the
   Work (including but not limited to damages for loss of goodwill,
   work stoppage, computer failure or malfunction, or any and all
   other commercial damages or losses), even if such Contributor
   has been advised of the possibility of such damages.

9. Accepting Warranty or Additional Liability. While redistributing
   the Work or Derivative Works thereof, You may choose to offer,
   and charge a fee for, acceptance of support, warranty, indemnity,
   or other liability obligations and/or rights consistent with this
   License. However, in accepting such obligations, You may act only
   on Your own behalf and on Your sole responsibility, not on behalf
   of any other Contributor, and only if You agree to indemnify,
   defend, and hold each Contributor harmless for any liability
   incurred by, or claims asserted against, such Contributor by reason
   of your accepting any such warranty or additional liability.

END OF TERMS AND CONDITIONS
```

## Appendix A: Rust dependency licenses

Generated with `cargo metadata --offline --format-version 1` in `desktop/src-tauri`, including all resolved transitive, build, development, and target-specific dependencies returned by that command. ShuoType itself is excluded. This is not a list of only the libraries shipped in a macOS binary. No download or build was performed. Identical license expressions are grouped; groups and crate/version rows are sorted lexicographically. Expressions are reproduced without normalizing their spelling.

### (Apache-2.0 OR MIT) AND BSD-3-Clause

| Crate | Version | License |
| --- | --- | --- |
| encoding_rs | 0.8.35 | (Apache-2.0 OR MIT) AND BSD-3-Clause |

### (MIT OR Apache-2.0) AND Unicode-3.0

| Crate | Version | License |
| --- | --- | --- |
| unicode-ident | 1.0.24 | (MIT OR Apache-2.0) AND Unicode-3.0 |

### 0BSD OR MIT OR Apache-2.0

| Crate | Version | License |
| --- | --- | --- |
| adler2 | 2.0.1 | 0BSD OR MIT OR Apache-2.0 |

### Apache-2.0

| Crate | Version | License |
| --- | --- | --- |
| clang-sys | 1.8.1 | Apache-2.0 |
| cpal | 0.16.0 | Apache-2.0 |
| ferrous-opencc | 0.4.0 | Apache-2.0 |
| ferrous-opencc-compiler | 0.4.0 | Apache-2.0 |
| gethostname | 1.1.0 | Apache-2.0 |
| hound | 3.5.1 | Apache-2.0 |
| sync_wrapper | 1.0.2 | Apache-2.0 |
| tao | 0.35.3 | Apache-2.0 |

### Apache-2.0 / MIT

| Crate | Version | License |
| --- | --- | --- |
| fnv | 1.0.7 | Apache-2.0 / MIT |

### Apache-2.0 AND ISC

| Crate | Version | License |
| --- | --- | --- |
| ring | 0.17.14 | Apache-2.0 AND ISC |

### Apache-2.0 AND MIT

| Crate | Version | License |
| --- | --- | --- |
| dpi | 0.1.2 | Apache-2.0 AND MIT |

### Apache-2.0 OR ISC OR MIT

| Crate | Version | License |
| --- | --- | --- |
| hyper-rustls | 0.27.10 | Apache-2.0 OR ISC OR MIT |
| rustls | 0.23.49 | Apache-2.0 OR ISC OR MIT |
| rustls-native-certs | 0.8.4 | Apache-2.0 OR ISC OR MIT |

### Apache-2.0 OR MIT

| Crate | Version | License |
| --- | --- | --- |
| async-channel | 2.5.0 | Apache-2.0 OR MIT |
| async-executor | 1.14.0 | Apache-2.0 OR MIT |
| async-io | 2.6.0 | Apache-2.0 OR MIT |
| async-lock | 3.4.2 | Apache-2.0 OR MIT |
| async-process | 2.5.0 | Apache-2.0 OR MIT |
| async-signal | 0.2.14 | Apache-2.0 OR MIT |
| async-task | 4.7.1 | Apache-2.0 OR MIT |
| atomic-waker | 1.1.2 | Apache-2.0 OR MIT |
| autocfg | 1.5.1 | Apache-2.0 OR MIT |
| bit-set | 0.8.0 | Apache-2.0 OR MIT |
| bit-vec | 0.8.0 | Apache-2.0 OR MIT |
| blocking | 1.6.2 | Apache-2.0 OR MIT |
| cargo_toml | 0.22.3 | Apache-2.0 OR MIT |
| concurrent-queue | 2.5.0 | Apache-2.0 OR MIT |
| ctor | 0.8.0 | Apache-2.0 OR MIT |
| ctor-proc-macro | 0.0.7 | Apache-2.0 OR MIT |
| dtor | 0.3.0 | Apache-2.0 OR MIT |
| dtor-proc-macro | 0.0.6 | Apache-2.0 OR MIT |
| equivalent | 1.0.2 | Apache-2.0 OR MIT |
| event-listener | 5.4.1 | Apache-2.0 OR MIT |
| event-listener-strategy | 0.5.4 | Apache-2.0 OR MIT |
| fastrand | 2.4.1 | Apache-2.0 OR MIT |
| futures-lite | 2.6.1 | Apache-2.0 OR MIT |
| idna_adapter | 1.2.2 | Apache-2.0 OR MIT |
| indexmap | 1.9.3 | Apache-2.0 OR MIT |
| indexmap | 2.14.0 | Apache-2.0 OR MIT |
| libappindicator | 0.9.0 | Apache-2.0 OR MIT |
| libappindicator-sys | 0.9.0 | Apache-2.0 OR MIT |
| muda | 0.19.3 | Apache-2.0 OR MIT |
| parking | 2.2.1 | Apache-2.0 OR MIT |
| pin-project-lite | 0.2.17 | Apache-2.0 OR MIT |
| polling | 3.11.0 | Apache-2.0 OR MIT |
| rustc-hash | 2.1.3 | Apache-2.0 OR MIT |
| simd_cesu8 | 1.2.0 | Apache-2.0 OR MIT |
| tauri | 2.11.5 | Apache-2.0 OR MIT |
| tauri-build | 2.6.3 | Apache-2.0 OR MIT |
| tauri-codegen | 2.6.3 | Apache-2.0 OR MIT |
| tauri-macros | 2.6.3 | Apache-2.0 OR MIT |
| tauri-plugin | 2.6.3 | Apache-2.0 OR MIT |
| tauri-plugin-autostart | 2.5.1 | Apache-2.0 OR MIT |
| tauri-plugin-opener | 2.5.4 | Apache-2.0 OR MIT |
| tauri-plugin-single-instance | 2.4.2 | Apache-2.0 OR MIT |
| tauri-runtime | 2.11.3 | Apache-2.0 OR MIT |
| tauri-runtime-wry | 2.11.4 | Apache-2.0 OR MIT |
| tauri-utils | 2.9.3 | Apache-2.0 OR MIT |
| utf8_iter | 1.0.4 | Apache-2.0 OR MIT |
| uuid | 1.23.4 | Apache-2.0 OR MIT |
| window-vibrancy | 0.6.0 | Apache-2.0 OR MIT |
| wry | 0.55.1 | Apache-2.0 OR MIT |
| zeroize | 1.9.0 | Apache-2.0 OR MIT |

### Apache-2.0 WITH LLVM-exception

| Crate | Version | License |
| --- | --- | --- |
| target-lexicon | 0.12.16 | Apache-2.0 WITH LLVM-exception |

### Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT

| Crate | Version | License |
| --- | --- | --- |
| linux-raw-sys | 0.12.1 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT |
| rustix | 1.1.4 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT |
| wasi | 0.11.1+wasi-snapshot-preview1 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT |
| wasip2 | 1.0.4+wasi-0.2.12 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT |
| wit-bindgen | 0.57.1 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT |

### Apache-2.0/MIT

| Crate | Version | License |
| --- | --- | --- |
| alsa | 0.9.1 | Apache-2.0/MIT |
| cesu8 | 1.1.0 | Apache-2.0/MIT |
| cexpr | 0.6.0 | Apache-2.0/MIT |
| dbus | 0.9.12 | Apache-2.0/MIT |
| libdbus-sys | 0.2.7 | Apache-2.0/MIT |

### BSD-2-Clause OR MIT OR Apache-2.0

| Crate | Version | License |
| --- | --- | --- |
| mach2 | 0.4.3 | BSD-2-Clause OR MIT OR Apache-2.0 |

### BSD-3-Clause

| Crate | Version | License |
| --- | --- | --- |
| alloc-no-stdlib | 2.0.4 | BSD-3-Clause |
| alloc-stdlib | 0.2.4 | BSD-3-Clause |
| bindgen | 0.72.1 | BSD-3-Clause |
| ogg | 0.9.2 | BSD-3-Clause |
| opusic-sys | 0.7.9 | BSD-3-Clause |
| subtle | 2.6.1 | BSD-3-Clause |

### BSD-3-Clause AND MIT

| Crate | Version | License |
| --- | --- | --- |
| brotli | 8.0.4 | BSD-3-Clause AND MIT |

### BSD-3-Clause OR MIT OR Apache-2.0

| Crate | Version | License |
| --- | --- | --- |
| num_enum | 0.7.6 | BSD-3-Clause OR MIT OR Apache-2.0 |
| num_enum_derive | 0.7.6 | BSD-3-Clause OR MIT OR Apache-2.0 |

### BSD-3-Clause/MIT

| Crate | Version | License |
| --- | --- | --- |
| brotli-decompressor | 5.0.3 | BSD-3-Clause/MIT |

### BSL-1.0

| Crate | Version | License |
| --- | --- | --- |
| clipboard-win | 5.4.1 | BSL-1.0 |
| error-code | 3.3.2 | BSL-1.0 |

### CC0-1.0 OR MIT-0 OR Apache-2.0

| Crate | Version | License |
| --- | --- | --- |
| dunce | 1.0.5 | CC0-1.0 OR MIT-0 OR Apache-2.0 |

### CDLA-Permissive-2.0

| Crate | Version | License |
| --- | --- | --- |
| webpki-root-certs | 1.0.12 | CDLA-Permissive-2.0 |
| webpki-roots | 0.26.11 | CDLA-Permissive-2.0 |
| webpki-roots | 1.0.12 | CDLA-Permissive-2.0 |

### ISC

| Crate | Version | License |
| --- | --- | --- |
| inotify | 0.8.3 | ISC |
| inotify-sys | 0.1.7 | ISC |
| libloading | 0.7.4 | ISC |
| libloading | 0.8.9 | ISC |
| rustls-webpki | 0.103.17 | ISC |
| untrusted | 0.9.0 | ISC |

### ISC AND (Apache-2.0 OR ISC)

| Crate | Version | License |
| --- | --- | --- |
| aws-lc-rs | 1.18.1 | ISC AND (Apache-2.0 OR ISC) |

### ISC AND (Apache-2.0 OR ISC) AND Apache-2.0 AND MIT AND BSD-3-Clause AND (Apache-2.0 OR ISC OR MIT) AND (Apache-2.0 OR ISC OR MIT-0)

| Crate | Version | License |
| --- | --- | --- |
| aws-lc-sys | 0.45.0 | ISC AND (Apache-2.0 OR ISC) AND Apache-2.0 AND MIT AND BSD-3-Clause AND (Apache-2.0 OR ISC OR MIT) AND (Apache-2.0 OR ISC OR MIT-0) |

### MIT

| Crate | Version | License |
| --- | --- | --- |
| alsa-sys | 0.3.1 | MIT |
| atk | 0.18.2 | MIT |
| atk-sys | 0.18.2 | MIT |
| auto-launch | 0.5.0 | MIT |
| block | 0.1.6 | MIT |
| block2 | 0.6.2 | MIT |
| bytecheck | 0.8.2 | MIT |
| bytecheck_derive | 0.8.2 | MIT |
| bytes | 1.12.0 | MIT |
| cairo-rs | 0.18.5 | MIT |
| cairo-sys-rs | 0.18.2 | MIT |
| cargo_metadata | 0.19.2 | MIT |
| cfb | 0.7.3 | MIT |
| cfg_aliases | 0.2.1 | MIT |
| combine | 4.6.7 | MIT |
| darling | 0.23.0 | MIT |
| darling_core | 0.23.0 | MIT |
| darling_macro | 0.23.0 | MIT |
| derive_more | 2.1.1 | MIT |
| derive_more-impl | 2.1.1 | MIT |
| dlopen2 | 0.8.2 | MIT |
| dlopen2_derive | 0.4.3 | MIT |
| dom_query | 0.27.0 | MIT |
| embed-resource | 3.0.11 | MIT |
| endi | 1.1.1 | MIT |
| enigo | 0.6.1 | MIT |
| fs_extra | 1.3.0 | MIT |
| gdk | 0.18.2 | MIT |
| gdk-pixbuf | 0.18.5 | MIT |
| gdk-pixbuf-sys | 0.18.0 | MIT |
| gdk-sys | 0.18.2 | MIT |
| gdkwayland-sys | 0.18.2 | MIT |
| gdkx11 | 0.18.2 | MIT |
| gdkx11-sys | 0.18.2 | MIT |
| generic-array | 0.14.7 | MIT |
| gio | 0.18.4 | MIT |
| gio-sys | 0.18.1 | MIT |
| glib | 0.18.5 | MIT |
| glib-macros | 0.18.5 | MIT |
| glib-sys | 0.18.1 | MIT |
| gobject-sys | 0.18.0 | MIT |
| gtk | 0.18.2 | MIT |
| gtk-sys | 0.18.2 | MIT |
| gtk3-macros | 0.18.2 | MIT |
| handy-keys | 0.2.4 | MIT |
| http-body | 1.0.1 | MIT |
| http-body-util | 0.1.3 | MIT |
| hyper | 1.10.1 | MIT |
| hyper-util | 0.1.20 | MIT |
| ico | 0.5.0 | MIT |
| infer | 0.19.0 | MIT |
| is-docker | 0.2.0 | MIT |
| is-wsl | 0.4.0 | MIT |
| javascriptcore-rs | 1.1.2 | MIT |
| javascriptcore-rs-sys | 1.1.1 | MIT |
| libredox | 0.1.18 | MIT |
| malloc_buf | 0.0.6 | MIT |
| memoffset | 0.9.1 | MIT |
| mime_guess | 2.0.5 | MIT |
| mio | 1.2.1 | MIT |
| munge | 0.4.7 | MIT |
| munge_macro | 0.4.7 | MIT |
| new_debug_unreachable | 1.0.6 | MIT |
| nix | 0.31.3 | MIT |
| nom | 7.1.3 | MIT |
| nom | 8.0.0 | MIT |
| nu-ansi-term | 0.50.3 | MIT |
| objc | 0.2.7 | MIT |
| objc2 | 0.6.4 | MIT |
| objc2-encode | 4.1.0 | MIT |
| objc2-foundation | 0.3.2 | MIT |
| open | 5.3.6 | MIT |
| pango | 0.18.3 | MIT |
| pango-sys | 0.18.0 | MIT |
| phf | 0.13.1 | MIT |
| phf_codegen | 0.13.1 | MIT |
| phf_generator | 0.13.1 | MIT |
| phf_macros | 0.13.1 | MIT |
| phf_shared | 0.13.1 | MIT |
| plist | 1.10.0 | MIT |
| precomputed-hash | 0.1.1 | MIT |
| ptr_meta | 0.3.1 | MIT |
| ptr_meta_derive | 0.3.1 | MIT |
| quick-xml | 0.41.0 | MIT |
| rancor | 0.1.2 | MIT |
| rdev | 0.5.3 | MIT |
| realfft | 3.5.0 | MIT |
| redox_syscall | 0.5.18 | MIT |
| redox_users | 0.4.6 | MIT |
| redox_users | 0.5.2 | MIT |
| rend | 0.5.4 | MIT |
| rkyv | 0.8.17 | MIT |
| rkyv_derive | 0.8.17 | MIT |
| rubato | 0.16.2 | MIT |
| schannel | 0.1.29 | MIT |
| schemars | 0.8.22 | MIT |
| schemars | 0.9.0 | MIT |
| schemars | 1.2.1 | MIT |
| schemars_derive | 0.8.22 | MIT |
| sharded-slab | 0.1.7 | MIT |
| simd-adler32 | 0.3.9 | MIT |
| slab | 0.4.12 | MIT |
| soup3 | 0.5.0 | MIT |
| soup3-sys | 0.5.0 | MIT |
| strsim | 0.11.1 | MIT |
| synstructure | 0.13.2 | MIT |
| tauri-winres | 0.3.6 | MIT |
| tokio | 1.52.3 | MIT |
| tokio-macros | 2.7.2 | MIT |
| tokio-util | 0.7.18 | MIT |
| tower | 0.5.3 | MIT |
| tower-http | 0.6.11 | MIT |
| tower-layer | 0.3.3 | MIT |
| tower-service | 0.3.3 | MIT |
| tracing | 0.1.44 | MIT |
| tracing-attributes | 0.1.31 | MIT |
| tracing-core | 0.1.36 | MIT |
| tracing-log | 0.2.0 | MIT |
| tracing-subscriber | 0.3.23 | MIT |
| transcribe-cpp | 0.1.1 | MIT |
| transcribe-cpp-sys | 0.1.1 | MIT |
| try-lock | 0.2.5 | MIT |
| uds_windows | 1.2.1 | MIT |
| urlpattern | 0.3.0 | MIT |
| valuable | 0.1.1 | MIT |
| version-compare | 0.2.1 | MIT |
| vswhom | 0.1.0 | MIT |
| vswhom-sys | 0.1.3 | MIT |
| want | 0.3.1 | MIT |
| webkit2gtk | 2.0.2 | MIT |
| webkit2gtk-sys | 2.0.2 | MIT |
| webview2-com | 0.38.2 | MIT |
| webview2-com-macros | 0.8.1 | MIT |
| webview2-com-sys | 0.38.2 | MIT |
| winnow | 0.5.40 | MIT |
| winnow | 0.7.15 | MIT |
| winnow | 1.0.3 | MIT |
| winreg | 0.10.1 | MIT |
| winreg | 0.55.0 | MIT |
| x11 | 2.21.0 | MIT |
| x11-dl | 2.21.0 | MIT |
| xkbcommon | 0.9.0 | MIT |
| zbus | 5.16.0 | MIT |
| zbus_macros | 5.16.0 | MIT |
| zbus_names | 4.3.2 | MIT |
| zmij | 1.0.21 | MIT |
| zvariant | 5.12.0 | MIT |
| zvariant_derive | 5.12.0 | MIT |
| zvariant_utils | 3.4.0 | MIT |

### MIT / Apache-2.0

| Crate | Version | License |
| --- | --- | --- |
| cocoa | 0.22.0 | MIT / Apache-2.0 |
| core-foundation | 0.7.0 | MIT / Apache-2.0 |
| core-foundation-sys | 0.7.0 | MIT / Apache-2.0 |
| core-graphics | 0.19.2 | MIT / Apache-2.0 |
| core-graphics | 0.21.0 | MIT / Apache-2.0 |

### MIT OR Apache-2.0

| Crate | Version | License |
| --- | --- | --- |
| anyhow | 1.0.103 | MIT OR Apache-2.0 |
| arboard | 3.6.1 | MIT OR Apache-2.0 |
| async-broadcast | 0.7.2 | MIT OR Apache-2.0 |
| async-recursion | 1.1.1 | MIT OR Apache-2.0 |
| async-trait | 0.1.89 | MIT OR Apache-2.0 |
| base64 | 0.21.7 | MIT OR Apache-2.0 |
| base64 | 0.22.1 | MIT OR Apache-2.0 |
| bitflags | 2.13.0 | MIT OR Apache-2.0 |
| block-buffer | 0.10.4 | MIT OR Apache-2.0 |
| bumpalo | 3.20.3 | MIT OR Apache-2.0 |
| camino | 1.2.4 | MIT OR Apache-2.0 |
| cargo-platform | 0.1.9 | MIT OR Apache-2.0 |
| cc | 1.2.65 | MIT OR Apache-2.0 |
| cfg-expr | 0.15.8 | MIT OR Apache-2.0 |
| cfg-if | 1.0.4 | MIT OR Apache-2.0 |
| chacha20 | 0.10.2 | MIT OR Apache-2.0 |
| chrono | 0.4.45 | MIT OR Apache-2.0 |
| cmake | 0.1.58 | MIT OR Apache-2.0 |
| cookie | 0.18.4 | MIT OR Apache-2.0 |
| core-foundation | 0.10.1 | MIT OR Apache-2.0 |
| core-foundation | 0.9.4 | MIT OR Apache-2.0 |
| core-foundation-sys | 0.8.7 | MIT OR Apache-2.0 |
| core-graphics | 0.25.0 | MIT OR Apache-2.0 |
| core-graphics-types | 0.2.0 | MIT OR Apache-2.0 |
| cpufeatures | 0.2.17 | MIT OR Apache-2.0 |
| cpufeatures | 0.3.0 | MIT OR Apache-2.0 |
| crc32fast | 1.5.0 | MIT OR Apache-2.0 |
| crossbeam-channel | 0.5.15 | MIT OR Apache-2.0 |
| crossbeam-utils | 0.8.21 | MIT OR Apache-2.0 |
| crypto-common | 0.1.7 | MIT OR Apache-2.0 |
| dasp_sample | 0.11.0 | MIT OR Apache-2.0 |
| deranged | 0.5.8 | MIT OR Apache-2.0 |
| digest | 0.10.7 | MIT OR Apache-2.0 |
| dirs | 4.0.0 | MIT OR Apache-2.0 |
| dirs | 6.0.0 | MIT OR Apache-2.0 |
| dirs-sys | 0.3.7 | MIT OR Apache-2.0 |
| dirs-sys | 0.5.0 | MIT OR Apache-2.0 |
| displaydoc | 0.2.6 | MIT OR Apache-2.0 |
| dtoa | 1.0.11 | MIT OR Apache-2.0 |
| dyn-clone | 1.0.20 | MIT OR Apache-2.0 |
| either | 1.16.0 | MIT OR Apache-2.0 |
| embed_plist | 1.2.2 | MIT OR Apache-2.0 |
| enumflags2 | 0.7.12 | MIT OR Apache-2.0 |
| enumflags2_derive | 0.7.12 | MIT OR Apache-2.0 |
| erased-serde | 0.4.10 | MIT OR Apache-2.0 |
| errno | 0.3.14 | MIT OR Apache-2.0 |
| fdeflate | 0.3.7 | MIT OR Apache-2.0 |
| field-offset | 0.3.6 | MIT OR Apache-2.0 |
| find-msvc-tools | 0.1.9 | MIT OR Apache-2.0 |
| find_cuda_helper | 0.2.0 | MIT OR Apache-2.0 |
| flate2 | 1.1.9 | MIT OR Apache-2.0 |
| form_urlencoded | 1.2.3 | MIT OR Apache-2.0 |
| futures-channel | 0.3.32 | MIT OR Apache-2.0 |
| futures-core | 0.3.32 | MIT OR Apache-2.0 |
| futures-executor | 0.3.32 | MIT OR Apache-2.0 |
| futures-io | 0.3.32 | MIT OR Apache-2.0 |
| futures-macro | 0.3.32 | MIT OR Apache-2.0 |
| futures-sink | 0.3.32 | MIT OR Apache-2.0 |
| futures-task | 0.3.32 | MIT OR Apache-2.0 |
| futures-util | 0.3.32 | MIT OR Apache-2.0 |
| getrandom | 0.2.17 | MIT OR Apache-2.0 |
| getrandom | 0.3.4 | MIT OR Apache-2.0 |
| getrandom | 0.4.3 | MIT OR Apache-2.0 |
| glob | 0.3.3 | MIT OR Apache-2.0 |
| hashbrown | 0.12.3 | MIT OR Apache-2.0 |
| hashbrown | 0.17.1 | MIT OR Apache-2.0 |
| heck | 0.4.1 | MIT OR Apache-2.0 |
| heck | 0.5.0 | MIT OR Apache-2.0 |
| hermit-abi | 0.5.2 | MIT OR Apache-2.0 |
| hex | 0.4.3 | MIT OR Apache-2.0 |
| html5ever | 0.38.0 | MIT OR Apache-2.0 |
| http | 1.4.2 | MIT OR Apache-2.0 |
| httparse | 1.10.1 | MIT OR Apache-2.0 |
| iana-time-zone | 0.1.65 | MIT OR Apache-2.0 |
| iana-time-zone-haiku | 0.1.2 | MIT OR Apache-2.0 |
| idna | 1.1.0 | MIT OR Apache-2.0 |
| ipnet | 2.12.0 | MIT OR Apache-2.0 |
| itertools | 0.13.0 | MIT OR Apache-2.0 |
| itoa | 1.0.18 | MIT OR Apache-2.0 |
| jni | 0.22.4 | MIT OR Apache-2.0 |
| jni-macros | 0.22.4 | MIT OR Apache-2.0 |
| jni-sys | 0.3.1 | MIT OR Apache-2.0 |
| jni-sys | 0.4.1 | MIT OR Apache-2.0 |
| jni-sys-macros | 0.4.1 | MIT OR Apache-2.0 |
| jobserver | 0.1.34 | MIT OR Apache-2.0 |
| js-sys | 0.3.103 | MIT OR Apache-2.0 |
| jsonptr | 0.6.3 | MIT OR Apache-2.0 |
| keyboard-types | 0.7.0 | MIT OR Apache-2.0 |
| lazy_static | 1.5.0 | MIT OR Apache-2.0 |
| libc | 0.2.186 | MIT OR Apache-2.0 |
| llama-cpp-2 | 0.1.150 | MIT OR Apache-2.0 |
| llama-cpp-sys-2 | 0.1.150 | MIT OR Apache-2.0 |
| lock_api | 0.4.14 | MIT OR Apache-2.0 |
| log | 0.4.33 | MIT OR Apache-2.0 |
| macos-accessibility-client | 0.0.1 | MIT OR Apache-2.0 |
| markup5ever | 0.38.0 | MIT OR Apache-2.0 |
| memmap2 | 0.9.11 | MIT OR Apache-2.0 |
| mime | 0.3.17 | MIT OR Apache-2.0 |
| ndk | 0.9.0 | MIT OR Apache-2.0 |
| ndk-context | 0.1.1 | MIT OR Apache-2.0 |
| ndk-sys | 0.6.0+11769913 | MIT OR Apache-2.0 |
| num-complex | 0.4.6 | MIT OR Apache-2.0 |
| num-conv | 0.2.2 | MIT OR Apache-2.0 |
| num-derive | 0.4.2 | MIT OR Apache-2.0 |
| num-integer | 0.1.46 | MIT OR Apache-2.0 |
| num-traits | 0.2.19 | MIT OR Apache-2.0 |
| once_cell | 1.21.4 | MIT OR Apache-2.0 |
| openssl-probe | 0.2.1 | MIT OR Apache-2.0 |
| ordered-stream | 0.2.0 | MIT OR Apache-2.0 |
| parking_lot | 0.12.5 | MIT OR Apache-2.0 |
| parking_lot_core | 0.9.12 | MIT OR Apache-2.0 |
| percent-encoding | 2.3.2 | MIT OR Apache-2.0 |
| piper | 0.2.5 | MIT OR Apache-2.0 |
| pkg-config | 0.3.33 | MIT OR Apache-2.0 |
| png | 0.17.16 | MIT OR Apache-2.0 |
| png | 0.18.1 | MIT OR Apache-2.0 |
| powerfmt | 0.2.0 | MIT OR Apache-2.0 |
| prettyplease | 0.2.37 | MIT OR Apache-2.0 |
| primal-check | 0.3.4 | MIT OR Apache-2.0 |
| proc-macro-crate | 1.3.1 | MIT OR Apache-2.0 |
| proc-macro-crate | 2.0.2 | MIT OR Apache-2.0 |
| proc-macro-crate | 3.5.0 | MIT OR Apache-2.0 |
| proc-macro-error | 1.0.4 | MIT OR Apache-2.0 |
| proc-macro-error-attr | 1.0.4 | MIT OR Apache-2.0 |
| proc-macro2 | 1.0.106 | MIT OR Apache-2.0 |
| quinn | 0.11.12 | MIT OR Apache-2.0 |
| quinn-proto | 0.11.19 | MIT OR Apache-2.0 |
| quinn-udp | 0.5.16 | MIT OR Apache-2.0 |
| quote | 1.0.46 | MIT OR Apache-2.0 |
| rand | 0.10.3 | MIT OR Apache-2.0 |
| rand_core | 0.10.1 | MIT OR Apache-2.0 |
| rand_pcg | 0.10.2 | MIT OR Apache-2.0 |
| ref-cast | 1.0.25 | MIT OR Apache-2.0 |
| ref-cast-impl | 1.0.25 | MIT OR Apache-2.0 |
| regex | 1.12.4 | MIT OR Apache-2.0 |
| regex-automata | 0.4.14 | MIT OR Apache-2.0 |
| regex-syntax | 0.8.11 | MIT OR Apache-2.0 |
| reqwest | 0.13.4 | MIT OR Apache-2.0 |
| rustc_version | 0.4.1 | MIT OR Apache-2.0 |
| rustfft | 6.4.1 | MIT OR Apache-2.0 |
| rustls-pki-types | 1.15.0 | MIT OR Apache-2.0 |
| rustls-platform-verifier | 0.7.1 | MIT OR Apache-2.0 |
| rustls-platform-verifier-android | 0.2.0 | MIT OR Apache-2.0 |
| rustversion | 1.0.22 | MIT OR Apache-2.0 |
| scopeguard | 1.2.0 | MIT OR Apache-2.0 |
| security-framework | 3.7.0 | MIT OR Apache-2.0 |
| security-framework-sys | 2.17.0 | MIT OR Apache-2.0 |
| semver | 1.0.28 | MIT OR Apache-2.0 |
| serde | 1.0.228 | MIT OR Apache-2.0 |
| serde-untagged | 0.1.9 | MIT OR Apache-2.0 |
| serde_core | 1.0.228 | MIT OR Apache-2.0 |
| serde_derive | 1.0.228 | MIT OR Apache-2.0 |
| serde_derive_internals | 0.29.1 | MIT OR Apache-2.0 |
| serde_json | 1.0.157 | MIT OR Apache-2.0 |
| serde_repr | 0.1.20 | MIT OR Apache-2.0 |
| serde_spanned | 0.6.9 | MIT OR Apache-2.0 |
| serde_spanned | 1.1.1 | MIT OR Apache-2.0 |
| serde_with | 3.21.0 | MIT OR Apache-2.0 |
| serde_with_macros | 3.21.0 | MIT OR Apache-2.0 |
| serialize-to-javascript | 0.1.2 | MIT OR Apache-2.0 |
| serialize-to-javascript-impl | 0.1.2 | MIT OR Apache-2.0 |
| servo_arc | 0.4.3 | MIT OR Apache-2.0 |
| sha2 | 0.10.9 | MIT OR Apache-2.0 |
| shlex | 1.3.0 | MIT OR Apache-2.0 |
| shlex | 2.0.1 | MIT OR Apache-2.0 |
| signal-hook-registry | 1.4.8 | MIT OR Apache-2.0 |
| simdutf8 | 0.1.5 | MIT OR Apache-2.0 |
| smallvec | 1.15.2 | MIT OR Apache-2.0 |
| socket2 | 0.6.4 | MIT OR Apache-2.0 |
| softbuffer | 0.4.8 | MIT OR Apache-2.0 |
| stable_deref_trait | 1.2.1 | MIT OR Apache-2.0 |
| strength_reduce | 0.2.4 | MIT OR Apache-2.0 |
| string_cache | 0.9.0 | MIT OR Apache-2.0 |
| string_cache_codegen | 0.6.1 | MIT OR Apache-2.0 |
| swift-rs | 1.0.7 | MIT OR Apache-2.0 |
| syn | 1.0.109 | MIT OR Apache-2.0 |
| syn | 2.0.118 | MIT OR Apache-2.0 |
| syn | 3.0.2 | MIT OR Apache-2.0 |
| system-deps | 6.2.2 | MIT OR Apache-2.0 |
| tao-macros | 0.1.3 | MIT OR Apache-2.0 |
| tempfile | 3.27.0 | MIT OR Apache-2.0 |
| tendril | 0.5.0 | MIT OR Apache-2.0 |
| thiserror | 1.0.69 | MIT OR Apache-2.0 |
| thiserror | 2.0.18 | MIT OR Apache-2.0 |
| thiserror-impl | 1.0.69 | MIT OR Apache-2.0 |
| thiserror-impl | 2.0.18 | MIT OR Apache-2.0 |
| thread_local | 1.1.9 | MIT OR Apache-2.0 |
| time | 0.3.53 | MIT OR Apache-2.0 |
| time-core | 0.1.9 | MIT OR Apache-2.0 |
| time-macros | 0.2.31 | MIT OR Apache-2.0 |
| tokio-rustls | 0.26.6 | MIT OR Apache-2.0 |
| toml | 0.8.2 | MIT OR Apache-2.0 |
| toml | 0.9.12+spec-1.1.0 | MIT OR Apache-2.0 |
| toml | 1.1.2+spec-1.1.0 | MIT OR Apache-2.0 |
| toml_datetime | 0.6.3 | MIT OR Apache-2.0 |
| toml_datetime | 0.7.5+spec-1.1.0 | MIT OR Apache-2.0 |
| toml_datetime | 1.1.1+spec-1.1.0 | MIT OR Apache-2.0 |
| toml_edit | 0.19.15 | MIT OR Apache-2.0 |
| toml_edit | 0.20.2 | MIT OR Apache-2.0 |
| toml_edit | 0.25.12+spec-1.1.0 | MIT OR Apache-2.0 |
| toml_parser | 1.1.2+spec-1.1.0 | MIT OR Apache-2.0 |
| toml_writer | 1.1.1+spec-1.1.0 | MIT OR Apache-2.0 |
| transpose | 0.2.3 | MIT OR Apache-2.0 |
| tray-icon | 0.24.1 | MIT OR Apache-2.0 |
| typeid | 1.0.3 | MIT OR Apache-2.0 |
| typenum | 1.20.1 | MIT OR Apache-2.0 |
| unicase | 2.9.0 | MIT OR Apache-2.0 |
| unicode-segmentation | 1.13.3 | MIT OR Apache-2.0 |
| ureq | 2.12.1 | MIT OR Apache-2.0 |
| url | 2.5.9 | MIT OR Apache-2.0 |
| utf-8 | 0.7.6 | MIT OR Apache-2.0 |
| wasm-bindgen | 0.2.126 | MIT OR Apache-2.0 |
| wasm-bindgen-futures | 0.4.76 | MIT OR Apache-2.0 |
| wasm-bindgen-macro | 0.2.126 | MIT OR Apache-2.0 |
| wasm-bindgen-macro-support | 0.2.126 | MIT OR Apache-2.0 |
| wasm-bindgen-shared | 0.2.126 | MIT OR Apache-2.0 |
| wasm-streams | 0.5.0 | MIT OR Apache-2.0 |
| web-sys | 0.3.103 | MIT OR Apache-2.0 |
| web-time | 1.1.0 | MIT OR Apache-2.0 |
| web_atoms | 0.2.5 | MIT OR Apache-2.0 |
| windows | 0.54.0 | MIT OR Apache-2.0 |
| windows | 0.58.0 | MIT OR Apache-2.0 |
| windows | 0.61.3 | MIT OR Apache-2.0 |
| windows-collections | 0.2.0 | MIT OR Apache-2.0 |
| windows-core | 0.54.0 | MIT OR Apache-2.0 |
| windows-core | 0.58.0 | MIT OR Apache-2.0 |
| windows-core | 0.61.2 | MIT OR Apache-2.0 |
| windows-core | 0.62.2 | MIT OR Apache-2.0 |
| windows-future | 0.2.1 | MIT OR Apache-2.0 |
| windows-implement | 0.58.0 | MIT OR Apache-2.0 |
| windows-implement | 0.60.2 | MIT OR Apache-2.0 |
| windows-interface | 0.58.0 | MIT OR Apache-2.0 |
| windows-interface | 0.59.3 | MIT OR Apache-2.0 |
| windows-link | 0.1.3 | MIT OR Apache-2.0 |
| windows-link | 0.2.1 | MIT OR Apache-2.0 |
| windows-numerics | 0.2.0 | MIT OR Apache-2.0 |
| windows-result | 0.1.2 | MIT OR Apache-2.0 |
| windows-result | 0.2.0 | MIT OR Apache-2.0 |
| windows-result | 0.3.4 | MIT OR Apache-2.0 |
| windows-result | 0.4.1 | MIT OR Apache-2.0 |
| windows-strings | 0.1.0 | MIT OR Apache-2.0 |
| windows-strings | 0.4.2 | MIT OR Apache-2.0 |
| windows-strings | 0.5.1 | MIT OR Apache-2.0 |
| windows-sys | 0.45.0 | MIT OR Apache-2.0 |
| windows-sys | 0.52.0 | MIT OR Apache-2.0 |
| windows-sys | 0.59.0 | MIT OR Apache-2.0 |
| windows-sys | 0.60.2 | MIT OR Apache-2.0 |
| windows-sys | 0.61.2 | MIT OR Apache-2.0 |
| windows-targets | 0.42.2 | MIT OR Apache-2.0 |
| windows-targets | 0.52.6 | MIT OR Apache-2.0 |
| windows-targets | 0.53.5 | MIT OR Apache-2.0 |
| windows-threading | 0.1.0 | MIT OR Apache-2.0 |
| windows-version | 0.1.7 | MIT OR Apache-2.0 |
| windows_aarch64_gnullvm | 0.42.2 | MIT OR Apache-2.0 |
| windows_aarch64_gnullvm | 0.52.6 | MIT OR Apache-2.0 |
| windows_aarch64_gnullvm | 0.53.1 | MIT OR Apache-2.0 |
| windows_aarch64_msvc | 0.42.2 | MIT OR Apache-2.0 |
| windows_aarch64_msvc | 0.52.6 | MIT OR Apache-2.0 |
| windows_aarch64_msvc | 0.53.1 | MIT OR Apache-2.0 |
| windows_i686_gnu | 0.42.2 | MIT OR Apache-2.0 |
| windows_i686_gnu | 0.52.6 | MIT OR Apache-2.0 |
| windows_i686_gnu | 0.53.1 | MIT OR Apache-2.0 |
| windows_i686_gnullvm | 0.52.6 | MIT OR Apache-2.0 |
| windows_i686_gnullvm | 0.53.1 | MIT OR Apache-2.0 |
| windows_i686_msvc | 0.42.2 | MIT OR Apache-2.0 |
| windows_i686_msvc | 0.52.6 | MIT OR Apache-2.0 |
| windows_i686_msvc | 0.53.1 | MIT OR Apache-2.0 |
| windows_x86_64_gnu | 0.42.2 | MIT OR Apache-2.0 |
| windows_x86_64_gnu | 0.52.6 | MIT OR Apache-2.0 |
| windows_x86_64_gnu | 0.53.1 | MIT OR Apache-2.0 |
| windows_x86_64_gnullvm | 0.42.2 | MIT OR Apache-2.0 |
| windows_x86_64_gnullvm | 0.52.6 | MIT OR Apache-2.0 |
| windows_x86_64_gnullvm | 0.53.1 | MIT OR Apache-2.0 |
| windows_x86_64_msvc | 0.42.2 | MIT OR Apache-2.0 |
| windows_x86_64_msvc | 0.52.6 | MIT OR Apache-2.0 |
| windows_x86_64_msvc | 0.53.1 | MIT OR Apache-2.0 |
| x11rb | 0.13.2 | MIT OR Apache-2.0 |
| x11rb-protocol | 0.13.2 | MIT OR Apache-2.0 |

### MIT OR Apache-2.0 OR LGPL-2.1-or-later

| Crate | Version | License |
| --- | --- | --- |
| r-efi | 5.3.0 | MIT OR Apache-2.0 OR LGPL-2.1-or-later |
| r-efi | 6.0.0 | MIT OR Apache-2.0 OR LGPL-2.1-or-later |

### MIT OR Apache-2.0 OR Zlib

| Crate | Version | License |
| --- | --- | --- |
| lru-slab | 0.1.3 | MIT OR Apache-2.0 OR Zlib |
| raw-window-handle | 0.6.2 | MIT OR Apache-2.0 OR Zlib |
| tinyvec_macros | 0.1.1 | MIT OR Apache-2.0 OR Zlib |
| xkeysym | 0.2.1 | MIT OR Apache-2.0 OR Zlib |

### MIT OR Zlib OR Apache-2.0

| Crate | Version | License |
| --- | --- | --- |
| miniz_oxide | 0.8.9 | MIT OR Zlib OR Apache-2.0 |

### MIT/Apache-2.0

| Crate | Version | License |
| --- | --- | --- |
| android_system_properties | 0.1.5 | MIT/Apache-2.0 |
| bitflags | 1.3.2 | MIT/Apache-2.0 |
| bs58 | 0.5.1 | MIT/Apache-2.0 |
| coreaudio-rs | 0.13.0 | MIT/Apache-2.0 |
| ctrlc | 3.5.2 | MIT/Apache-2.0 |
| evdev-rs | 0.4.0 | MIT/Apache-2.0 |
| evdev-sys | 0.2.6 | MIT/Apache-2.0 |
| foreign-types | 0.3.2 | MIT/Apache-2.0 |
| foreign-types | 0.5.0 | MIT/Apache-2.0 |
| foreign-types-macros | 0.2.3 | MIT/Apache-2.0 |
| foreign-types-shared | 0.1.1 | MIT/Apache-2.0 |
| foreign-types-shared | 0.3.1 | MIT/Apache-2.0 |
| ident_case | 1.0.1 | MIT/Apache-2.0 |
| jni | 0.21.1 | MIT/Apache-2.0 |
| json-patch | 3.0.1 | MIT/Apache-2.0 |
| minimal-lexical | 0.2.1 | MIT/Apache-2.0 |
| opus | 0.4.0 | MIT/Apache-2.0 |
| siphasher | 1.0.3 | MIT/Apache-2.0 |
| unic-char-property | 0.9.0 | MIT/Apache-2.0 |
| unic-char-range | 0.9.0 | MIT/Apache-2.0 |
| unic-common | 0.9.0 | MIT/Apache-2.0 |
| unic-ucd-ident | 0.9.0 | MIT/Apache-2.0 |
| unic-ucd-version | 0.9.0 | MIT/Apache-2.0 |
| version_check | 0.9.5 | MIT/Apache-2.0 |
| winapi | 0.3.9 | MIT/Apache-2.0 |
| winapi-i686-pc-windows-gnu | 0.4.0 | MIT/Apache-2.0 |
| winapi-x86_64-pc-windows-gnu | 0.4.0 | MIT/Apache-2.0 |

### MPL-2.0

| Crate | Version | License |
| --- | --- | --- |
| cssparser | 0.36.0 | MPL-2.0 |
| cssparser-macros | 0.6.1 | MPL-2.0 |
| dtoa-short | 0.3.5 | MPL-2.0 |
| epoll | 4.4.0 | MPL-2.0 |
| option-ext | 0.2.0 | MPL-2.0 |
| selectors | 0.36.1 | MPL-2.0 |

### Unicode-3.0

| Crate | Version | License |
| --- | --- | --- |
| icu_collections | 2.2.0 | Unicode-3.0 |
| icu_locale_core | 2.2.0 | Unicode-3.0 |
| icu_normalizer | 2.2.0 | Unicode-3.0 |
| icu_normalizer_data | 2.2.0 | Unicode-3.0 |
| icu_properties | 2.2.0 | Unicode-3.0 |
| icu_properties_data | 2.2.0 | Unicode-3.0 |
| icu_provider | 2.2.0 | Unicode-3.0 |
| litemap | 0.8.2 | Unicode-3.0 |
| potential_utf | 0.1.5 | Unicode-3.0 |
| tinystr | 0.8.3 | Unicode-3.0 |
| writeable | 0.6.3 | Unicode-3.0 |
| yoke | 0.8.3 | Unicode-3.0 |
| yoke-derive | 0.8.2 | Unicode-3.0 |
| zerofrom | 0.1.8 | Unicode-3.0 |
| zerofrom-derive | 0.1.7 | Unicode-3.0 |
| zerotrie | 0.2.4 | Unicode-3.0 |
| zerovec | 0.11.6 | Unicode-3.0 |
| zerovec-derive | 0.11.3 | Unicode-3.0 |

### Unlicense OR MIT

| Crate | Version | License |
| --- | --- | --- |
| aho-corasick | 1.1.4 | Unlicense OR MIT |
| byteorder | 1.5.0 | Unlicense OR MIT |
| memchr | 2.8.2 | Unlicense OR MIT |
| winapi-util | 0.1.11 | Unlicense OR MIT |

### Unlicense/MIT

| Crate | Version | License |
| --- | --- | --- |
| fst | 0.4.7 | Unlicense/MIT |
| same-file | 1.0.6 | Unlicense/MIT |
| walkdir | 2.5.0 | Unlicense/MIT |

### Zlib

| Crate | Version | License |
| --- | --- | --- |
| foldhash | 0.2.0 | Zlib |

### Zlib OR Apache-2.0 OR MIT

| Crate | Version | License |
| --- | --- | --- |
| bytemuck | 1.25.0 | Zlib OR Apache-2.0 OR MIT |
| dispatch2 | 0.3.1 | Zlib OR Apache-2.0 OR MIT |
| objc2-app-kit | 0.3.2 | Zlib OR Apache-2.0 OR MIT |
| objc2-audio-toolbox | 0.3.2 | Zlib OR Apache-2.0 OR MIT |
| objc2-cloud-kit | 0.3.2 | Zlib OR Apache-2.0 OR MIT |
| objc2-core-audio | 0.3.2 | Zlib OR Apache-2.0 OR MIT |
| objc2-core-audio-types | 0.3.2 | Zlib OR Apache-2.0 OR MIT |
| objc2-core-data | 0.3.2 | Zlib OR Apache-2.0 OR MIT |
| objc2-core-foundation | 0.3.2 | Zlib OR Apache-2.0 OR MIT |
| objc2-core-graphics | 0.3.2 | Zlib OR Apache-2.0 OR MIT |
| objc2-core-image | 0.3.2 | Zlib OR Apache-2.0 OR MIT |
| objc2-core-location | 0.3.2 | Zlib OR Apache-2.0 OR MIT |
| objc2-core-text | 0.3.2 | Zlib OR Apache-2.0 OR MIT |
| objc2-core-video | 0.3.2 | Zlib OR Apache-2.0 OR MIT |
| objc2-exception-helper | 0.1.1 | Zlib OR Apache-2.0 OR MIT |
| objc2-io-surface | 0.3.2 | Zlib OR Apache-2.0 OR MIT |
| objc2-metal | 0.3.2 | Zlib OR Apache-2.0 OR MIT |
| objc2-quartz-core | 0.3.2 | Zlib OR Apache-2.0 OR MIT |
| objc2-ui-kit | 0.3.2 | Zlib OR Apache-2.0 OR MIT |
| objc2-user-notifications | 0.3.2 | Zlib OR Apache-2.0 OR MIT |
| objc2-web-kit | 0.3.2 | Zlib OR Apache-2.0 OR MIT |
| tinyvec | 1.11.0 | Zlib OR Apache-2.0 OR MIT |

## Appendix B: Production npm dependencies

Only direct entries in `desktop/package.json` → `dependencies` are included. Installed versions and licenses are read from each corresponding `desktop/node_modules/<package>/package.json`; these are installed versions, not a claim that they satisfy the current manifest ranges. Development dependencies and transitive npm packages are outside this appendix.

| Package | Requested range | Installed version | License |
| --- | --- | --- | --- |
| @tailwindcss/vite | ^4.3.3 | 4.3.3 | MIT |
| @tauri-apps/api | ^2 | 2.11.1 | Apache-2.0 OR MIT |
| react | ^19.1.0 | 19.2.7 | MIT |
| react-dom | ^19.1.0 | 19.2.7 | MIT |
| tailwindcss | ^4.3.3 | 4.3.3 | MIT |
