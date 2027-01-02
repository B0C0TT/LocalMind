# LocalMind

LocalMind is a Windows 10/11 desktop application for running GGUF language models locally.

## Features

- Native Rust + egui desktop interface.
- Separate PC tester page with estimated model compatibility.
- SQLite chat history.
- 13 interface languages: Russian, English, Simplified Chinese, Japanese, Korean, Hindi, Indonesian, Vietnamese, Thai, Spanish, Brazilian Portuguese, French, and German. The selected language and theme are saved locally.
- Expanded GGUF model catalogue with compact, general-purpose, coding, reasoning, and larger options.
- Resumable model downloads when the server supports HTTP Range.
- SHA-256 verification after each model download.
- Hardware inspection, including available system RAM and NVIDIA VRAM.
- Adaptive llama.cpp launch settings, automatic GPU fitting, reduced batch sizes, one inference slot, and conservative CPU context sizing.
- NVIDIA CUDA backend with automatic CPU fallback for text models.
- Local Image Studio powered by stable-diffusion.cpp (Vulkan GPU or CPU).
- SDXL Base 1.0 text-to-image generation, with resumable SHA-256-verified model download.
- Temporary generated-image preview; users choose where to save each result. LocalMind does not keep a gallery.
- Dark/light theme.
- Theme-aware K and M team logo embedded in the application and displayed at the bottom of Settings.
- Optional Windows font fallbacks for installed CJK, Devanagari, and Thai font files.

## Model catalogue

The bundled catalogue contains 24 GGUF variants across 13 model families:

- Qwen3: 0.6B Q4_0, 0.6B Q8_0, 1.7B, 4B, and 8B.
- Llama 3.2 Instruct: 1B and 3B Q4_K_M, plus 3B Q8_0.
- Gemma 3 IT: 1B and 4B.
- Microsoft Phi-4 Mini Instruct.
- DeepSeek R1 Distill Qwen: 1.5B and 7B.
- SmolLM2: 360M and 1.7B.
- Qwen2.5 Coder: 1.5B, 3B, and 7B.
- Mistral 7B Instruct v0.3.
- TinyLlama 1.1B Chat.
- Phi-3.5 Mini Instruct.
- Mistral Nemo 12B Instruct.
- IBM Granite 3.3 2B Instruct.
- Qwen2.5 0.5B Instruct.

The catalogue stores direct GGUF file URLs, repository links, approximate download sizes, RAM/VRAM guidance, license labels, English and Russian descriptions, and SHA-256 checksums. Model downloads are checked against the checksum before the file is made available to chats. Model licenses differ; review the terms shown in the catalogue before using a model.

The catalogue is maintained in `catalog/models.json`. Each entry is validated at application startup for unique identifiers and filenames, safe `.gguf` filenames, valid HTTPS Hugging Face URLs, plausible requirements, bilingual descriptions, and a 64-character SHA-256 digest.

## Build a complete Windows package

On Windows 10/11, install Rust stable with the MSVC toolchain, Visual Studio C++ Build Tools, and the Windows SDK.

Run this command from the LocalMind project folder:

    .\scripts\build-windows.ps1

The build script downloads the official llama.cpp Windows x64 CPU and CUDA 12.4 runtime archives, verifies their SHA-256 hashes, and extracts them into `runtime/cpu` and `runtime/cuda`. It then creates `dist/LocalMind` with the executable, model catalogue, and both inference backends.

The generated package is self-contained: the end user does not need to download llama.cpp or CUDA runtime ZIPs separately. On NVIDIA systems LocalMind tries CUDA first; if that backend cannot start, it retries with the CPU backend.

The repository does not store the large third-party runtime binaries in Git. They are assembled into the distributable package by the verified preparation scripts. The image runtime includes pinned CPU and Vulkan Windows x64 builds of stable-diffusion.cpp.

## Image generation

Image Studio initially supports the single-file SDXL Base 1.0 checkpoint. The model downloads separately to %LOCALAPPDATA%/LocalMind/image_models and is verified against its SHA-256 checksum before use. The download resumes after an interrupted session. Generation runs locally through the bundled stable-diffusion.cpp CLI using Vulkan or CPU. Results are temporary and cleared on the next application start; use Save as to copy an image to a folder chosen by the user. LocalMind does not maintain an image gallery.

The SDXL Base 1.0 weights are distributed under the OpenRAIL++ license. Review the [official model card and license](https://huggingface.co/stabilityai/stable-diffusion-xl-base-1.0) before use.

## Data

Chat history, settings, and downloaded models are stored under `%LOCALAPPDATA%/LocalMind`:

- `localmind.sqlite` — chat history.
- `settings.json` — language and theme preferences.
- `models/` — downloaded GGUF model files.

The application keeps the model files separate from the program folder, so updating LocalMind does not require downloading the models again.