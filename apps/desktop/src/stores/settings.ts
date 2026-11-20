import { computed, ref, watch } from "vue";
import { defineStore } from "pinia";
import { usePreferredDark } from "@vueuse/core";
import { translate, type Locale, type MessageKey, type Params, type PluralKey } from "@/lib/i18n";

export type Theme = "system" | "light" | "dark";
export type Language = "system" | "en" | "ru";

const THEME_KEY = "bdroid.theme";
const LANGUAGE_KEY = "bdroid.language";
const WINDOW_KEY = "bdroid.remember-window";
const SIDEBAR_WIDTH_KEY = "bdroid.sidebar-width";
const SIDEBAR_COLLAPSED_KEY = "bdroid.sidebar-collapsed";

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

export const useSettingsStore = defineStore("settings", () => {
  const theme = ref<Theme>(stored(THEME_KEY, ["system", "light", "dark"], "system"));
  const language = ref<Language>(stored(LANGUAGE_KEY, ["system", "en", "ru"], "system"));
  const rememberWindow = ref(localStorage.getItem(WINDOW_KEY) !== "0");
  const sidebarWidth = ref(clampWidth(Number(localStorage.getItem(SIDEBAR_WIDTH_KEY)) || 224));
  const sidebarCollapsed = ref(localStorage.getItem(SIDEBAR_COLLAPSED_KEY) === "1");

  const preferredDark = usePreferredDark();
  const dark = computed(() => {
    if (theme.value === "system") return preferredDark.value;
    return theme.value === "dark";
  });

  const locale = computed<Locale>(() => {
    if (language.value !== "system") return language.value;
    return navigator.language.toLowerCase().startsWith("ru") ? "ru" : "en";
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
  watch(language, (value) => localStorage.setItem(LANGUAGE_KEY, value));
  watch(rememberWindow, (value) => localStorage.setItem(WINDOW_KEY, value ? "1" : "0"));
  watch(sidebarWidth, (value) => localStorage.setItem(SIDEBAR_WIDTH_KEY, String(value)));
  watch(sidebarCollapsed, (value) => localStorage.setItem(SIDEBAR_COLLAPSED_KEY, value ? "1" : "0"));

  return {
    theme,
    language,
    rememberWindow,
    sidebarWidth,
    sidebarCollapsed,
    locale,
    t,
  };
});
