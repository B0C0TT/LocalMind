# LocalMind

LocalMind is a Windows 10/11 desktop application for running GGUF language models locally.

## Features

- Native Rust + egui desktop interface.
- Separate PC tester page with estimated model compatibility.
- SQLite chat history.
- Russian and English interface localization. The selected language and theme are saved locally.
- GGUF model catalogue with lightweight and larger model choices.
- Resumable model downloads when the server supports HTTP Range.
- SHA-256 verification after each model download.
- Hardware inspection, including available system RAM and NVIDIA VRAM.
- Adaptive llama.cpp launch settings, automatic GPU fitting, reduced batch sizes, one inference slot, and conservative CPU context sizing.
- NVIDIA CUDA backend with automatic CPU fallback.
- Dark/light theme.

## Model catalogue

The bundled catalogue currently contains 15 verified GGUF variants across eight families:

- Qwen3: 0.6B, 1.7B, 4B, and 8B.
- Llama 3.2 Instruct: 1B and 3B.
- Gemma 3 IT: 1B and 4B.
- Microsoft Phi-4 Mini Instruct.
- DeepSeek R1 Distill Qwen: 1.5B and 7B.
- SmolLM2 Instruct: 1.7B.
- Qwen2.5 Coder Instruct: 1.5B and 3B.
- Mistral 7B Instruct v0.3.

The catalogue stores direct file URLs, repository links, approximate download sizes, memory guidance, license labels, English and Russian descriptions, and SHA-256 checksums. Model downloads are checked against the checksum before the file is made available to chats. Model licenses differ; review the terms shown in the catalogue before using a model.

The catalogue is maintained in the file LocalMind/catalog/models.json. Each entry is validated at application startup for unique identifiers and filenames, valid HTTPS Hugging Face URLs, plausible requirements, and a 64-character SHA-256 digest.

## Build a complete Windows package

On Windows 10/11, install Rust stable with the MSVC toolchain, Visual Studio C++ Build Tools, and the Windows SDK.

Run this command from the LocalMind project folder:

    .\scripts\build-windows.ps1

The build script downloads the official llama.cpp Windows x64 CPU and CUDA 12.4 runtime archives, verifies their SHA-256 hashes, and extracts them into runtime/cpu and runtime/cuda. It then creates dist/LocalMind with the executable, model catalogue, and both inference backends.

The generated package is self-contained: the end user does not need to download llama.cpp or CUDA runtime ZIPs separately. On NVIDIA systems LocalMind tries CUDA first; if that backend cannot start, it retries with the CPU backend.

The repository does not store the large third-party runtime binaries in Git. They are assembled into the distributable package by the verified preparation script.

## Data

Chat history, settings, and downloaded models are stored under %LOCALAPPDATA%/LocalMind:

- localmind.sqlite — chat history.
- settings.json — language and theme preferences.
- models/ — downloaded GGUF model files.

The application keeps the model files separate from the program folder, so updating LocalMind does not require downloading the models again.