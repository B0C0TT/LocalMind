Runtime LocalMind
=================

This folder is populated automatically during a Windows build. The source
repository intentionally does not store the engine binaries: the CUDA runtime
is very large, so committing it to Git would make every source checkout heavy.

Run from the LocalMind project root:
  powershell -ExecutionPolicy Bypass -File scripts\prepare-runtime.ps1

The script downloads the official llama.cpp b13815 Windows x64 CPU and CUDA
12.4 archives plus the CUDA runtime archive, verifies their SHA-256 hashes,
and extracts the complete runtime into this folder.

Expected layout:
  runtime\cpu\llama-server.exe
  runtime\cpu\*.dll
  runtime\cuda\llama-server.exe
  runtime\cuda\*.dll

The Windows build workflow performs this preparation automatically and copies
the entire runtime folder into the single LocalMind-Windows-x64 package.
Users must not download or unpack separate llama.cpp ZIP files.

At launch, LocalMind prefers the NVIDIA CUDA backend when available. If it
cannot initialize or fit the available VRAM, LocalMind retries with the CPU
backend. Both backends are included in the Windows package.

Do not put model GGUF files here. Models are downloaded separately into the
user's LocalMind data directory.
