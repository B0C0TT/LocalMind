# LocalMind

Windows 10/11 desktop application for running GGUF language models locally.

## Current prototype features
- Native Rust + egui desktop interface.
- Separate PC tester page.
- SQLite chat history.
- JSON model catalogue with lightweight Qwen3 variants for low-memory computers.
- Resumable model downloads when the server supports HTTP Range.
- Hardware inspection, including available system RAM and NVIDIA VRAM.
- Adaptive llama.cpp launch settings: automatic GPU fitting, reduced batch sizes, one inference slot, and conservative CPU context sizing.
- NVIDIA CUDA backend with automatic CPU fallback.
- Dark/light theme.

## Build a complete Windows package

On Windows 10/11, install Rust stable with the MSVC toolchain, Visual Studio C++ Build Tools, and the Windows SDK.

Run from the LocalMind project folder:

```powershell
.\scripts\build-windows.ps1
```

The build script downloads the official llama.cpp Windows x64 CPU and CUDA 12.4 runtime archives, verifies their SHA-256 hashes, and extracts them into `runtime\cpu` and `runtime\cuda`. It then creates `dist\LocalMind` with the executable, model catalogue, and both inference backends.

The generated package is self-contained: the end user does not need to download llama.cpp or CUDA runtime ZIPs separately. On NVIDIA systems LocalMind tries CUDA first; if that backend cannot start, it retries with the CPU backend.

The repository does not store the large third-party runtime binaries in Git. They are assembled into the distributable package by the verified preparation script.

## Models

The catalogue is in `catalog/models.json`. It includes small Qwen3 0.6B and 1.7B options, a balanced 4B option, and the larger 8B model. Model files are downloaded separately into the user's LocalMind data folder.

## Data

Chat history and downloaded models are stored under `%LOCALAPPDATA%\LocalMind`.
