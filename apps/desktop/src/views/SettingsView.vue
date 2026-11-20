<script setup lang="ts">
import { onMounted, ref } from "vue";
import { isTauri } from "@tauri-apps/api/core";
import { getVersion } from "@tauri-apps/api/app";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { Label } from "@/components/ui/label";
import { Switch } from "@/components/ui/switch";
import { useDaemonStore } from "@/stores/daemon";
import { useSettingsStore, type Language, type Theme } from "@/stores/settings";

const settings = useSettingsStore();
const daemon = useDaemonStore();
const version = ref("—");

const themes: Theme[] = ["system", "light", "dark"];
const languages: Language[] = ["system", "en", "ru"];

function themeLabel(value: Theme): string {
  return settings.t(`settings.theme.${value}`);
}

function languageLabel(value: Language): string {
  return settings.t(`settings.language.${value}`);
}

onMounted(async () => {
  void daemon.refresh();
  if (!isTauri()) return;
  version.value = await getVersion();
});
</script>

<template>
  <section class="mx-auto max-w-2xl space-y-5">
    <header>
      <h1 class="text-2xl font-semibold tracking-tight">{{ settings.t("settings.title") }}</h1>
      <p class="mt-1 text-sm text-muted-foreground">{{ settings.t("settings.subtitle") }}</p>
    </header>

    <Card size="sm">
      <CardHeader>
        <CardTitle>{{ settings.t("settings.appearance") }}</CardTitle>
      </CardHeader>
      <CardContent class="space-y-4">
        <div class="flex flex-wrap items-center justify-between gap-3">
          <Label>{{ settings.t("settings.theme") }}</Label>
          <div class="flex items-center gap-0.5 rounded-md bg-muted p-0.5">
            <button
              v-for="value in themes"
              :key="value"
              type="button"
              class="rounded px-2.5 py-1 text-sm"
              :class="settings.theme === value ? 'bg-background shadow-xs' : 'text-muted-foreground hover:text-foreground'"
              @click="settings.theme = value"
            >
              {{ themeLabel(value) }}
            </button>
          </div>
        </div>

        <div class="flex flex-wrap items-center justify-between gap-3">
          <Label>{{ settings.t("settings.language") }}</Label>
          <div class="flex items-center gap-0.5 rounded-md bg-muted p-0.5">
            <button
              v-for="value in languages"
              :key="value"
              type="button"
              class="rounded px-2.5 py-1 text-sm"
              :class="settings.language === value ? 'bg-background shadow-xs' : 'text-muted-foreground hover:text-foreground'"
              @click="settings.language = value"
            >
              {{ languageLabel(value) }}
            </button>
          </div>
        </div>
      </CardContent>
    </Card>

    <Card size="sm">
      <CardHeader>
        <CardTitle>{{ settings.t("settings.window") }}</CardTitle>
      </CardHeader>
      <CardContent>
        <div class="flex items-start justify-between gap-4">
          <div>
            <Label for="remember-window">{{ settings.t("settings.remember") }}</Label>
            <p class="mt-1 text-xs text-muted-foreground">{{ settings.t("settings.rememberHint") }}</p>
          </div>
          <Switch id="remember-window" v-model="settings.rememberWindow" />
        </div>
      </CardContent>
    </Card>

    <Card size="sm">
      <CardHeader>
        <CardTitle>{{ settings.t("settings.about") }}</CardTitle>
      </CardHeader>
      <CardContent class="space-y-2.5 text-sm">
        <div class="flex items-center justify-between gap-3">
          <span class="text-muted-foreground">{{ settings.t("settings.version") }}</span>
          <span class="font-mono text-xs">{{ version }}</span>
        </div>
        <div class="flex items-center justify-between gap-3">
          <span class="text-muted-foreground">{{ settings.t("doctor.daemon") }}</span>
          <span class="font-mono text-xs">{{ daemon.daemon?.version ?? "—" }}</span>
        </div>
        <div class="flex items-center justify-between gap-3">
          <span class="text-muted-foreground">{{ settings.t("doctor.socket") }}</span>
          <span class="truncate font-mono text-xs text-muted-foreground">$XDG_RUNTIME_DIR/bdroid/bdroidd.sock</span>
        </div>
      </CardContent>
    </Card>

    <Card size="sm">
      <CardHeader>
        <CardTitle>{{ settings.t("settings.shortcuts") }}</CardTitle>
      </CardHeader>
      <CardContent class="space-y-2.5 text-sm">
        <div class="flex items-center justify-between gap-3">
          <span class="text-muted-foreground">{{ settings.t("settings.shortcut.palette") }}</span>
          <kbd class="rounded border bg-muted px-1.5 py-0.5 font-mono text-xs">Ctrl K</kbd>
        </div>
        <div class="flex items-center justify-between gap-3">
          <span class="text-muted-foreground">{{ settings.t("settings.shortcut.create") }}</span>
          <kbd class="rounded border bg-muted px-1.5 py-0.5 font-mono text-xs">Ctrl N</kbd>
        </div>
      </CardContent>
    </Card>
  </section>
</template>
