# LocalMind — source prototype 0.1

Rust + egui desktop AI hub for Windows 10/11.

## Included in this prototype
- Native desktop shell and left navigation.
- SQLite chat history, create and delete chats.
- Extensible JSON model catalogue.
- Direct GGUF download with HTTP Range resume when supported.
- Model deletion.
- Basic CPU/RAM/free-disk inspection.
- Dark/light theme toggle.
- Initial llama.cpp local inference integration.

## Not a finished standalone EXE
This archive contains source code. The current build environment has no Rust
Windows toolchain, so a Windows binary could not be compiled or tested here.
The archive also does not contain llama.cpp third-party executable binaries.

## Build
On Windows 10/11 install Rust stable with the MSVC toolchain and Visual Studio
C++ Build Tools, then run `cargo build --release`.

Put the official `llama-server.exe` and its required DLLs in `runtime`.
Then run `cargo run --release`.

## Model catalogue
Edit `catalog/models.json` to add new models. Verify the publisher, exact file,
GGUF compatibility and license before adding a direct download URL.

## Data
SQLite and downloaded models are stored under `%LOCALAPPDATA%\\LocalMind`.


## Важный статус сборки

Этот архив содержит исходный прототип, а не готовый EXE. В текущем архиве нет `llama-server.exe` и его DLL: их нужно отдельно поместить в `runtime` перед упаковкой, иначе интерфейс запустится, но генерация ответов работать не будет.

Скрипт `scripts/build-windows.ps1` собирает Windows x64 MSVC-версию и формирует папку `dist/LocalMind` с сохранением структуры `catalog` и `runtime`. Пути к каталогу и runtime определяются относительно папки приложения (с резервным вариантом для запуска из корня проекта).

Сборка должна выполняться в Windows 10/11 с Rust stable, MSVC Build Tools и Windows SDK. В этой среде сборка не была выполнена и не прошла проверку `cargo check`.
