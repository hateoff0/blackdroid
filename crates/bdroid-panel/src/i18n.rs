// SPDX-License-Identifier: GPL-3.0-or-later
//! The small string table shared by the sidebar and the keymap surfaces. The
//! launcher owns the global setting; the shell passes the resolved language.

use bdroid_core::Language;

const EN: &[(&str, &str)] = &[
    ("keymap", "Keymapping"),
    ("back", "Back"),
    ("home", "Home"),
    ("recents", "Recent apps"),
    ("overflow", "More buttons"),
    ("editor.title", "Keymap editor"),
    ("editor.close", "Close"),
    ("editor.profile", "Profile"),
    ("editor.default", "Default"),
    ("editor.active", "Active"),
    ("editor.new", "New"),
    ("editor.delete", "Delete"),
    ("editor.new_default", "Default profile"),
    ("editor.new_package", "App package"),
    ("editor.package_hint", "com.example.app"),
    (
        "editor.invalid_package",
        "Enter a valid Android package name.",
    ),
    ("editor.profile_exists", "This profile already exists."),
    ("editor.create", "Create"),
    ("editor.delete_profile", "Delete this profile?"),
    (
        "editor.delete_profile_hint",
        "The file is removed from disk.",
    ),
    ("editor.unsaved", "Unsaved changes"),
    ("editor.discard", "Discard changes?"),
    ("editor.discard_hint", "The draft is thrown away."),
    ("editor.discard_button", "Discard"),
    ("editor.stay", "Keep editing"),
    ("editor.save", "Save"),
    ("editor.cancel", "Cancel"),
    ("editor.opacity", "HUD opacity"),
    ("editor.palette", "Controllers"),
    (
        "editor.palette_hint",
        "Drag onto the screen, or click to place in the center.",
    ),
    (
        "editor.empty",
        "Select a controller on the screen or add one from the palette.",
    ),
    ("editor.binding", "Binding"),
    ("editor.bind", "Bind"),
    ("editor.clear", "Clear"),
    (
        "editor.capture",
        "Press keys or mouse buttons. Escape cancels.",
    ),
    ("editor.capturing", "Capturing"),
    ("editor.position", "Position"),
    ("editor.delete_mapping", "Delete controller"),
    ("editor.delete_mapping_confirm", "Delete this controller?"),
    ("editor.warnings", "Warnings"),
    ("editor.conflict", "The profile changed on disk."),
    ("editor.reload", "Reload"),
    ("editor.overwrite", "Overwrite"),
    ("editor.save_failed", "Cannot save the profile."),
    ("editor.read_only", "Read-only"),
    ("editor.preserved", "Preserved fields"),
    ("editor.up", "Up"),
    ("editor.down", "Down"),
    ("editor.left", "Left"),
    ("editor.right", "Right"),
    ("editor.axis", "Gamepad axis"),
    ("editor.mode", "Mode"),
    ("editor.release_mode", "Release"),
    ("editor.drag_radius", "Drag radius"),
    ("editor.cast_radius", "Cast radius"),
    ("editor.initial_duration", "Initial duration"),
    ("editor.max_offset", "Max offset"),
    ("editor.up_boost", "Up boost"),
    ("editor.sensitivity", "Sensitivity"),
    ("editor.acceleration", "Acceleration"),
    ("editor.knee", "Knee, px/s"),
    ("editor.max_radius", "Max radius"),
    ("editor.touch_mode", "Touch mode"),
    ("editor.pointer_mode", "Pointer"),
    ("editor.interaction", "Open/close interaction"),
    ("editor.recenter", "Recenter"),
    ("editor.note", "Note"),
    ("editor.scale", "Scale"),
    ("editor.no_direction", "Cast without a direction"),
    ("editor.block_pads", "Block direction pads"),
    ("editor.preserve_fps", "Keep FPS look"),
    ("editor.follow_fps", "Follow FPS motion"),
    ("editor.duration", "Duration, ms"),
    ("editor.interval", "Interval, ms"),
    ("editor.sync", "Hold while pressed"),
    ("editor.id", "ID"),
    ("editor.pointer_id", "Touch slot"),
    ("editor.center", "Center"),
    ("editor.items", "Taps"),
    ("editor.points", "Points"),
    ("editor.add_item", "Add tap"),
    ("editor.add_point", "Add point"),
    ("editor.remove", "Remove"),
    ("editor.none", "None"),
    ("editor.on_press", "On press"),
    ("editor.on_release", "On release"),
    ("editor.on_second_press", "On second press"),
    ("editor.touch", "Touch"),
    ("editor.mouse", "Mouse"),
    ("editor.single", "Single"),
    ("editor.dual", "Dual"),
    ("editor.open_only", "Open"),
    ("editor.open_close", "Open and close"),
    ("editor.kind.single_tap", "Single tap"),
    ("editor.kind.repeat_tap", "Repeat tap"),
    ("editor.kind.multiple_tap", "Multiple tap"),
    ("editor.kind.swipe", "Swipe"),
    ("editor.kind.direction_pad", "Direction pad"),
    ("editor.kind.mouse_cast", "Mouse cast"),
    ("editor.kind.pad_cast", "Pad cast"),
    ("editor.kind.cancel_cast", "Cancel cast"),
    ("editor.kind.fire", "Fire"),
    ("editor.kind.fps", "FPS look"),
    ("editor.kind.observation", "Observation"),
    ("editor.hud_hidden", "HUD is hidden at 0%."),
    (
        "editor.switch_discard",
        "Switch profiles and discard the draft?",
    ),
    (
        "editor.save_conflict",
        "Reload the disk copy or overwrite it?",
    ),
];

const RU: &[(&str, &str)] = &[
    ("keymap", "Клавиатура и мышь"),
    ("back", "Назад"),
    ("home", "Домой"),
    ("recents", "Недавние приложения"),
    ("overflow", "Ещё кнопки"),
    ("editor.title", "Редактор раскладки"),
    ("editor.close", "Закрыть"),
    ("editor.profile", "Профиль"),
    ("editor.default", "По умолчанию"),
    ("editor.active", "Активен"),
    ("editor.new", "Создать"),
    ("editor.delete", "Удалить"),
    ("editor.new_default", "Профиль по умолчанию"),
    ("editor.new_package", "Пакет приложения"),
    ("editor.package_hint", "com.example.app"),
    (
        "editor.invalid_package",
        "Введите корректное имя пакета Android.",
    ),
    ("editor.profile_exists", "Этот профиль уже существует."),
    ("editor.create", "Создать"),
    ("editor.delete_profile", "Удалить этот профиль?"),
    ("editor.delete_profile_hint", "Файл будет удалён с диска."),
    ("editor.unsaved", "Несохранённые изменения"),
    ("editor.discard", "Отменить изменения?"),
    ("editor.discard_hint", "Черновик будет потерян."),
    ("editor.discard_button", "Отменить"),
    ("editor.stay", "Продолжить"),
    ("editor.save", "Сохранить"),
    ("editor.cancel", "Отмена"),
    ("editor.opacity", "Прозрачность HUD"),
    ("editor.palette", "Контроллеры"),
    (
        "editor.palette_hint",
        "Перетащите на экран или нажмите, чтобы добавить в центр.",
    ),
    (
        "editor.empty",
        "Выберите контроллер на экране или добавьте из палитры.",
    ),
    ("editor.binding", "Привязка"),
    ("editor.bind", "Захват"),
    ("editor.clear", "Очистить"),
    (
        "editor.capture",
        "Нажмите клавиши или кнопки мыши. Escape отменяет.",
    ),
    ("editor.capturing", "Захват"),
    ("editor.position", "Позиция"),
    ("editor.delete_mapping", "Удалить контроллер"),
    ("editor.delete_mapping_confirm", "Удалить этот контроллер?"),
    ("editor.warnings", "Предупреждения"),
    ("editor.conflict", "Профиль изменился на диске."),
    ("editor.reload", "Перезагрузить"),
    ("editor.overwrite", "Перезаписать"),
    ("editor.save_failed", "Не удалось сохранить профиль."),
    ("editor.read_only", "Только чтение"),
    ("editor.preserved", "Сохранённые поля"),
    ("editor.up", "Вверх"),
    ("editor.down", "Вниз"),
    ("editor.left", "Влево"),
    ("editor.right", "Вправо"),
    ("editor.axis", "Ось геймпада"),
    ("editor.mode", "Режим"),
    ("editor.release_mode", "Отпускание"),
    ("editor.drag_radius", "Радиус перетаскивания"),
    ("editor.cast_radius", "Радиус каста"),
    ("editor.initial_duration", "Начальная длительность"),
    ("editor.max_offset", "Макс. смещение"),
    ("editor.up_boost", "Ускорение вверх"),
    ("editor.sensitivity", "Чувствительность"),
    ("editor.acceleration", "Ускорение"),
    ("editor.knee", "Порог, px/s"),
    ("editor.max_radius", "Макс. радиус"),
    ("editor.touch_mode", "Режим касания"),
    ("editor.pointer_mode", "Указатель"),
    ("editor.interaction", "Взаимодействие открыть/закрыть"),
    ("editor.recenter", "Центрирование"),
    ("editor.note", "Заметка"),
    ("editor.scale", "Масштаб"),
    ("editor.no_direction", "Каст без направления"),
    ("editor.block_pads", "Блокировать direction pad"),
    ("editor.preserve_fps", "Сохранять FPS-обзор"),
    ("editor.follow_fps", "Следовать за FPS-обзором"),
    ("editor.duration", "Длительность, мс"),
    ("editor.interval", "Интервал, мс"),
    ("editor.sync", "Удерживать при нажатии"),
    ("editor.id", "ID"),
    ("editor.pointer_id", "Слот касания"),
    ("editor.center", "Центр"),
    ("editor.items", "Нажатия"),
    ("editor.points", "Точки"),
    ("editor.add_item", "Добавить нажатие"),
    ("editor.add_point", "Добавить точку"),
    ("editor.remove", "Удалить"),
    ("editor.none", "Нет"),
    ("editor.on_press", "При нажатии"),
    ("editor.on_release", "При отпускании"),
    ("editor.on_second_press", "При втором нажатии"),
    ("editor.touch", "Касание"),
    ("editor.mouse", "Мышь"),
    ("editor.single", "Одинарное"),
    ("editor.dual", "Двойное"),
    ("editor.open_only", "Открыть"),
    ("editor.open_close", "Открыть и закрыть"),
    ("editor.kind.single_tap", "Одинарное нажатие"),
    ("editor.kind.repeat_tap", "Повторяющееся нажатие"),
    ("editor.kind.multiple_tap", "Множественное нажатие"),
    ("editor.kind.swipe", "Свайп"),
    ("editor.kind.direction_pad", "Direction pad"),
    ("editor.kind.mouse_cast", "Каст мышью"),
    ("editor.kind.pad_cast", "Каст с пада"),
    ("editor.kind.cancel_cast", "Отмена каста"),
    ("editor.kind.fire", "Огонь"),
    ("editor.kind.fps", "FPS-обзор"),
    ("editor.kind.observation", "Обзор"),
    ("editor.hud_hidden", "HUD скрыт при 0%."),
    (
        "editor.switch_discard",
        "Переключить профиль и отменить черновик?",
    ),
    (
        "editor.save_conflict",
        "Перезагрузить копию с диска или перезаписать?",
    ),
];

/// English is the fallback, so a missing Russian line never shows a raw key.
pub fn t(language: Language, key: &str) -> &'static str {
    let table = match language {
        Language::Ru => RU,
        Language::En | Language::System => EN,
    };
    table
        .iter()
        .find(|(name, _)| *name == key)
        .map(|(_, text)| *text)
        .or_else(|| {
            EN.iter()
                .find(|(name, _)| *name == key)
                .map(|(_, text)| *text)
        })
        .unwrap_or("")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_english_key_has_a_russian_translation() {
        for (key, _) in EN {
            assert!(
                RU.iter().any(|(name, _)| name == key),
                "missing Russian translation: {key}"
            );
        }
    }

    #[test]
    fn keys_are_unique() {
        let mut keys = EN.iter().map(|(key, _)| *key).collect::<Vec<_>>();
        let count = keys.len();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), count);
    }
}
