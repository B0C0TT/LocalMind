Runtime LocalMind
=================

This folder is populated automatically during a Windows build. The engine
binaries are not committed as ordinary Git files because the CUDA package is
very large and GitHub rejects individual files above its normal file-size cap.

Run from the LocalMind project root:
  powershell -ExecutionPolicy Bypass -File scripts\prepare-runtime.ps1

The script downloads three matching official llama.cpp b13802 Windows x64
assets: the CPU engine, the CUDA 12.4 engine, and the CUDA 12.4 runtime DLLs.
It verifies each archive against its published SHA-256 checksum before
extracting anything.

Expected layout:
  runtime\cpu\llama-server.exe
  runtime\cpu\*.dll
  runtime\cuda\llama-server.exe
  runtime\cuda\*.dll

The Windows build workflow runs this preparation automatically and copies
the complete runtime into the single LocalMind-Windows-x64 package. Users do
not need to find, download, or unpack separate engine ZIP files.

At launch, LocalMind prefers the NVIDIA CUDA backend when available. If CUDA
cannot initialize or the GPU cannot fit the model, LocalMind can fall back to
the bundled CPU backend. Both engines and their dependencies are included in
the published Windows package.

Do not put model GGUF files here. Models are downloaded separately into the
user's LocalMind data directory.
