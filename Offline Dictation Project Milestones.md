# Offline Dictation Project: Milestones

Goal: an open source, fully offline, real-time speech-to-text tool for Windows and Linux that types into any input box, with Persian support, no cloud and no internet.

## Part 1: Small open source ASR projects that run on CPU and phones in real time

Status: first survey done from web search results. Details such as exact license, Persian support and real-time factor still need to be verified per project.

### Candidates

**tinyasr (dkaraush/tinyasr)**

- Rust library, zero dependencies, GPL-3.0 or later, models included in the repo and under the same license.
- Engine behind Telegram's on-device transcription.
- Persian model en-fa: about 60M parameters, 28.7 MiB gzipped, FLEURS word error rate 5.87% (second pass) and 7.23% (streaming); Common Voice about 14%.
- Other models: en-ru-uk, en-es-it-pt, en-ru-uz, en-km.
- SIMD on ARM NEON and x86\_64 SSE, plus WASM. Built-in Silero VAD, punctuation, word timestamps, live streaming.
- Young project: 15 commits, 25 stars at the time of reading. Update frequency unknown.
- Community work built on it: Shenava Rizeh (Persian fine-tune on Hugging Face), TinyVox (macOS dictation), persian-offline-stt (Android).

**sherpa-onnx (k2-fsa/sherpa-onnx)**

- Next-gen Kaldi runtime, described as the most portable runtime in the surveys. Fully offline, runs on embedded systems, Android, iOS, Raspberry Pi and x86\_64, with bindings for 12 programming languages.
- Can host many models: Whisper, Parakeet, Qwen3-ASR 0.6B, streaming Zipformer models and others.
- A Persian Whisper turbo conversion for sherpa-onnx exists on Hugging Face (getsovona), but it is much larger than tinyasr.

**Moonshine (Useful Sensors)**

- MIT licensed, built for edge devices. Sizes from a 26M tiny model and a 34M streaming tiny up to 245M streaming variants.
- Reported to run on CPU on phones, wearables and Raspberry Pi and transcribe as you speak.
- Languages listed include English, Spanish, Mandarin, Japanese and Korean. Persian support: not confirmed.

**Vosk (alphacep/vosk-api)**

- Apache 2.0, small models around 50 MB, streaming API with low latency, bindings for Python, Java, C# and Node.
- Persian model vosk-model-small-fa-0.42: 53 MB, word error rate 23.4% on Common Voice 17 and 14.0% on FLEURS. Clearly behind tinyasr on accuracy.

**NVIDIA Parakeet and Nemotron streaming (via sherpa-onnx or NeMo-Speech.cpp)**

- Accurate, but INT8 ONNX files are 631 to 680 MB, so not small. Persian support: not confirmed.

**Whisper small checkpoints (OpenAI, via whisper.cpp or sherpa-onnx)**

- Well supported everywhere, including Persian, but larger and not natively streaming.

### Early takeaways

- For Persian in about 30 MB, tinyasr is the standout found so far.
- sherpa-onnx is the best general runtime to compare other models against.
- GPL-3.0 is fine for an open source project as long as our code is published under a compatible license.

### Still to verify

- Real-time factor on a typical laptop CPU and on a phone for each candidate.
- Persian and other language coverage per project.
- How often each project and its models are updated.

## Part 2: Multi-platform porting and typing into any input box

Status: first survey from web search snippets, not yet verified by opening each project.

### Typing into any app on Linux

On X11 the old tools such as xdotool still work. On Wayland an app cannot type into other windows freely, so a dictation tool needs one of three routes.

- **Kernel virtual keyboard (ydotool, dotool):** creates a virtual input device through uinput, so it works on any desktop including GNOME and KDE, and in terminals such as Kitty. Needs permission to the uinput device, usually via the input group.
- **Compositor protocol (wtype):** uses the virtual-keyboard protocol on wlroots compositors such as Sway and Hyprland. A KDE-specific equivalent, kwtype, is reported. GNOME does not support the protocol, so wtype is unreliable there.
- **Input method (IBus or fcitx5):** the dictation tool registers as an input method and commits text directly. Reported to work on GNOME and KDE. Best fit for correct Unicode and Persian text, because it does not fake key presses.
- **Clipboard paste fallback:** copy the text and send Ctrl+Shift+V (terminals) or Ctrl+V. Simple but overwrites the clipboard, and terminals differ.

A likely design for Linux: IBus or fcitx5 as the main route, ydotool as the fallback, clipboard paste as the last resort.

### Typing into any app on Windows and macOS

- Windows: the SendInput API, using Unicode key events so Persian characters arrive correctly. Clipboard paste as a fallback. Apps running as administrator need the tool to run elevated as well.
- macOS: accessibility permission plus synthetic key events or paste.

### Global hotkey and the floating icon

- Press-and-hold or toggle hotkey, plus a small always-on-top floating button to click and speak.
- Wayland restricts global shortcuts and always-on-top windows. GNOME needs a shell extension or a desktop-environment shortcut that calls the app, and KDE offers its own global shortcut portal. This is the hardest UI part on Linux and needs testing per desktop.
- A system tray icon is the portable baseline; the floating button is an extra.

### Existing open source apps to study or build on

| Project | License | Platforms | Notes |
| --- | --- | --- | --- |
| Handy | MIT | Windows, macOS, Linux | Tauri and Rust. Press a shortcut, speak, text is pasted into the focused app. Supports Whisper, Parakeet and custom models. About 39.5K stars reported. |
| Dictus Desktop | open source | macOS, Windows, Linux | Offline, Whisper and Parakeet, global shortcut pastes into the focused app. |
| Keyless | open source | macOS, Linux, Windows | Real-time dictation, local inference in Rust, hotkey to dictate anywhere. |
| OpenLess | open source | macOS, Windows, Linux | Tauri 2 and Rust. |
| Talvio | MIT | Windows, Linux | Tauri 2, Rust and React. A write-up lists five things that broke while building it, worth reading. |
| Vocalinux | not checked | Linux | Dictation with IBus integration, reported to work on GNOME, KDE, Sway and Hyprland. |
| Speech Note | not checked | Linux | Offline transcription, types into the active window on Wayland with ydotool. |
| TinyVox and sttban | not checked | macOS | Already built on tinyasr, with Persian and English models. |
| persian-offline-stt | not checked | Android | Persian speech-to-text on Telegram's tinyasr engine and the fa model file, through JNI. |

Idea: the cheapest route may be adding a tinyasr backend to Handy, which already solves hotkeys, paste and packaging across the three desktop systems and accepts custom models.

### Android and iOS

- tinyasr builds as a static library with a C API, so it can be wrapped through JNI on Android and a Swift bridge on iOS. The Android Persian project above proves the Android route.
- tinyasr also compiles to WebAssembly, which is how the web demo runs in a phone browser.
- sherpa-onnx already ships bindings for Android, iOS and 12 programming languages, which makes it the reference for how to package mobile ASR.
- System-wide typing on mobile needs a custom keyboard: an Android input method service, and an iOS keyboard extension, which on iOS has strict limits on microphone access.

### Proposed architecture

1. Core: tinyasr in Rust, behind a small interface so other engines can be swapped in.
2. Audio capture and voice activity detection.
3. Output layer per platform: IBus, ydotool or paste on Linux; SendInput on Windows; keyboard apps on Android and iOS.
4. UI shell: Tauri for desktop, native keyboard apps for mobile.
5. Model manager: download, store and switch language models.

### Still to verify

- Whether Handy's custom model support can load tinyasr models, or needs a new backend.
- Which Linux route works best in Kitty on GNOME Wayland with Persian text.
- Floating button options on GNOME Wayland.
- Microphone and background limits on iOS keyboard extensions.

## Part 3: Curated list of Persian and English ASR models

Scope: English and Persian only, Persian first. Status: first pass from search snippets. Figures are as reported by each model card or benchmark, on different test sets, so they are not directly comparable. Nothing here has been downloaded or tested yet.

### Persian: small models (under about 100 MB, fit our real-time goal)

| Model | Size | Reported accuracy | License | Notes |
| --- | --- | --- | --- | --- |
| tinyasr en-fa (Telegram's engine) | 28.7 MiB gzipped, 60M parameters | WER 5.87% FLEURS, 14.29% Common Voice (second pass); streaming 7.23% and 15.98% | GPL-3.0 or later | Persian and English in one model, streaming, punctuation, WASM. Current front-runner. |
| Shenava Rizeh v1.5 (Reza2kn, Hugging Face) | 34 MB, 60M parameters, 4-bit weights | Beats the original on the Persian benchmark (Triple Threat 3.692 vs 4.136 without a language model, 3.201 vs 3.375 with one) | check model card | Drop-in replacement for the original en-fa model file in any tinyasr app, so it runs on desktop, Android, iOS and WASM. English kept: LibriSpeech WER 8.3 vs 7.8 for the original. Current best candidate. |
| Vosk small Persian (vosk-model-small-fa-0.42) | 53 MB | WER 23.4% Common Voice 17, 14.0% FLEURS | Apache 2.0 | Weaker, but a permissive license. |
| whisper-tiny-fa (aictsharif) and ONNX build (onnx-community) | tiny Whisper, about 39M parameters | not read yet | check model card | Browser-ready ONNX build exists. Tiny Whisper is usually weak on Persian. |

### Persian: medium models (100 MB to about 1 GB, usable on a laptop CPU)

| Model | Size | Reported accuracy | License | Notes |
| --- | --- | --- | --- | --- |
| Whisper-base Persian ONNX (armantee, from C1Tech) | 74M parameters | not read yet | check model card | Built for Transformers.js in the browser. |
| whisper-small Persian fine-tunes (aliyzd95, AmirMohseni, taesiri, makhataei and others) | about 244M parameters | WER about 31.9% on Common Voice 21 (aliyzd95) | check each card | Many community fine-tunes; the Common Voice error rates look high next to tinyasr. |
| Sovona Persian Whisper turbo for sherpa-onnx (getsovona) | large, turbo-class | not read yet | check model card | Runs offline through sherpa-onnx, but far bigger than tinyasr. |
| wav2vec2 XLS-R 300M Persian (alifarrokh) | about 300M parameters | WER about 27.9% and 22.6% on listed test sets | check model card | Not streaming-friendly. |
| wav2vec2 large XLSR-53 Persian (jonatasgrosman) | about 300M parameters | not read yet | check model card | Popular older baseline. |
| NeMo Conformer medium Persian (alifarrokh) | medium | WER about 32% and 27.5% | check model card | Older baseline. |

### Persian: large or server-class models (accuracy reference, not for real time on weak hardware)

| Model | Reported accuracy | Notes |
| --- | --- | --- |
| BuzzASR/persian | Claims the lowest character error rate of the open systems it compares, including Whisper large-v3, on a FLEURS plus Common Voice test set | Worth reading closely, since it sets the accuracy ceiling. Size and license not read yet. |
| SpeechBrain Whisper large-v2 Persian (Common Voice) | CER 9.38%, WER 31.75% | Large Whisper; research reference. |
| NVIDIA stt\_fa FastConformer hybrid transducer-CTC large | not read yet | Trained on Common Voice; appears in the PSRB benchmark. |
| Seamless M4T v2 large (Meta) | not read yet | Multilingual, supports Persian; very large. |
| Whisper large-v3 (OpenAI) | not read yet | General multilingual reference. |

### Persian: streaming models built on NVIDIA Nemotron

| Model | Reported accuracy | Notes |
| --- | --- | --- |
| mehdi-hf/nemotron-asr-streaming-farsi | WER 19.12% on Common Voice 22 Persian, streaming with 1.12 s look-ahead | Real-time capable, but Nemotron-based models are large next to tinyasr. |
| MohammadGholizadeh/nemotron-asr-streaming-farsi-podcast | not read yet | Streaming model for conversational Persian. A repo by mallahyari documents data prep, training and inference. Its authors note its training data has no Common Voice. |

### English: small, real-time candidates

| Model | Size | Reported accuracy | License | Notes |
| --- | --- | --- | --- | --- |
| tinyasr en-fa and other tinyasr packs | about 29 to 32 MiB | English WER 9.97% FLEURS and 16.26% Common Voice in the en-fa pack; 7.62% FLEURS in en-ru-uk | GPL-3.0 or later | One model for both languages. English is clearly weaker than the dedicated English options. |
| Moonshine (Useful Sensors) | 26M tiny, 34M streaming tiny, 58M base, up to 245M | Reported to match or beat models several times its size | MIT | Built for CPU and edge devices. Strong English candidate. |
| Vosk small English | about 40 to 50 MB | not read yet | Apache 2.0 | Simple and fast, lower accuracy. |
| Whisper tiny, base and small (English and multilingual) | 39M to 244M | varies | MIT | Run through whisper.cpp or sherpa-onnx. Not natively streaming. |
| NVIDIA Parakeet TDT 0.6B v3 | INT8 ONNX about 631 to 680 MB | WER 6.32% on the benchmark in the on-device streaming paper | CC-BY-4.0 reported, to verify | Accurate and fast on CPU through sherpa-onnx, but large. |
| Qwen3-ASR 0.6B and 1.7B | 0.6B runs through sherpa-onnx | 1.7B reported at WER 5.90% | check model card | High accuracy, batch oriented. |
| NVIDIA Nemotron streaming (English) | large | not read yet | check model card | Streaming through NeMo-Speech.cpp. |

### Where else to look

- Benchmarks: PESTE-Benchmark lists many Persian ASR checkpoints on Hugging Face, and the PSRB paper (arXiv 2505.21230) compares Persian ASR systems side by side. Use them to rank instead of trusting each model card.
- Curated lists: awesome-Persian-Speech (karim23657), awesome-persian-genai (MasoudKaviani), persian-asr (alifarrokh), and the Hugging Face collection by masoudmarandi.
- Older Persian toolkits: shenasa-ai speech2text (wav2vec2 trained with fairseq on about 30 GB), Kaldi recipes, SpeechBrain Persian pipelines.
- Runtimes to test models in: sherpa-onnx, whisper.cpp, Transformers.js for the browser, and tinyasr itself.
- Commercial systems such as Google Chirp and Microsoft Azure appear in benchmarks only as a ceiling; they are cloud-only and not usable for us.

### Early reading

- Nothing found so far matches tinyasr en-fa on the combination of size, streaming and Persian accuracy. The community fine-tunes of Whisper show far higher error rates on Common Voice.
- English is the weak side of tinyasr. Pairing it with Moonshine for English, or testing a dedicated English tinyasr-style model, may be worth it.
- Shenava Rizeh and BuzzASR are the two entries most worth opening next: one may improve tinyasr itself, the other may show how far accuracy can go.
- Error rates on read speech like FLEURS flatter every model. We should test on our own recordings of casual Persian speech.

### Still to verify

- Open each model card and record exact size, license, language coverage and test set.
- Check the BuzzASR size and license, and the Shenava Rizeh results and license.
- Whether anything else exists as a tinyasr-compatible Persian model.
- Collect a small test set of our own Persian and English recordings and run every shortlisted model on it.

### Verified findings from opened model cards

These three pages were opened and read in full. They override any conflicting row above.

**Shenava Rizeh v1.5 (Reza2kn) - best fit so far**

- 60M parameters, 34 MB, GPL-3.0 or later, runs on CPU through tinyasr on Android, iOS, desktop and the browser.
- Fine-tune of the tinyasr en-fa model on about 149 hours of teacher-verified Persian speech, then averaged 50/50 with the original to keep its strengths.
- Benchmark: PersianASR Triple Threat, 11,010 in-the-wild and FLEURS clips, lower is better. Original 4.136, v1.5 3.692, original with Persian language model 3.375, v1.5 with language model 3.201. With the language model it ranks fourth on that board, behind only Gemini 4 Argon, Gemini 3.5 Flash and ElevenLabs Scribe v2.
- Files: the model in tinyasr format, the Silero VAD model that tinyasr needs, an optional 4-gram KenLM Persian language model, a PyTorch version, and training scripts.
- Without the language model it works as a plain drop-in. The language model needs a patch to tinyasr and a build step.
- Caveat: it is trained on audiobooks and similar speech, so test it on casual speech.

**BuzzASR Persian - accuracy ceiling, too large for us**

- 2B parameters, a full fine-tune of Whisper large-v3, MIT license, Persian only.
- Normalized error rates: FLEURS CER 5.13% and WER 15.66%; Common Voice 25 CER 4.05% and WER 12.68%; combined CER 4.71%.
- Claims the lowest CER among the open systems it compares. Needs a GPU in practice and is not streaming, so it does not fit real-time use on a laptop CPU.

**Nemotron ASR Streaming Persian (mehdi-hf) - accurate streaming, but heavy**

- 600M parameters, FastConformer with an RNN-T decoder, fine-tuned from NVIDIA Nemotron 3.5 on 1,181 hours of openly licensed Persian speech. License OpenMDW 1.1.
- Streaming with 0.32 s or 1.12 s look-ahead. Self-reported WER: FLEURS 8.8%, Common Voice 22 about 19%, conversational YouTube and film speech about 26%.
- Output is Persian script without punctuation, numbers spelled as words, and no Latin letters, so English words are lost. That is a poor match for mixed Persian and English dictation.
- Reported about 5 to 10 times faster than real time on an Apple M1 Pro. Probably too heavy for an old laptop on one core.

**Reading across the three**

- The comparison confirms your own test: the tinyasr family is the only one here small enough for a phone browser, and Shenava Rizeh improves it without changing the size class.
- Be careful comparing numbers. FLEURS is read speech, and the same model scores much worse on conversational speech. The tinyasr Common Voice figure of about 14% is the realistic one to remember.
- The model cards use different test sets and different text normalization, so only same-board numbers, such as the Triple Threat table, compare fairly.
