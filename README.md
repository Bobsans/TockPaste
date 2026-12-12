<p align="center">
  <img src="crates/tockpaste-app/assets/tockpaste.png" alt="" width="96" height="96">
</p>

<h1 align="center">TockPaste</h1>

<p align="center">
  <strong>Входите в аккаунты, не доставая телефон</strong><br>
  Бесплатный TOTP-аутентификатор для Windows, Linux и macOS.<br>
  Работает офлайн. Без регистрации и облачной синхронизации.
</p>

<p align="center">
  <a href="https://github.com/Bobsans/TockPaste/releases/latest"><img alt="Последний выпуск" src="https://img.shields.io/github/v/release/Bobsans/TockPaste?label=release&amp;color=bd570f"></a>
  <a href="https://github.com/Bobsans/TockPaste/releases"><img alt="Всего скачиваний" src="https://img.shields.io/github/downloads/Bobsans/TockPaste/total?color=237867"></a>
  <a href="https://github.com/Bobsans/TockPaste/actions/workflows/ci.yml"><img alt="Состояние сборки" src="https://github.com/Bobsans/TockPaste/actions/workflows/ci.yml/badge.svg?branch=main"></a>
  <a href="LICENSE"><img alt="Лицензия MIT" src="https://img.shields.io/badge/license-MIT-47638c"></a>
</p>

<p align="center">
  <strong><a href="#скачать">Скачать TockPaste</a></strong> ·
  <a href="#первый-запуск">Первый запуск</a> ·
  <a href="#перенос-из-google-authenticator">Перенос из Google Authenticator</a> ·
  <a href="CHANGELOG.md">Что нового</a>
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/dark.png">
    <img src="docs/screenshots/light.png" width="900" alt="TockPaste с демонстрационными аккаунтами. Слева список с отсчётом времени, справа карточка GitHub и кнопка «Копировать код»">
  </picture>
</p>

## Скачать

| Платформа | TockPaste 0.3.0 | После распаковки |
| --- | --- | --- |
| **Windows** x64 | [Скачать ZIP](https://github.com/Bobsans/TockPaste/releases/download/v0.3.0/tockpaste-v0.3.0-windows-x64.zip) | Запустите `tockpaste.exe` |
| **Linux** x64 | [Скачать TAR.GZ](https://github.com/Bobsans/TockPaste/releases/download/v0.3.0/tockpaste-v0.3.0-linux-x64.tar.gz) | Выполните `./tockpaste` в папке приложения |
| **macOS** Apple Silicon | [Скачать ZIP](https://github.com/Bobsans/TockPaste/releases/download/v0.3.0/tockpaste-v0.3.0-macos-arm64.zip) | Откройте `TockPaste.app` |

[Все версии и описания выпусков](https://github.com/Bobsans/TockPaste/releases)

## От запроса до кода за несколько нажатий

Сайт просит код? В Windows нажмите <kbd>Ctrl</kbd> + <kbd>Alt</kbd> + <kbd>O</kbd>, введите пару букв из названия сервиса и нажмите <kbd>Enter</kbd>. Панель закроется, а код останется в буфере обмена. Вставьте его в поле на сайте с помощью <kbd>Ctrl</kbd> + <kbd>V</kbd>.

На любой платформе панель открывается по кнопке с лупой в заголовке окна. Можно сразу выбрать запись в списке и нажать **Копировать код**.

- **Личный или рабочий?** Поиск учитывает сервис, название записи и аккаунт. Подпись под названием поможет выбрать нужную учётную запись, даже если у вас несколько логинов на одном сайте.
- **Код вот-вот сменится?** Кольцо возле записи показывает оставшееся время. Если осталось меньше трёх секунд, TockPaste дождётся свежего кода и скопирует его.
- **Нет интернета?** Код вычисляется на компьютере. Поиск и распознавание QR-кодов тоже работают локально.
- **Компьютером пользуетесь не только вы?** Включите разблокировку перед каждым запросом кода. В Windows можно использовать Windows Hello и вызывать панель, пока приложение работает в трее.

## Первый запуск

1. Нажмите **Создать хранилище**, выберите, где сохранить файл `.tockpaste`, и задайте мастер-пароль. Если уже есть хранилище, откройте его.
2. Нажмите **Добавить**. Покажите QR-код настройки камере, откройте изображение PNG или JPEG, вставьте ссылку `otpauth://totp/…` или введите секрет вручную.
3. Проверьте название сервиса и аккаунт, сохраните запись и скопируйте код. Если вы настраиваете двухфакторную аутентификацию на сайте, вставьте код там для подтверждения.

### Перенос из Google Authenticator

В Google Authenticator выберите **Перенос аккаунтов → Экспорт аккаунтов** и отметьте нужные записи. В TockPaste нажмите **Добавить** и отсканируйте QR-код с экрана телефона. Если кодов несколько, отсканируйте их все, затем проверьте список и подтвердите импорт.

Проверьте вход в аккаунты, прежде чем удалять записи с телефона. QR-коды экспорта содержат секреты для генерации кодов. Не отправляйте их другим людям.

## Хранилище и резервные копии

Записи хранятся в зашифрованном файле на вашем компьютере. TockPaste использует AES-256-GCM для шифрования и Argon2id для получения ключа из мастер-пароля. [Как устроена защита хранилища и буфера обмена](docs/security.md)

- **Создать копию.** Нажмите на имя хранилища и выберите **Сохранить копию…**. Храните копию отдельно от основного файла.
- **Открыть на другом компьютере.** Перенесите копию и откройте её в TockPaste с мастер-паролем, который действовал при сохранении. Windows Hello привязана к устройству. Открытый файл становится активным, поэтому для восстановления лучше работать с дубликатом копии.

## Оформление

<p>
  <img src="crates/tockpaste-app/assets/tockpaste.png" alt="Песок" width="44">
  <img src="crates/tockpaste-app/assets/tockpaste-orbit.png" alt="Орбита" width="44">
  <img src="crates/tockpaste-app/assets/tockpaste-layers.png" alt="Слои" width="44">
  <img src="crates/tockpaste-app/assets/tockpaste-spark.png" alt="Искра" width="44">
  <img src="crates/tockpaste-app/assets/tockpaste-graphite.png" alt="Графит" width="44">
</p>

В разделе **Настройки → Приложение** выберите светлую, тёмную или системную тему и одну из пяти палитр — «Песок», «Орбита», «Слои», «Искра» или «Графит». Цвета и значок меняются сразу. В Windows с поддержкой Acrylic можно настроить прозрачность окна.

## Язык интерфейса

Язык можно изменить в разделе **Настройки → Приложение → Язык**. Выбор применяется сразу и сохраняется между запусками. В режиме **Авто** TockPaste выбирает первый поддерживаемый язык из списка языков системы. Если совпадений нет, интерфейс открывается на английском.

Встроены 15 языков — английский, белорусский, испанский, итальянский, казахский, китайский (упрощённый), корейский, немецкий, польский, португальский (Бразилия), русский, турецкий, украинский, французский и японский.

<details>
<summary>Как подключить свой перевод</summary>

Чтобы подключить новый язык, скопируйте [английский каталог](crates/tockpaste-app/locales/en.json) в папку `locales` рядом с `preferences.json`. В Windows это `%LOCALAPPDATA%\TockPaste\locales`. Назовите файл по коду языка строчными буквами, например `nl.json` или `pt-pt.json`. Встроенные переводы имеют приоритет над файлами с тем же кодом. Укажите название языка в `name`, переведите значения в `messages` и сохраните имена подстановок, таких как `{count}`. После перезапуска язык появится в списке. Пропущенные строки отображаются на английском.

</details>

## Помощь и обратная связь

[Руководство по интерфейсу](docs/product.md) · [Что нового](CHANGELOG.md) · [Сообщить об ошибке или предложить идею](https://github.com/Bobsans/TockPaste/issues)

Не прикладывайте к отчёту об ошибке хранилище, QR-коды, ссылки настройки или мастер-пароль.

[Сборка и выпуск](docs/development.md) · [Архитектура](docs/architecture.md) · [План разработки](docs/roadmap.md) · [Лицензия MIT](LICENSE)
