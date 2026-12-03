<script setup lang="ts">
import { nextTick, onBeforeUnmount, ref } from "vue";
import { ChevronRight, Copy, RefreshCw } from "@lucide/vue";
import { Channel, invoke, isTauri } from "@tauri-apps/api/core";
import { Button } from "@/components/ui/button";
import { errorText } from "@/api/daemon";
import type { LogTailResult } from "@/api/generated";
import { useSettingsStore } from "@/stores/settings";
import { useToastStore } from "@/stores/toasts";

const props = defineProps<{ id: string }>();

const settings = useSettingsStore();
const toasts = useToastStore();

type LogEvent =
  | { kind: "log.snapshot"; result: LogTailResult }
  | { kind: "log.line"; line: string }
  | { kind: "disconnected" }
  | { kind: "error"; message: string };

const logs = ref<LogTailResult | null>(null);
const logsShell = ref(false);
const logsLoading = ref(false);
const logsError = ref<string | null>(null);
const logsBox = ref<HTMLElement | null>(null);
const logsChannel = ref<Channel<LogEvent> | null>(null);
// A new stream gets a new generation; lines from a replaced one are ignored.
let generation = 0;

function atBottom(): boolean {
  const box = logsBox.value;
  return !box || box.scrollHeight - box.scrollTop - box.clientHeight <= 24;
}

function scrollToBottom(): void {
  void nextTick(() => {
    if (logsBox.value) logsBox.value.scrollTop = logsBox.value.scrollHeight;
  });
}

async function loadLogs(): Promise<void> {
  if (!isTauri()) return;
  const mine = ++generation;
  logsLoading.value = true;
  logsError.value = null;
  const channel = new Channel<LogEvent>();
  channel.onmessage = (event) => {
    if (mine !== generation) return;
    if (event.kind === "log.snapshot") {
      logs.value = event.result;
      logsLoading.value = false;
      scrollToBottom();
    } else if (event.kind === "log.line") {
      if (!logs.value) return;
      const pinned = atBottom();
      logs.value.lines.push(event.line);
      if (logs.value.lines.length > 500) {
        logs.value.lines.splice(0, logs.value.lines.length - 500);
      }
      if (pinned) scrollToBottom();
    } else {
      logsLoading.value = false;
      if (event.kind === "error") logsError.value = event.message;
    }
  };
  logsChannel.value = channel;
  try {
    await invoke("subscribe_logs", {
      name: props.id,
      rootd: false,
      shell: logsShell.value,
      lines: 300,
      events: channel,
    });
  } catch (reason) {
    if (mine === generation) {
      logsLoading.value = false;
      logsError.value = errorText(reason);
    }
  }
}

function onToggle(event: Event): void {
  if ((event.target as HTMLDetailsElement).open) {
    void loadLogs();
  } else {
    generation += 1;
    logsChannel.value = null;
  }
}

onBeforeUnmount(() => {
  generation += 1;
  logsChannel.value = null;
});

async function copyLogs(): Promise<void> {
  if (!logs.value) return;
  try {
    await navigator.clipboard.writeText(logs.value.lines.join("\n"));
    toasts.push(settings.t("common.copied"));
  } catch (reason) {
    toasts.push(errorText(reason));
  }
}
</script>

<template>
  <details class="group rounded-xl border bg-card" @toggle="onToggle">
    <summary class="flex cursor-pointer list-none items-center gap-2 px-4 py-3 text-sm font-medium [&::-webkit-details-marker]:hidden">
      <ChevronRight class="size-4 shrink-0 text-muted-foreground transition-transform group-open:rotate-90" />
      {{ settings.t("instance.section.logs") }}
      <span class="font-normal text-muted-foreground">
        · {{ logsShell ? settings.t("instance.logs.shell") : settings.t("instance.logs.session") }}
      </span>
    </summary>
    <div class="space-y-2 px-4 pb-4">
      <div class="flex flex-wrap items-center gap-1.5">
        <div class="flex items-center gap-0.5 rounded-md bg-muted p-0.5" role="group" :aria-label="settings.t('instance.section.logs')">
          <Button
            size="sm"
            variant="ghost"
            class="h-7 px-2 text-xs"
            :class="!logsShell && 'bg-background text-foreground shadow-xs'"
            :aria-pressed="!logsShell"
            :disabled="logsLoading"
            @click="logsShell = false; void loadLogs()"
          >
            {{ settings.t("instance.logs.session") }}
          </Button>
          <Button
            size="sm"
            variant="ghost"
            class="h-7 px-2 text-xs"
            :class="logsShell && 'bg-background text-foreground shadow-xs'"
            :aria-pressed="logsShell"
            :disabled="logsLoading"
            @click="logsShell = true; void loadLogs()"
          >
            {{ settings.t("instance.logs.shell") }}
          </Button>
        </div>
        <Button
          size="icon-sm"
          variant="ghost"
          class="size-7"
          :aria-label="settings.t('instance.logs.refresh')"
          :disabled="logsLoading"
          @click="void loadLogs()"
        >
          <RefreshCw class="size-3.5" :class="logsLoading && 'animate-spin'" />
        </Button>
        <Button
          v-if="logs?.lines.length"
          size="icon-sm"
          variant="ghost"
          class="size-7"
          :aria-label="settings.t('common.copy')"
          @click="void copyLogs()"
        >
          <Copy class="size-3.5" />
        </Button>
        <span v-if="logs" class="ml-auto truncate font-mono text-[10px] text-muted-foreground">
          {{ logs.path }}
        </span>
      </div>
      <p v-if="logsError" class="text-sm text-destructive">{{ logsError }}</p>
      <pre
        v-else-if="logs"
        ref="logsBox"
        class="max-h-64 overflow-auto whitespace-pre-wrap rounded-lg bg-background p-3 font-mono text-[11px] leading-relaxed"
      >{{ logs.lines.join("\n") || settings.t("instance.logs.empty") }}</pre>
      <p v-else-if="logsLoading" class="text-sm text-muted-foreground">
        {{ settings.t("common.loading") }}
      </p>
      <p v-if="logs?.truncated" class="text-[11px] text-muted-foreground">
        {{ settings.t("instance.logs.truncated") }}
      </p>
    </div>
  </details>
</template>
