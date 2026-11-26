<div align="center">

<img src="apps/desktop/src-tauri/icons/128x128@2x.png" alt="Логотип blackdroid" width="128" height="128">

# blackdroid

**Android в контейнерах на вашем Linux-рабочем столе. Много гостей, одно ядро, без VM.**

Waydroid запускает Android в LXC-контейнере на ядре хоста. blackdroid сохраняет эту модель
и достраивает продукт вокруг неё: жизненный цикл нескольких экземпляров, проверенные по хешу
рантайм-бандлы, управление официальными образами, свой ADB-сервер на каждого гостя,
трансляция ARM, окно на Smithay и лаунчер на Tauri. Он запускает собственное пропатченное
дерево Waydroid, поэтому дистрибутивный пакет и `/var/lib/waydroid` остаются нетронутыми.

[**English**](README.md) · **Русский**

<sub>Документация в <code>docs/</code> ведётся только на английском. Канонический README — английский; его перевод на русский меняется тем же коммитом.</sub>

[![ci](https://github.com/hateoff0/blackdroid/actions/workflows/ci.yml/badge.svg)](https://github.com/hateoff0/blackdroid/actions/workflows/ci.yml)
[![release](https://img.shields.io/badge/release-v0.1.0-blue)](https://github.com/hateoff0/blackdroid/releases)
[![license](https://img.shields.io/badge/license-GPL--3.0--or--later-green)](LICENSE)
[![platform](https://img.shields.io/badge/platform-Linux%20·%20Wayland-fcc01e)](#требования)
[![rust](https://img.shields.io/badge/language-Rust%20·%20Vue%203-000000)](https://www.rust-lang.org)

[Установка](#установка) · [Рантаймы](#рантаймы-стоковый-waydroid-и-waydroid-nvidia) · [Keymapping](#keymapping) · [Документация](docs/index.md) · [Состояние](docs/status.md) · [План](docs/roadmap.md) · [Участие](CONTRIBUTING.md) · [Безопасность](SECURITY.md)

</div>

> **Текущее состояние.** Вживую на NVIDIA: десять гостей одновременно, ARM-только APK под
> трансляцией, ADB авторизуется при первой загрузке. Для Mesa на AMD/Intel подтверждений на
> железе пока нет, смешанные GPU-корни не реализованы, а `bdroid-rootd` ещё ждёт аудита
> безопасности. Единственное утверждение о состоянии — [`docs/status.md`](docs/status.md).

## Что вы получаете

| | |
|---|---|
| **Много гостей, одно ядро** | У каждого экземпляра свои `/data`, мост, узел binder, порт ADB и cgroup-лимиты. На тестовом хосте одновременно работали десять. |
| **Два семейства рантаймов** | `mesa`: стоковый Waydroid для AMD/Intel. `nvidia`: waydroid-nvidia. Каждое — проверенное по хешу дерево плюс патч-сет в приватном префиксе; `runtime use`/`rollback` переключают один экземпляр. |
| **Официальные образы** | OTA-каналы Android 13, докачивание с обрыва, проверка sha256, привязка system/vendor на экземпляр, зеркало или офлайн-дерево через `--base-url`. |
| **ARM на x86_64** | `libndk` и `libhoudini` скачиваются по запросу, ставятся на экземпляр и проверяются через `abilist` гостя. Мы их не распространяем. |
| **ADB на каждого гостя** | Свой сервер и порт (5555–5599), ключи подставляются при первой загрузке, `install`/`shell`/`pull`/`push`/`screenshot`/`ui-dump` со структурированным результатом. |
| **Настоящее окно** | Один композитор Smithay на гостя; фиксированное разрешение Android с масштабом `stretch`/`fit`/`native`; закрытие окна открепляет гостя, а не убивает его. |
| **Keymapping** | JSON-профили scrcpy-mask, переопределения на приложение, редактор и HUD внутри оболочки, мышь-как-касание, обзор в FPS, геймпад и каст-заклинания. |
| **Лаунчер и CLI** | Панель на Tauri 2 + Vue 3; `bdroid schema` печатает дерево команд, а каждая команда понимает `--json` с `message`/`hint`/`kind`/`exit_code`. |

## Рантаймы: стоковый Waydroid и waydroid-nvidia

Рантайм — это бандл, а не системный пакет: дерево Waydroid, патч-сет, Python-точка входа и
манифест с версией, возможностями, GPU-режимами и требуемыми образами.
`bdroid runtime install` добавляет бандл на хост; `runtime use` и `runtime rollback`
переключают один экземпляр, не трогая остальные. Стоковая установка Waydroid используется
как источник `system.img`/`vendor.img` во время `setup`; исполняемый рантайм blackdroid —
всегда собственное дерево.

Манифест рантайма относит его к одному из двух семейств:

| Семейство | База | GPU |
|---|---|---|
| `mesa` | Waydroid + патч-сет мультиинстанса, без WDN | Mesa GL/Vulkan на AMD/Intel |
| `nvidia` | waydroid-nvidia (WDN) + патч-сет мультиинстанса | драйвер NVIDIA через prolapse, glibc-shim или venus |

GPU-режим задаётся на экземпляр и разрешается через `--gpu-mode auto` при создании:

| `--gpu-mode` | Что нужно на хосте | Native GL | Vendor-образ | Примечания |
|---|---|---|---|---|
| `mesa` | Mesa и `/dev/dri/renderD*` | — | официальный | живых подтверждений на AMD/Intel пока нет |
| `nvidia-prolapse` | драйвер NVIDIA + хост-ассеты WDN | `--native-gl` | NVIDIA | по умолчанию, если найден рендерер NVIDIA |
| `glibc-shim` | подготовленный `/var/lib/bdroid/nvidia-glibc-shim` | `--native-gl` | официальный | пользовательские библиотеки NVIDIA с хоста |
| `venus` | `/run/waydroid-venus/venus.sock` | — | официальный | общий render-сервер |

`bdroid gpu` показывает, какой режим готов и чего не хватает каждому из остальных. Смешивать
prolapse с glibc-shim/venus можно только с отдельными vendor-образами на экземпляр; как
продукт это ещё не сделано.

## Keymapping

Оболочка превращает привязки клавиатуры, мыши и геймпада в `wl_touch`; `mouse_as_touch`
превращает весь указатель в один абсолютный палец. Ввод не ходит через ADB. Профили — это
JSON `MappingConfig` из scrcpy-mask, поэтому существующая раскладка импортируется как есть;
неизвестные типы маппингов и неизвестные поля переживают загрузку и сохранение.

```json
{
  "version": "0.1.0",
  "original_size": { "width": 1280, "height": 720 },
  "mappings": [
    {
      "type": "SingleTap",
      "pointer_id": 0,
      "position": { "x": 1100, "y": 640 },
      "duration": 50,
      "bind": ["KeyE"]
    }
  ]
}
```

| Часть | Что делает |
|---|---|
| **Профили** | `~/.config/bdroid/keymaps/<instance>.json` — по умолчанию; `~/.config/bdroid/keymaps/<instance>/<package>.json` переопределяет его, пока пакет на переднем плане (опрос каждые 2 с через ADB экземпляра). |
| **Контроллеры** | `SingleTap`, `RepeatTap`, `MultipleTap`, `Swipe`, `DirectionPad`, `Fire`, `Observation`, обзор `Fps`; `MouseCastSpell`, `PadCastSpell`, `CancelCast`; оси геймпада и кнопки `G-*`; `mouse_as_touch`. |
| **Редактор** | Кнопка keymap в боковой панели открывает модальный редактор с перетаскиванием: захват сочетаний, расстановка маркеров, правка default- и per-app-профилей, атомарное сохранение. |
| **HUD** | Прозрачный для ввода оверлей рисует только привязанные контролы с `overlay_opacity` (по умолчанию `0.5`). |
| **CLI** | `bdroid keymap path`, `show`, `validate`, `init`; добавьте `--package <pkg>` для профиля приложения. |

## Установка

Релизы публикуются в [GitHub Releases](https://github.com/hateoff0/blackdroid/releases) как
`bdroid-<version>-<target>.tar.gz` вместе с `SHA256SUMS`. Первый — `0.1.0`; пока он не
выложен, точно такой же артефакт собирается [`cargo xtask package`](docs/development.md).

Архив ставит бинарники и ярлыки рабочего стола. LXC, Waydroid и стек NVIDIA для хоста он
**не** устанавливает — это предусловия, а `bdroid setup` настраивает только файлы самого
blackdroid. Перед первым `setup` прочитайте [`docs/install.md`](docs/install.md).

### 1 · Пакет

```sh
tar -xzf bdroid-0.1.0-x86_64-unknown-linux-gnu.tar.gz
cd bdroid-0.1.0-x86_64-unknown-linux-gnu
./install.sh --check          # проверить SHA256SUMS и версию бинарников, ничего не записывая
./install.sh                  # /usr/bin, unit-файлы, манифест, иконки; Rust и Bun не нужны
```

### 2 · Хост

```sh
bdroid setup --check          # read-only: binder в ядре, LXC, Wayland, GPU, диск
bdroid setup                  # allowlist, /var/lib/bdroid, unit-файлы systemd, правило udev
bdroid doctor                 # на каждую упавшую проверку — одно конкретное лечение
```

`bdroid setup` перезапускается через `pkexec`; вариант `sudo bdroid setup` тоже работает.
Повторный setup безопасен, упавший — откатывается, а `bdroid setup --dry-run` показывает план
без записи на диск.

### 3 · Удаление

```sh
bdroid uninstall              # unit-файлы, allowlist, бинарники и ярлыки; /var/lib/bdroid сохраняется
bdroid uninstall --purge      # удаляет и данные, спрашивая предварительно
```

## Первый экземпляр

`bdroid start` — это обычный запуск: при необходимости поднять контейнер, дождаться загрузки
Android, запустить сессию рабочего стола и подключить ADB. Повторять безопасно.

```text
bdroid runtime install ./runtime-bundle            # закреплённый Waydroid и наш набор патчей
bdroid image list --installed                      # official-a13, если setup нашёл образы стокового Waydroid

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

Нет стокового Waydroid? `bdroid image download --official --android-version 13 --variant gapps`,
затем установите образ и используйте его id вместо `official-a13`.

Одноразовые помощники: `bdroid gpu` (готовность рендереров), `bdroid library` (все рантаймы,
образы и трансляторы), `bdroid config` и `bdroid config instance gaming` (глобальные и
фактические настройки гостя), `bdroid keymap path gaming` (где лежит профиль),
`bdroid bugreport` (локальный архив диагностики — просмотрите перед отправкой).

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
- `bdroid-rootd` работает от root и выполняет *замкнутый набор* проверенных операций —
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
- стоковый Waydroid как источник образов либо явно установленный набор образов

**Опционально — каждый пункт открывает ровно одну возможность**

- драйвер NVIDIA + хост-стек waydroid-nvidia → режимы рендеринга NVIDIA
- блобы трансляторов, скачанные по запросу → ARM-только приложения

`bdroid setup --check` назовёт каждый отсутствующий пункт до любой записи на диск, а в
[`docs/install.md`](docs/install.md) есть имена пакетов по дистрибутивам и указатель
«что делать».

## Честные ограничения

- Android-контейнер привилегированный. Приложение, сбежавшее из него, **не** изолировано — та же
  модель, что у стокового Waydroid. Читайте [`SECURITY.md`](SECURITY.md).
- Сознательно вне области, а не «потом, может быть»: Windows/macOS, QEMU и VM,
  root для приложений (Magisk), IMEI и номер телефона, обход Play Integrity и античита,
  сессии X11, хосты на ARM.
- `bdroid-rootd` пока осознанно «для разработки»: сокет 0666 со списком разрешённых uid,
  проверка путей по каноническому префиксу вместо `openat2`, нет приватного mount namespace.
  Барьер для `0.1.0` — аудит безопасности.
- Окно рисует гостя в его фиксированном Android-разрешении: `stretch` искажает, `fit` даёт
  чёрные полосы. Разрешение Android за размером окна не следует.
- Смешанные GPU-корни, Mesa на AMD/Intel и собственный soak-раннер продукта — открытые задачи.
  Состояние по каждой функции: [`docs/status.md`](docs/status.md).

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
cargo install cargo-deny           # CI проверяет лицензии и уведомления об уязвимостях
cargo build -p bdroid-cli -p bdroidd -p bdroid-rootd
cargo xtask ci                     # fmt, clippy, тесты, cargo-deny, бюджеты, генерируемые доки
cargo xtask package                # dist/bdroid-<version>-<target>.tar.gz
```

Conventional Commits с закрытым списком областей, зелёный `cargo xtask ci` в каждом PR и
машинно проверяемые бюджеты LOC/зависимостей на крейт. Агентам ИИ тут рады, и у них
[собственные правила](AGENTS.md). Задачи берите из [`docs/roadmap.md`](docs/roadmap.md),
сначала прочитайте [`docs/status.md`](docs/status.md), а перед изменением протокола откройте ADR.

## Благодарности

blackdroid построен на работе других людей. Ниже — проекты, которые он читает, патчит или
переписывает; детали по файлам и изменениям — в [THIRD_PARTY.md](THIRD_PARTY.md).

| Проект | Лицензия | Что даёт |
|---|---|---|
| [Waydroid](https://github.com/waydroid/waydroid) | GPL-3.0 | Дерево рантайма и база для патч-сета мультиинстанса. |
| [waydroid-nvidia](https://github.com/Shiro836/waydroid-nvidia) | MIT + upstream | GPU-режимы NVIDIA, корни prolapse/venus и NVIDIA vendor-образ. |
| [waydroid-helper](https://github.com/waydroid-helper/waydroid-helper) | GPL-3.0 | Референс упаковки `libndk` и `libhoudini`. |
| [waydroid_script](https://github.com/casualsnek/waydroid_script) | GPL-3.0 | Референс пинов трансляторов, prop-ключей и регистрации binfmt. |
| [android_hardware_waydroid](https://github.com/waydroid/android_hardware_waydroid) | Apache-2.0 / MIT | Референс гостевых HAL: hwcomposer и gralloc. |
| [Smithay](https://github.com/Smithay/smithay) | MIT | База композитора; scoped-форк добавляет relative pointer и переоткрытие окна. |
| [smithay-egui](https://github.com/Smithay/smithay-egui) | MIT | Интеграция egui для боковой панели, HUD и редактора keymap. |
| [scrcpy-mask](https://github.com/AkiChASE/scrcpy-mask) | Apache-2.0 | Формат профиля keymap и семантика контроллеров. |
| [XtMapper](https://github.com/Xtr126/XtMapper) | GPL-3.0 | Референс поведения: 8-сторонние пады, гашение противоположных направлений, профили на приложение. |
| [waydroid-nvidia-bin](https://aur.archlinux.org/packages/waydroid-nvidia-bin) (AUR) | GPL-3.0-or-later | Референс упаковки хост-стека NVIDIA. |
| [craft-launcher](https://github.com/storytold/craft-launcher) | Apache-2.0 / MIT | AUR-упаковка, прочитанная как референс лаунчера для рабочего стола. |
| [Lucide](https://lucide.dev) | ISC | Данные путей иконок для полосы внутри окна. |

Каждый Rust-крейт из `Cargo.lock` проверяется `cargo deny` по allow-списку в `deny.toml`;
исключения записаны в [THIRD_PARTY.md](THIRD_PARTY.md).

## Лицензия

GPL-3.0-or-later — см. [LICENSE](LICENSE). Перенесённый код, форматы и наш форк Smithay
перечислены в [THIRD_PARTY.md](THIRD_PARTY.md).
