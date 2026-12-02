import { computed, ref, watch } from "vue";
import { defineStore } from "pinia";
import { invoke, isTauri } from "@tauri-apps/api/core";
import { usePreferredDark } from "@vueuse/core";
import { errorText } from "@/api/daemon";
import { translate, type Locale, type MessageKey, type Params, type PluralKey } from "@/lib/i18n";
import { useToastStore } from "@/stores/toasts";

export type Theme = "system" | "light" | "dark";
export type Language = "system" | "en" | "ru";

const THEME_KEY = "bdroid.theme";
/// Launch cache only: `config.toml` is the source of truth for the language.
const LANGUAGE_KEY = "bdroid.language";
const WINDOW_KEY = "bdroid.remember-window";
const SIDEBAR_WIDTH_KEY = "bdroid.sidebar-width";
const SIDEBAR_COLLAPSED_KEY = "bdroid.sidebar-collapsed";
const AUTO_UPDATE_KEY = "bdroid.auto-update-check";

const SIDEBAR_MIN = 180;
const SIDEBAR_MAX = 360;

function clampWidth(value: number): number {
  return Math.min(SIDEBAR_MAX, Math.max(SIDEBAR_MIN, value));
}

export const clampSidebarWidth = clampWidth;

function stored<T extends string>(key: string, allowed: readonly T[], fallback: T): T {
  const value = localStorage.getItem(key);
  return allowed.includes(value as T) ? (value as T) : fallback;
}

function isLanguage(value: string): value is Language {
  return value === "system" || value === "en" || value === "ru";
}

function isLocale(value: string): value is Locale {
  return value === "en" || value === "ru";
}

export const useSettingsStore = defineStore("settings", () => {
  const theme = ref<Theme>(stored(THEME_KEY, ["system", "light", "dark"], "system"));
  const language = ref<Language>(stored(LANGUAGE_KEY, ["system", "en", "ru"], "system"));
  const rememberWindow = ref(localStorage.getItem(WINDOW_KEY) !== "0");
  const sidebarWidth = ref(clampWidth(Number(localStorage.getItem(SIDEBAR_WIDTH_KEY)) || 224));
  const sidebarCollapsed = ref(localStorage.getItem(SIDEBAR_COLLAPSED_KEY) === "1");
  const autoUpdateCheck = ref(localStorage.getItem(AUTO_UPDATE_KEY) !== "0");

  const preferredDark = usePreferredDark();
  const dark = computed(() => {
    if (theme.value === "system") return preferredDark.value;
    return theme.value === "dark";
  });

  /// `system` is resolved by bdroid-core so the launcher and every shell window
  /// agree even when the webview locale differs from the process locale.
  const resolvedLanguage = ref<Locale>(
    navigator.language.toLowerCase().startsWith("ru") ? "ru" : "en",
  );
  let applyingLanguage = false;

  async function refreshLanguage(): Promise<void> {
    if (!isTauri()) return;
    try {
      const [raw, resolved] = await invoke<[string, string]>("language");
      if (!isLanguage(raw) || !isLocale(resolved)) return;
      applyingLanguage = true;
      language.value = raw;
      resolvedLanguage.value = resolved;
      applyingLanguage = false;
    } catch (reason) {
      console.error("cannot read the shared language", reason);
    }
  }

  const locale = computed<Locale>(() => {
    if (language.value !== "system") return language.value;
    return resolvedLanguage.value;
  });

  function t(key: MessageKey | PluralKey, params?: Params): string {
    return translate(locale.value, key, params);
  }

  watch(
    dark,
    (value) => document.documentElement.classList.toggle("dark", value),
    { immediate: true },
  );
  watch(theme, (value) => localStorage.setItem(THEME_KEY, value));
  watch(language, (value) => {
    localStorage.setItem(LANGUAGE_KEY, value);
    if (applyingLanguage || !isTauri()) return;
    void invoke("config_set", { key: "user.language", value }).catch((reason) => {
      useToastStore().push(errorText(reason));
    });
  });
  watch(rememberWindow, (value) => localStorage.setItem(WINDOW_KEY, value ? "1" : "0"));
  watch(sidebarWidth, (value) => localStorage.setItem(SIDEBAR_WIDTH_KEY, String(value)));
  watch(sidebarCollapsed, (value) => localStorage.setItem(SIDEBAR_COLLAPSED_KEY, value ? "1" : "0"));
  watch(autoUpdateCheck, (value) => localStorage.setItem(AUTO_UPDATE_KEY, value ? "1" : "0"));

  if (isTauri()) {
    // The CLI can change `config.toml` while the launcher is open.
    void refreshLanguage();
    window.addEventListener("focus", () => void refreshLanguage());
  }

  return {
    theme,
    language,
    locale,
    refreshLanguage,
    rememberWindow,
    sidebarWidth,
    sidebarCollapsed,
    autoUpdateCheck,
    t,
  };
});
