# Third-party components

Origin's [Apache-2.0 license](LICENSE) covers original code. Each public core archive contains the following notices for its target.

- `DEPENDENCIES.txt` lists the locked Cargo runtime dependency graph for the CLI and desktop, upstream crate versions, declared licenses, source links and license texts. It includes transitive and macro crates, so the list can exceed the code actually linked. For alternative licenses, the Apache-2.0 or MIT option applies where available. Combined terms still apply.
- `RUST-COPYRIGHT.html` contains the Rust toolchain's standard library notices.
- [SQLite](https://www.sqlite.org/copyright.html) is compiled through libsqlite3-sys. SQLite's authors dedicate the engine to the public domain.
- This software is based in part on the work of the Independent JPEG Group. The jpeg-encoder notices include its attribution and terms.
- Iced includes the Iced Icons font. Copyright (C) 2020 by original authors @ fontello.com. The native releases use system fonts for text.
- The unmodified option-ext 0.2.0 crate is used under MPL-2.0. Download its [corresponding source](https://crates.io/api/v1/crates/option-ext/0.2.0/download). Its license is reproduced in the dependency notices.

## Separately installed software

Core archives omit FFmpeg, ffprobe, libmpv, ONNX Runtime, OCR and speech workers, and all model weights. Consult the terms for the exact files you install, including any linked codecs. The development pack is local only.

| Optional component | Upstream terms or model card |
|---|---|
| Media tools and playback | [FFmpeg](https://ffmpeg.org/legal.html), [mpv](https://github.com/mpv-player/mpv/blob/master/Copyright) |
| Native inference | [ONNX Runtime](https://github.com/microsoft/onnxruntime/blob/main/LICENSE) and its third-party notices |
| Visual search | [SigLIP 2](https://huggingface.co/google/siglip2-base-patch16-224), [ONNX export](https://huggingface.co/onnx-community/siglip2-base-patch16-224-ONNX/tree/dedd1e35000301332db9d8d769b3c0f9d5af72ad) |
| Sound search | [CLAP](https://huggingface.co/laion/clap-htsat-unfused), [ONNX export](https://huggingface.co/Xenova/clap-htsat-unfused/tree/c28f2883575e590e04d3146ff0713c2448d691ba) |
| Multilingual text | [Multilingual CLIP](https://huggingface.co/sentence-transformers/clip-ViT-B-32-multilingual-v1) |
| OCR and transcription | [Tesseract](https://github.com/tesseract-ocr/tesseract/blob/main/LICENSE), [whisper.cpp](https://github.com/ggml-org/whisper.cpp/blob/master/LICENSE), [Whisper](https://github.com/openai/whisper/blob/main/LICENSE) |

The SigLIP 2, CLAP and multilingual CLIP base model cards identify Apache-2.0. Converted artifacts and optional workers are separate downloads. The desktop installer and fetch script check pinned downloads against SHA-256. For desktop setup the runtime comes from [ONNX Runtime 1.23.2](https://github.com/microsoft/onnxruntime/releases/tag/v1.23.2). When local media tools are missing, Windows uses [Gyan FFmpeg Essentials 9.1](https://github.com/GyanD/codexffmpeg/releases/tag/9.1) and Linux uses [ffmpeg-static b6.1.1](https://github.com/eugeneware/ffmpeg-static/releases/tag/b6.1.1). These downloads occur only on request.

The optional Windows playback installer extracts libmpv from [shinchiro's mpv-dev x64 build](https://github.com/shinchiro/mpv-winbuild-cmake/releases/tag/20261210) with a temporary copy of [7zr from 7-Zip 26.07](https://github.com/ip7z/7zip/releases/tag/26.07). Speech setup uses [whisper.cpp b5907](https://github.com/ggml-org/whisper.cpp/releases/tag/b5907) and [multilingual ggml-tiny.bin](https://huggingface.co/ggerganov/whisper.cpp/tree/5359861c739e955e79d9a303bcbc70fb988958b1). Origin verifies these downloads with pinned SHA-256 digests. Windows manages its own OCR language data. Ubuntu supplies libmpv2, Tesseract and English OCR data through the system package manager.
