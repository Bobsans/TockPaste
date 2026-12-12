# Разработка TockPaste

## Сборка и запуск

Установите [Rust 1.89+](https://rustup.rs/). В Windows понадобится инструментарий MSVC для Rust. В Linux для сборки поддержки камеры нужны `libclang` и заголовки V4L2. В Ubuntu установите пакеты `libclang-dev` и `linux-libc-dev`.

```sh
git clone https://github.com/Bobsans/TockPaste.git
cd TockPaste
cargo run --locked --release -p tockpaste-app
cargo test --locked --workspace
```

Команда `pwsh -File .\tools\build-windows.ps1` собирает Windows x64 и копирует исполняемый файл в `dist\tockpaste.exe`.

## Выпуск версии

[GitHub Actions](../.github/workflows/ci.yml) запускает тесты и релизную сборку на Windows x64, Linux x64 и macOS ARM64 для pull request, изменений в `main` и новых тегов `v<версия>`. После успешной сборки нового тега публикуется один релиз с тремя архивами и описанием из [истории изменений](../CHANGELOG.md). Версии с суффиксом вроде `-rc.1` публикуются как предварительные выпуски.

1. Вносите пользовательские изменения в раздел «Не выпущено» файла `CHANGELOG.md`. При выпуске перенесите их в отдельный раздел с заголовком по образцу `## [0.3.1] — 2026-12-12`.
2. Обновите `workspace.package.version` в `Cargo.toml` и выполните `cargo check --workspace` для обновления `Cargo.lock`. Проверьте ссылки на архивы в README и новом разделе истории изменений.
3. Выполните `cargo test --locked --workspace`, сохраните изменения в коммите и отправьте его в `main`.
4. Создайте и отправьте аннотированный тег с той же версией. Для версии 0.3.1 команды выглядят так.

```sh
git tag -a v0.3.1 -m "TockPaste v0.3.1"
git push origin v0.3.1
```

Проверьте на странице [Releases](https://github.com/Bobsans/TockPaste/releases) описание версии и все три архива.
