Runtime LocalMind
=================

Runtime is assembled automatically by:
  scripts\prepare-runtime.ps1

Pinned engine: llama.cpp b13815 (Windows x64)
  runtime\cpu\llama-server.exe
  runtime\cuda\llama-server.exe
  runtime\cuda\ggml-cuda.dll
  runtime\cuda\cudart64_12.dll
  runtime\cuda\cublas64_12.dll
  runtime\cuda\cublasLt64_12.dll

The preparation script downloads the official CPU and CUDA 12.4 archives,
checks their SHA-256 hashes, and extracts all required files into this folder.
The Windows release package contains both backends. LocalMind prefers CUDA
when an NVIDIA GPU is available and automatically falls back to CPU if CUDA
cannot start.

Do not put model GGUF files here. Models are stored in the user's LocalMind
data directory, separately from the engine runtime.
