<div align="center">

<img src="apps/desktop/src-tauri/icons/128x128@2x.png" alt="Логотип blackdroid" width="128" height="128">

# blackdroid

**Android в контейнерах на вашем Linux-рабочем столе. Много гостей, одно ядро, без VM.**

Стоковый Waydroid даёт один Android-контейнер. blackdroid сохраняет контейнер и достраивает
то, что нужно настольному продукту: много независимых гостей, рантайм-бандлы с пином и
откатом, официальные наборы образов, свой ADB-сервер на каждого гостя, настоящее окно,
keymapping и лаунчер. Он запускает собственное пропатченное дерево Waydroid, поэтому
дистрибутивный пакет и `/var/lib/waydroid` остаются нетронутыми.

[**English**](README.md) · **Русский**

<sub>Документация в <code>docs/</code> ведётся только на английском. Канонический README — английский; его перевод на русский меняется тем же коммитом.</sub>

[![CI][badge-ci]][ci]
[![Релиз][badge-release]][releases]
[![GPL-3.0][badge-license]](LICENSE)
[![Linux + Wayland][badge-platform]](#требования)
[![Rust stable][badge-rust]](https://www.rust-lang.org/)

**[Установка](#установка)** · **[Что добавляет](#что-добавляет-blackdroid)** · **[За 30 секунд](#за-30-секунд)** · **[Рантаймы](#рантаймы-и-gpu-режимы)** · **[Keymapping](#keymapping)** · **[CLI](#шпаргалка-cli)** · **[FAQ](docs/faq.md)** · **[Документация](docs/index.md)**

</div>

> [!NOTE]
> **Текущее состояние.** Вживую на NVIDIA: десять гостей одновременно, ARM-только APK под
> трансляцией, ADB авторизуется при первой загрузке. Для Mesa на AMD/Intel подтверждений на
> железе пока нет, смешанные GPU-корни не реализованы, а `bdroid-rootd` ещё ждёт аудита
> безопасности. Единственное утверждение о состоянии — [`docs/status.md`](docs/status.md).

<details>
<summary><strong>Содержание</strong></summary>

- [Установка](#установка)
- [Что добавляет blackdroid](#что-добавляет-blackdroid)
- [Коротко о проекте](#коротко-о-проекте)
- [За 30 секунд](#за-30-секунд)
- [Рантаймы и GPU-режимы](#рантаймы-и-gpu-режимы)
- [Keymapping](#keymapping)
- [Архитектура](#архитектура)
- [Первый экземпляр](#первый-экземпляр)
- [Шпаргалка CLI](#шпаргалка-cli)
- [Требования](#требования)
- [Честные ограничения](#честные-ограничения)
- [FAQ](#faq)
- [Документация](#документация)
- [Разработка](#разработка)
- [Благодарности](#благодарности)
- [Лицензия](#лицензия)

</details>

## Установка

> [!IMPORTANT]
> Пакет ставит бинарники. `bdroid setup` настраивает только файлы blackdroid. LXC, Waydroid
> и стек NVIDIA остаются предусловиями; `bdroid setup --check` назовёт каждый отсутствующий
> пункт до любой записи.

### Одной командой

```sh
curl -fsSL https://raw.githubusercontent.com/hateoff0/blackdroid/main/install.sh | sh -s -- --from-release
```

`--from-release` находит свежий пакетный релиз `v*`, скачивает архив, проверяет SHA256 и
запускает установщик из архива. Повторный запуск на уже установленной системе обновляет её
на месте, переустанавливает unit-файлы через `bdroid setup --force` и не даёт
автоматически откатиться на более старый релиз; версию можно закрепить: `--from-release v0.1.1`, а `--check`
проверяет без записи. Рантаймы и образы обновляются отдельно: `bdroid update check` покажет
новые сборки. Вручную — тем же архивом:

```sh
tar -xzf bdroid-0.1.1-x86_64-unknown-linux-gnu.tar.gz
cd bdroid-0.1.1-x86_64-unknown-linux-gnu
./install.sh --check          # проверить SHA256SUMS и версию бинарников, ничего не записывая
./install.sh                  # /usr/bin, unit-файлы, манифест, иконки; Rust и Bun не нужны
./install.sh --no-desktop     # только демон и CLI; без лаунчера, ярлыков и иконок
./install.sh --desktop        # вернуть лаунчер в установку без него
```

После установки в `/usr` скрипт спрашивает `Set up the host now? [Y/n]` и выполняет
привилегированную часть setup в своём root-процессе, затем `bdroid setup --yes` от имени
вызвавшего пользователя для AUR и рантайма; пароль спрашивается один раз. На Arch он после
этого же вопроса дополнительно ставит `binder_linux-dkms` и `waydroid-nvidia-bin` из AUR.
`--no-desktop` оставляет демон, оболочку, pointer-хелпер и CLI, пропуская лаунчер, его ярлыки
и иконки; обновление сохраняет этот выбор (`--desktop` возвращает лаунчер). Uninstall удаляет
установленный набор компонентов.

### Что внутри архива

Релизы публикуются в [GitHub Releases][releases]. Пакетный релиз получает тег `v<version>` и
содержит один архив с контрольными суммами. Рантайм-бандлы лежат в
[`blackdroid-runtimes`](https://github.com/hateoff0/blackdroid-runtimes) под тегами
`runtime-<version>`, поэтому установщик пакета не путает их с пакетом.

| Артефакт | Что внутри |
|---|---|
| `bdroid-<version>-<target>.tar.gz` | `bdroid`, `bdroidd`, `bdroid-rootd`, `bdroid-shell`, `bdroid-pointer`, `bdroid-desktop`, ярлыки рабочего стола, иконки, `install.sh`, `LICENSE`, `share/doc/install.md`, `SHA256SUMS` |
| `SHA256SUMS` | контрольная сумма архива, чтобы `sha256sum -c` работал на скачанном файле |

### Настройка хоста

```sh
bdroid setup --check          # read-only: binder в ядре, LXC, Wayland, GPU, диск, рантайм
bdroid setup --dry-run        # напечатать план, ничего не записывая
bdroid setup                  # файлы хоста, недостающие пакеты и рантайм под обнаруженный GPU
bdroid setup --no-deps        # без пакетов дистрибутива; инструменты должны быть уже установлены
bdroid setup --no-runtime     # только файлы хоста; рантайм ставится вручную
bdroid doctor                 # на каждую упавшую проверку — одно конкретное лечение
```

`bdroid setup` перезапускается через `pkexec`; вариант `sudo bdroid setup` тоже работает.
Повторный setup безопасен, упавший — откатывается, а каждый изменённый файл записывается в
`/var/lib/bdroid/setup-journal.json`. Шаг рантайма скачивает самый новый бандл каталога для
обнаруженного семейства (`mesa` или `nvidia`), ставит его через rootd и делает дефолтным.
`--runtime-family mesa|nvidia` перекрывает автоопределение; `--runtime <id>` выбирает точный
id из каталога. Ошибка каталога или сети не отменяет настройку хоста — печатается команда
для повтора.

### Удаление

```sh
bdroid uninstall --launcher   # только bdroid-desktop и его пункт меню
bdroid uninstall --keep-data  # все компоненты; /var/lib/bdroid и конфиг сохраняются (по умолчанию)
bdroid uninstall --purge      # ещё рантаймы, образы, инстансы, кэш, логи и конфиг пользователя
```

## Что добавляет blackdroid

Разница со стоковым Waydroid — по объектам, а не по прилагательным:

| Возможность | Стоковый Waydroid | blackdroid |
|---|---|---|
| **Экземпляры** | один контейнер; второй — вручную | `create`/`start`/`stop` для любого числа гостей. У каждого свои `/data`, мост, узел binder, порт ADB и cgroup-лимиты. В живом тесте одновременно работали десять. |
| **Рантайм** | дистрибутивный пакет, обновляется с дистрибутивом | проверенный по хешу бандл: дерево Waydroid + патч-сет + манифест. Два семейства (`mesa`, `nvidia`); `runtime use` и `rollback` переключают одного гостя, не трогая остальных. |
| **Образы** | `waydroid init` с двумя файлами | каталог официальных образов Android 13, докачивание, проверка sha256, привязка system/vendor на гостя, `--base-url` для HTTPS-зеркала или офлайн-дерева `file://`. |
| **ARM на x86_64** | скрипт и правки build.prop | `translator download/use/verify`; `auto` выбирает Intel → `libhoudini`, остальные x86_64 → `libndk`; проверка через `abilist` гостя. Блобы не распространяются. |
| **ADB** | один глобальный сервер | свой сервер на гостя на 5555–5599, ключи подставляются до первой загрузки, `install`/`shell`/`pull`/`push`/`screenshot`/`ui-dump` со структурированным результатом. |
| **Окно** | одна полноэкранная сессия | один композитор Smithay на гостя, фиксированное разрешение Android с `stretch`/`fit`/`native`; закрытие окна открепляет его, но Android продолжает работать. |
| **Режимы экрана** | полный UI или одно окно | `shell` (окно на хосте), `direct` (гость рисует в унаследованный дисплей хоста), `headless` (без окна, только ADB). |
| **Устойчивость экрана** | доверяет узлу рендера, записанному при установке, и композитору дистрибутива | каждый старт заново выбирает узел рендера по семейству рантайма и пишет его в cfg и boot prop; путь subsurface у гостя принудительно выключен, поэтому перезагрузка драйвера или композитор, не коммитящий родителя, не уведут аллокации на чужой GPU и не заморозят кадр. |
| **Keymapping** | нет | JSON-профили scrcpy-mask, переопределения на приложение, редактор и HUD внутри оболочки, мышь-как-касание, обзор в FPS, геймпад и каст-заклинания. |
| **Буфер обмена** | мост `pyclip` опционален и следует за `WAYLAND_DISPLAY` сессии | текст ходит между хостом и гостем в режиме `shell`; демон ставит shim `pyclip`, отдельно передаёт дисплей хоста, а `bdroid setup` ставит `wl-clipboard`. |
| **Разбор APK** | нет; пакетный менеджер сообщает только после установки | `bdroid apk inspect FILE` читает бинарный манифест: пакет, версию, activity запуска, нативные ABI и нужен ли гостю ARM-транслятор или он уже стоит. |
| **Обновления** | вручную; переустановка из дистрибутива | повторный запуск однострочного установщика обновляет пакет на месте (данные и выбранный набор компонентов сохраняются); `bdroid update check` сравнивает самый новый установленный рантайм каждой семьи и используемые официальные образы с каталогом и печатает точные команды установки. Карточка «Настройки → Обновления» в лаунчере запускает ту же проверку по кнопке или при старте. Ничего не ставится автоматически. |
| **Управление** | CLI и файл конфигурации | лаунчер Tauri + CLI; каждая команда понимает `--json` с `message`/`hint`/`kind`/`exit_code`; `bdroid schema` печатает дерево команд. |

Дело не в числе строк. Каждая строка — отдельный объект со своим жизненным циклом: гость
может сменить рантайм, пока другой работает; образ привязан к гостю; ADB-сервер
перезапускается отдельно; закрытое окно — не остановленный Android.

## Коротко о проекте

| | |
|---|---|
| **Лицензия** | GPL-3.0-or-later |
| **Языки** | Rust 2024; Vue 3 + TypeScript в лаунчере |
| **Версия** | `0.1.1` — [журнал изменений](CHANGELOG.md) |
| **Хост** | Linux с `binder`/`binderfs` в ядре, сессия Wayland, systemd |
| **Гость** | Android 13 (Waydroid / LineageOS 20), официальные каналы system/vendor |
| **Рантаймы** | `mesa` (стоковый Waydroid + патч-сет), `nvidia` (waydroid-nvidia + патч-сет) |
| **GPU-режимы** | `mesa`, `nvidia-prolapse`, `glibc-shim`, `venus` |
| **Данные** | версионированные TOML/JSON в `/var/lib/bdroid` и `~/.local/share/bdroid`; без SQL |
| **Модель безопасности** | Android-гость — привилегированный контейнер и **не** граница безопасности |

## За 30 секунд

```text
$ bdroid setup
$ bdroid create gaming                             # скачает образ, нужный рантайму
$ bdroid start gaming                             # контейнер + окно + ADB
$ bdroid adb install gaming app.apk
$ bdroid ls
gaming    running   shell    5555
$ bdroid stop gaming
```

Полный путь первого запуска: [Первый экземпляр](#первый-экземпляр).

## Рантаймы и GPU-режимы

Рантайм — это бандл, а не системный пакет: дерево Waydroid, патч-сет, Python-точка входа и
манифест с версией, возможностями, GPU-режимами и требуемыми образами.
`bdroid runtime install` добавляет бандл на хост; `runtime use` и `runtime rollback`
переключают один экземпляр, не трогая остальные. Стоковая установка Waydroid используется
как источник `system.img`/`vendor.img` во время `setup`; исполняемый рантайм blackdroid —
всегда собственное дерево.

Каталог по умолчанию — публичный релиз `blackdroid-runtimes`. `download` работает без root
и проверяет архив и внутренний `SHA256SUMS`; `install` — шаг rootd:

```sh
bdroid runtime list --available
bdroid runtime download blackdroid-nvidia-0.1.0
bdroid runtime install blackdroid-nvidia-0.1.0
bdroid runtime default blackdroid-nvidia-0.1.0
```

`--base-url` выбирает HTTPS-зеркало или локальный `file://` каталог; `bdroid runtime install
./bundle` остаётся полностью офлайн-путём.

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

`bdroid gpu` показывает, какой режим готов и чего не хватает каждому из остальных. Режимы
NVIDIA делят один vendor-образ и подготовленные корни, поэтому переключайте их для всего хоста:
`bdroid gpu switch nvidia-prolapse|glibc-shim|venus [--native-gl on|off]`. Команда сначала
останавливает все гости, обновляет базовый конфиг и каждый экземпляр NVIDIA, а запускать их
оставляет вам. Смешивать prolapse с glibc-shim/venus можно только с отдельными vendor-образами
на экземпляр; как продукт это ещё не сделано. Когда гость запущен, `bdroid gpu verify gaming`
спрашивает Android, какой рендерер он на самом деле загрузил и доходят ли его кадры до рабочего
стола; команда завершается с кодом 1, если проверка не прошла.
`bdroid bench gaming --seconds 10` снимает слой SurfaceFlinger приложения на переднем плане
и печатает перцентили кадров, jank относительно собственного периода игры, зависания и
покрытие замера. `bdroid trace gaming --seconds 10` делает тот же замер и сопоставляет каждый
рывок с `logcat -v monotonic`: ANR, сетевые таймауты, рекламные SDK, паузы, GC и остальное.
`bdroid crash gaming` печатает свежий нативный tombstone (сигнал, причина, верхний кадр) из
каталога данных экземпляра, а для Java-падений откатывается к гостевому crash-буферу;
`--package` фильтрует по приложению, включая подпроцессы. `bdroid health gaming` проверяет
процесс сессии, контейнер, свежесть composer, загрузку, IP, ADB, звуковой стек гостя и
сетевые слои; команда завершается с кодом 1 и перечисляет каждый отсутствующий сигнал.
`--repair` добавляет только недостающие per-bridge firewall-правила blackdroid (чужие
таблицы не трогает) и отказывается работать, если bridge или dnsmasq лежит.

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
| **Автопауза при вводе** | Пока в Android в фокусе текстовый редактор, биндинги приостановлены, а физическая клавиатура печатает в гостя; обзор FPS и синтезированные касания возвращаются после закрытия редактора. |
| **Контроллеры** | `SingleTap`, `RepeatTap`, `MultipleTap`, `Swipe`, `DirectionPad`, `Fire`, `Observation`, обзор `Fps`; `MouseCastSpell`, `PadCastSpell`, `CancelCast`; оси геймпада и кнопки `G-*`; `mouse_as_touch`. |
| **Редактор** | Кнопка keymap в боковой панели открывает модальный редактор с перетаскиванием: захват сочетаний, расстановка маркеров, правка default- и per-app-профилей, атомарное сохранение. |
| **HUD** | Прозрачный для ввода оверлей рисует только привязанные контролы с `overlay_opacity` (по умолчанию `0.5`). |
| **Лимиты** | 1 MiB на профиль, 512 маппингов, 16 384 px по каждой оси. |
| **CLI** | `bdroid keymap path`, `show`, `validate`, `init`; добавьте `--package <pkg>` для профиля приложения. |

### scrcpy-mask и XtMapper: что взято, что нет

| Проект | Что взято | Чем отличается здесь |
|---|---|---|
| [scrcpy-mask](https://github.com/AkiChASE/scrcpy-mask) | JSON `MappingConfig` и семантика контроллеров | blackdroid применяет маппинг внутри композитора гостя как `wl_touch`; ввод не ходит через ADB. Редактор, HUD и опрос профиля приложения — часть оболочки. |
| [XtMapper](https://github.com/Xtr126/XtMapper) | Референс поведения: 8-сторонние пады, гашение противоположных направлений, профили на приложение | ни кода, ни рантайм-зависимости; профили остаются JSON scrcpy-mask. |

## Архитектура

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

```text
crates/bdroid-core      домен, конфиг, правила образов/рантаймов, формат keymap
crates/bdroid-proto     типы JSON-RPC, единственный источник для клиентов
crates/bdroid-client    типизированный клиент для CLI и лаунчера
crates/bdroidd          демон пользователя: состояние, загрузки, надзор, ADB
crates/bdroid-rootd     сервис root: замкнутый набор операций
crates/bdroid-cli       bdroid
crates/bdroid-shell     композитор Smithay + рантайм keymap
crates/bdroid-panel     egui: боковая панель, HUD и редактор
crates/bdroid-pointer   помощник относительного указателя
apps/desktop            лаунчер на Tauri 2 + Vue 3
```

## Первый экземпляр

`bdroid start` — это обычный запуск: при необходимости поднять контейнер, дождаться загрузки
Android, запустить сессию рабочего стола и подключить ADB. Повторять безопасно.

```text
bdroid setup                                       # хост + рантайм под обнаруженный GPU; один раз
bdroid create gaming --scale fit --gpu-mode auto   # скачает нужный образу набор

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

`create` сам разрешает требование рантайма к образу и скачивает с установкой недостающий
набор, поэтому отдельный `bdroid image download` не нужен. Чтобы выбрать образ явно,
передайте `--image <id>` после его загрузки.

Одноразовые помощники: `bdroid gpu` (готовность рендереров), `bdroid library` (все рантаймы,
образы и трансляторы), `bdroid config` и `bdroid config instance gaming` (глобальные и
фактические настройки гостя), `bdroid keymap path gaming` (где лежит профиль),
`bdroid bugreport` (локальный архив диагностики — просмотрите перед отправкой).

## Шпаргалка CLI

| Задача | Команда |
|---|---|
| Запустить гостя | `bdroid start gaming` |
| Список работающих и остановленных | `bdroid ls` |
| Все привязки одного гостя | `bdroid info gaming` |
| Установить APK | `bdroid adb install gaming app.apk` |
| Открыть shell в госте | `bdroid adb shell gaming` |
| Снять экран | `bdroid adb screenshot gaming --out out.png` |
| Прочитать логи | `bdroid logs gaming --lines 50` |
| Проверить рендереры | `bdroid gpu` |
| Проверить рендерер гостя | `bdroid gpu verify gaming` |
| Замерить тайминги кадров | `bdroid bench gaming --seconds 10` |
| Разобрать рывки | `bdroid trace gaming --seconds 10` |
| Посмотреть последний краш | `bdroid crash gaming` |
| Проверить здоровье сессии | `bdroid health gaming` |
| Список рантаймов, образов и трансляторов | `bdroid library` |
| Найти профиль keymap | `bdroid keymap path gaming` |
| Собрать диагностику | `bdroid bugreport` |

## Требования

**Обязательно**

- Linux с ядром, дающим `binder`/`binderfs` (ядра Arch и Debian/Ubuntu дают)
- сессия Wayland — X11 не поддерживается — и systemd с пользовательским менеджером
- LXC с сетевыми примитивами, `python3`, `curl`, `unzip`, `adb`, `pkexec`, `busctl`
- фронтенд iptables: UFW или nft/iptables для прямых правил
- драйвер GPU с `/dev/dri/renderD*`
- место под `/var/lib/bdroid` для образов и данных гостей
- стоковый Waydroid как источник образов либо явно установленный набор

**Опционально — каждый пункт открывает ровно одну возможность**

- драйвер NVIDIA + хост-стек waydroid-nvidia → режимы рендеринга NVIDIA
- блобы трансляторов, скачанные по запросу → ARM-только приложения
- хост StatusNotifier и переключатель трея в настройках → значок в трее и закрытие в трей;
  переключатель по умолчанию выключен, в KDE хост есть, в GNOME нужно расширение
  AppIndicator/KStatusNotifierItem, а без хоста лаунчер остаётся оконным и закрытие
  завершает его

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
  Барьер для `1.0` — аудит безопасности.
- Окно рисует гостя в его фиксированном Android-разрешении: `stretch` искажает, `fit` даёт
  чёрные полосы. Разрешение Android за размером окна не следует.
- Смешанные GPU-корни, Mesa на AMD/Intel и собственный soak-раннер продукта — открытые задачи.
  Состояние по каждой функции: [`docs/status.md`](docs/status.md).

## FAQ

Короткие ответы на вопросы, которые возникают до первого гостя; полный список — в
[docs/faq.md](docs/faq.md).

| Вопрос | Ответ |
|---|---|
| [Это виртуальная машина?](docs/faq.md#is-this-a-vm) | Нет. Android работает в LXC-контейнере на ядре хоста; здесь нет QEMU и гостя KVM. |
| [Почему не стоковый Waydroid?](docs/faq.md#why-not-stock-waydroid) | Стоковый Waydroid — один контейнер. blackdroid добавляет жизненный цикл на гостя, откат рантайма, привязку образов, ADB на гостя, оконную оболочку и keymapping. |
| [Какой GPU проверен?](docs/faq.md#which-gpu-is-proven) | NVIDIA, десять гостей вживую. Для Mesa на AMD/Intel подтверждений на железе пока нет; `bdroid gpu` показывает, что готово. |
| [ADB пишет `unauthorized`?](docs/faq.md#adb-says-unauthorized) | Ключ подставляется до первой загрузки. Если гость загрузился раньше, остановите и запустите его ещё раз. |
| [Работает на X11?](docs/faq.md#does-it-run-on-x11) | Нет. Оболочка рассчитана на Wayland. |
| [Где мои данные?](docs/faq.md#where-is-my-data) | В `/var/lib/bdroid` и `~/.local/share/bdroid`; `bdroid uninstall` их сохраняет, `--purge` удаляет. |

## Документация

| | |
|---|---|
| [docs/index.md](docs/index.md) | карта всех документов и что из них генерируется, а что пишется руками |
| [docs/faq.md](docs/faq.md) | ответы про VM, GPU, ADB, X11, данные и файрвол |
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

Каждый Rust-крейт из `Cargo.lock` проверяется `cargo deny` по allow-списку в `deny.toml`;
исключения записаны в [THIRD_PARTY.md](THIRD_PARTY.md).

## Лицензия

GPL-3.0-or-later — см. [LICENSE](LICENSE). Перенесённый код, форматы и наш форк Smithay
перечислены в [THIRD_PARTY.md](THIRD_PARTY.md).

<div align="center">

<br/>

<sub>[Релизы][releases] · [Issues](https://github.com/hateoff0/blackdroid/issues) · [Журнал изменений](CHANGELOG.md) · [План](docs/roadmap.md) · [Наверх](#blackdroid)</sub>

<sub>GPL-3.0 © участники blackdroid</sub>

</div>

[ci]: https://github.com/hateoff0/blackdroid/actions/workflows/ci.yml
[releases]: https://github.com/hateoff0/blackdroid/releases/latest
[badge-ci]: https://img.shields.io/github/actions/workflow/status/hateoff0/blackdroid/ci.yml?style=for-the-badge&logo=githubactions&logoColor=white
[badge-release]: https://img.shields.io/github/v/release/hateoff0/blackdroid?style=for-the-badge&color=6366f1&logo=github&logoColor=white
[badge-license]: https://img.shields.io/badge/GPL--3.0-a855f7?style=for-the-badge
[badge-platform]: https://img.shields.io/badge/Linux-Wayland-22c55e?style=for-the-badge&logo=linux&logoColor=white
[badge-rust]: https://img.shields.io/badge/Rust-stable-ea580c?style=for-the-badge&logo=rust&logoColor=white
