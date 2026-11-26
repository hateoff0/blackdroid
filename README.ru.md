<div align="center">

<img src="apps/desktop/src-tauri/icons/128x128@2x.png" alt="Логотип blackdroid" width="128" height="128">

# blackdroid

**Android в контейнерах на вашем Linux-рабочем столе — много экземпляров, без VM и без лишнего софта.**

Надстройка над Waydroid: закреплённые рантайм-бандлы, каталог официальных образов, трансляция
ARM, ADB первого класса, окно в стиле BlueStacks и панель управления. Ваше же ядро — поэтому
3D быстрое.

[**English**](README.md) · **Русский**

<sub>Документация в <code>docs/</code> ведётся только на английском. Канонический README — английский; его перевод на русский меняется тем же коммитом.</sub>

[![ci](https://github.com/hateoff0/blackdroid/actions/workflows/ci.yml/badge.svg)](https://github.com/hateoff0/blackdroid/actions/workflows/ci.yml)
[![release](https://img.shields.io/badge/release-v0.1.0-blue)](https://github.com/hateoff0/blackdroid/releases)
[![license](https://img.shields.io/badge/license-GPL--3.0--or--later-green)](LICENSE)
[![platform](https://img.shields.io/badge/platform-Linux%20·%20Wayland-fcc01e)](#требования)
[![rust](https://img.shields.io/badge/language-Rust%20·%20Vue%203-000000)](https://www.rust-lang.org)

[Установка](#установка) · [Попробовать](#первый-экземпляр) · [Документация](docs/index.md) · [Состояние](docs/status.md) · [План](docs/roadmap.md) · [Участие](CONTRIBUTING.md) · [Безопасность](SECURITY.md)

</div>

> **Текущее состояние.** Демон, привилегированный сервис, CLI, оконная оболочка и собранный
> лаунчер работают на реальном железе: десять гостевых систем одновременно, ARM-только APK под
> трансляцией, ADB авторизован с первой загрузки. Для Mesa на AMD/Intel подтверждений на
> железе нет, смешанные GPU-рендереры не реализованы, привилегированный сервис ещё ждёт
> аудит безопасности. Точная граница «проверено вживую / только фикстуры» — в
> [`docs/status.md`](docs/status.md); что вправе утверждать релиз — в
> [дорожной карте](docs/roadmap.md).

## Что вы получаете

| | |
|---|---|
| **🗂️ Много экземпляров на одном хосте** | У каждого гостя свои `/data`, сеть, узел binder, порт ADB и лимиты ресурсов. Десять работали одновременно; потолок — объём памяти, а не архитектура. |
| **⚡ Настоящая скорость** | Android в привилегированном LXC-контейнере на вашем ядре. Никаких QEMU, никакой трансляции для x86-приложений и никакого налога виртуальной машины на 3D. |
| **📦 Управление версиями рантайма** | Waydroid приезжает как проверенный по хешу *рантайм-бандл* в приватном префиксе — никогда как системный пакет. Разные экземпляры могут сидеть на разных бандлах, откат в одну команду. |
| **💿 Образы, а не догадки** | Официальные OTA-каналы Android 13, докачивание с обрыва, проверка sha256, привязка system/vendor на экземпляр, зеркало или офлайн-дерево через `--base-url`. |
| **📱 ARM-только приложения на x86_64** | `libndk` и `libhoudini` скачиваются по запросу, ставятся на экземпляр и проверяются через `abilist` гостя. Мы их не распространяем. |
| **🔌 ADB как полноценная часть продукта** | Свой ADB-сервер на каждый гость со своим портом, ключи подставляются автоматически, `install`/`shell`/`pull`/`push`/`screenshot`/`ui-dump` со структурированными кодами возврата вместо теряющегося stderr. |
| **🎮 Окно, которым пользуются** | Фиксированное разрешение гостя с масштабом `stretch`/`fit`/`native`, хоткей полноэкранного режима, полоса иконок рядом с Android, профили клавиш, превращающие клавиатуру и мышь в касания, профили на конкретное приложение, геймпады, мышь-обзор в играх, редактор раскладки с перетаскиванием и прозрачный HUD контроллеров поверх игры. |
| **🎛️ Панель управления** | `bdroid-desktop`: Tauri 2 + Vue 3 — экземпляры, рантаймы, образы, диагностика и настройки, живые пуш-обновления, английский и русский интерфейс. |
| **🤖 CLI, читаемый агентом** | `bdroid schema` выдаёт всё дерево команд и все категории ошибок как JSON; каждая команда понимает `--json` с `message`/`hint`/`kind`/`exit_code`. |

## Установка

Релизы публикуются в [GitHub Releases](https://github.com/hateoff0/blackdroid/releases) как
`bdroid-<version>-<target>.tar.gz` вместе с `SHA256SUMS`. Первый — `0.1.0`; пока он не
выложен, точно такой же артефакт собирается [`cargo xtask package`](docs/development.md).

Архив ставит бинарники и ярлыки рабочего стола. LXC, Waydroid и стек NVIDIA для хоста он
**не** устанавливает — это предусловия, а `bdroid setup` настраивает только файлы самого
blackdroid. Перед первым `setup` на новой машине прочитайте
[`docs/install.md`](docs/install.md).

### 1 · Положить пакет на хост

```sh
tar -xzf bdroid-0.1.0-x86_64-unknown-linux-gnu.tar.gz
cd bdroid-0.1.0-x86_64-unknown-linux-gnu
./install.sh --check          # проверить SHA256SUMS и версию бинарников, ничего не записывая
./install.sh                  # /usr/bin, unit-файлы, манифест, иконки; Rust и Bun не нужны
```

### 2 · Настроить хост

```sh
bdroid setup --check          # read-only проверка: binder в ядре, LXC, Wayland, GPU, диск
bdroid setup                  # allowlist, /var/lib/bdroid, unit-файлы systemd, правило udev
bdroid doctor                 # на каждую упавшую проверку — одно конкретное лечение
```

`bdroid setup` перезапускается через `pkexec`; вариант `sudo bdroid setup` тоже работает.
Повторный setup безопасен, упавший — откатывается, а `bdroid setup --dry-run` показывает план
без записи на диск.

### 3 · Удалить

```sh
bdroid uninstall              # unit-файлы, allowlist, бинарники и ярлыки; /var/lib/bdroid сохраняется
bdroid uninstall --purge      # удаляет и данные, спрашивая предварительно
```

## Первый экземпляр

`bdroid start` — это обычный запуск: при необходимости поднять контейнер, дождаться загрузки
Android, запустить сессию рабочего стола и подключить ADB. Повторять безопасно.

```text
bdroid runtime install ./runtime-bundle            # закреплённый Waydroid и наш набор патчей
bdroid image download --official --android-version 13 --variant gapps
bdroid image install official-a13

bdroid create gaming --scale fit --gpu-mode auto   # --translator auto выбирается по CPU
bdroid image use gaming official-a13
bdroid start gaming                                # окно + загрузившийся Android + ADB

bdroid adb shell gaming getprop sys.boot_completed   # 1
bdroid adb install gaming app.apk
bdroid translator download libhoudini
bdroid translator use gaming libhoudini
bdroid translator verify gaming
bdroid input tap gaming 640 480
bdroid logs gaming --lines 50
bdroid ls
gaming    running   shell    5555
bdroid stop gaming
```

Одноразовые помощники: `bdroid gpu` (какой рендерер готов и что нужно каждому),
`bdroid library` (все рантаймы, образы и трансляторы одной таблицей), `bdroid config`
(глобальные настройки, плюс `config instance gaming` — фактические значения одного гостя),
`bdroid keymap path gaming` (где лежит профиль касаний), `bdroid bugreport` (локальный архив
диагностики — просмотрите перед отправкой).

## Как это устроено

```mermaid
flowchart LR
    subgraph session["ваша сессия"]
        CLI["bdroid — CLI"]
        UI["bdroid-desktop — Tauri + Vue 3"]
        SH["bdroid-shell ×N — окно Smithay"]
    end
    D["bdroidd — демон пользователя<br/>JSON-RPC по Unix-сокету"]
    R["bdroid-rootd — сервис root<br/>замкнутый набор операций"]
    W["пропатченный Waydroid → LXC<br/>Android ×N"]
    CLI --> D
    UI --> D
    D -->|запуск| SH
    SH -->|Wayland-сокет| W
    D -->|SO_PEERCRED| R
    R -->|запуск| W
```

- `bdroidd` — единственный API: состояние, загрузки, надзор, ADB, события. CLI, лаунчер и
  оболочка — его клиенты; больше с `rootd` никто не говорит.
- `bdroid-rootd` работает от root и выполняет *замкнутый набор* провалидированных операций —
  без сети и без произвольного exec. Привилегированные установки — это одноразовые вызовы
  `pkexec bdroid-rootd admin …`.
- Один экземпляр = один процесс композитора Smithay. Закрытие окна открепляет гостя: Android
  продолжает работать, пока вы не сделаете `stop`.
- Файлы и есть база данных: версионированные TOML/JSON в `/var/lib/bdroid` и
  `~/.local/share/bdroid` с `schema_version` и миграциями. Никакого SQL.

### Коротко

| | |
|---|---|
| Лицензия | GPL-3.0-or-later |
| Языки | Rust (edition 2024), Vue 3 + TypeScript в лаунчере |
| Версия | `0.1.0`, [журнал изменений](CHANGELOG.md) |
| Хост | Linux с `binder`/`binderfs` в ядре, сессия Wayland, systemd |
| Гость | Android 13 (Waydroid / LineageOS 20), официальные каналы system/vendor |
| Модель безопасности | Android-гость — привилегированный контейнер и **не** граница безопасности |

## Требования

**Обязательно**

- Linux с ядром, дающим `binder`/`binderfs` (ядра Arch и Debian/Ubuntu дают)
- сессия Wayland — X11 не поддерживается — и systemd с пользовательским менеджером
- LXC с сетевыми примитивами, `python3`, `curl`, `unzip`, `adb`, `pkexec`
- драйвер GPU с `/dev/dri/renderD*`
- установленный стоковый Waydroid (именно оттуда берутся общие `system.img`/`vendor.img`) либо
  явно установленный набор образов

**Опционально — каждый пункт открывает ровно одну возможность**

- драйвер NVIDIA + хост-стек waydroid-nvidia → режимы рендеринга для NVIDIA
- блобы трансляторов, скачанные по запросу → ARM-только приложения

`bdroid setup --check` назовёт каждый отсутствующий пункт до любой записи на диск, а в
[`docs/install.md`](docs/install.md) есть имена пакетов по дистрибутивам и указатель
«что делать».

## Честные ограничения

- Android-контейнер привилегированный. Приложение, сбежавшее из него, **не** изолировано — та же
  модель, что у стокового Waydroid. Читайте [`SECURITY.md`](SECURITY.md).
- Вне области применения сознательно, а не «потом, может быть»: Windows/macOS, QEMU и VM,
  root для приложений (Magisk), IMEI и номер телефона, обход Play Integrity и античита,
  сессии X11, хосты на ARM.
- `bdroid-rootd` пока осознанно «для разработки»: сокет 0666 со списком разрешённых uid,
  проверка путей по каноническому префиксу вместо `openat2`, нет приватного mount namespace.
  Барьер для `0.1.0` — аудит безопасности.
- Окно рисует гостя в его фиксированном Android-разрешении: `stretch` искажает, `fit` даёт
  чёрные полосы. Разрешение Android за размером окна не следует.
- Смешанные GPU-рендереры на одном хосте, Mesa на AMD/Intel и собственный soak-раннер продукта
  — открытые задачи. Состояние по каждой функции: [`docs/status.md`](docs/status.md).

## Документация

| | |
|---|---|
| [docs/index.md](docs/index.md) | карта всех документов и что из них генерируется, а что пишется руками |
| [docs/status.md](docs/status.md) | что работает, на каком железе и каким доказательством; единственная страница про состояние |
| [docs/architecture.md](docs/architecture.md) | целевой контракт; изменение — только через ADR |
| [docs/adr/](docs/adr/) | записи о решениях: короткие и с датами |
| [docs/cli.md](docs/cli.md) | генерируемый справочник команд: аргументы, значения, коды возврата, категории ошибок |
| [docs/protocol.md](docs/protocol.md) | генерируемый справочник методов JSON-RPC |
| [docs/data-formats.md](docs/data-formats.md) | генерируемая схема всех файлов на диске |
| [docs/install.md](docs/install.md) | предусловия чистой машины, setup, файрвол, первый гость |
| [docs/development.md](docs/development.md) | тулчейн, задачи `cargo xtask`, бюджеты, запуск демона в разработке |
| [docs/release.md](docs/release.md) | как ставится тег и что лежит в релизном артефакте |
| [docs/roadmap.md](docs/roadmap.md) | фазы, приёмочные барьеры, вехи релизов |
| [CHANGELOG.md](CHANGELOG.md) | примечания к релизам, свежие сверху |

## Разработка

```sh
git clone https://github.com/hateoff0/blackdroid.git && cd blackdroid
cargo xtask hooks install          # commit-msg + pre-push
cargo install cargo-deny           # CI проверяет лицензии и адаптории
cargo build -p bdroid-cli -p bdroidd -p bdroid-rootd
cargo xtask ci                     # fmt, clippy, тесты, cargo-deny, бюджеты, генерируемые доки
cargo xtask package                # dist/bdroid-<version>-<target>.tar.gz
```

Conventional Commits с закрытым списком областей, зелёный `cargo xtask ci` в каждом PR и
машинно проверяемые бюджеты LOC/зависимостей на крейт. Агентам ИИ тут рады, и у них
[собственные правила](AGENTS.md). Задачи берите из [`docs/roadmap.md`](docs/roadmap.md),
сначала прочитайте [`docs/status.md`](docs/status.md), а перед изменением протокола откройте ADR.

## Лицензия

GPL-3.0-or-later — см. [LICENSE](LICENSE). Перенесённый код, форматы и наш форк Smithay
перечислены в [THIRD_PARTY.md](THIRD_PARTY.md).

Спасибо [Waydroid](https://github.com/waydroid/waydroid) и его мультиинстанс-форкам,
[Smithay](https://github.com/Smithay/smithay), [waydroid-nvidia](https://github.com/Shiro836/waydroid-nvidia),
[scrcpy-mask](https://github.com/AkiChASE/scrcpy-mask) и экосистеме Rust.
