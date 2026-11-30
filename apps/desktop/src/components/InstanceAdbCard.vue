<script setup lang="ts">
import { ref } from "vue";
import { Check, Copy, Loader2 } from "@lucide/vue";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { errorText, rpc } from "@/api/daemon";
import type { AdbResult, InstanceLiveStatus } from "@/api/generated";
import { useSettingsStore } from "@/stores/settings";
import { useToastStore } from "@/stores/toasts";

const props = defineProps<{
  id: string;
  status: InstanceLiveStatus | null;
  running: boolean;
}>();
const emit = defineEmits<{ changed: [] }>();

const settings = useSettingsStore();
const toasts = useToastStore();

const serialCopied = ref(false);

async function copySerial(): Promise<void> {
  const serial = props.status?.adb_serial;
  if (!serial) return;
  try {
    await navigator.clipboard.writeText(serial);
    serialCopied.value = true;
    setTimeout(() => (serialCopied.value = false), 1500);
  } catch (reason) {
    toasts.push(errorText(reason));
  }
}

const adbBusy = ref(false);

async function connectAdb(): Promise<void> {
  if (adbBusy.value) return;
  adbBusy.value = true;
  try {
    // Same repair as the CLI: bring the instance's ADB server up, then attach.
    await rpc<AdbResult>("adb.start", { name: props.id });
    const result = await rpc<AdbResult>("adb.connect", { name: props.id });
    toasts.push(settings.t("instance.adb.connected", { state: result.state }));
  } catch (reason) {
    toasts.push(errorText(reason));
  } finally {
    adbBusy.value = false;
    emit("changed");
  }
}

async function stopAdb(): Promise<void> {
  if (adbBusy.value) return;
  adbBusy.value = true;
  try {
    await rpc<AdbResult>("adb.stop", { name: props.id });
  } catch (reason) {
    toasts.push(errorText(reason));
  } finally {
    adbBusy.value = false;
    emit("changed");
  }
}
</script>

<template>
  <Card size="sm">
    <CardHeader>
      <CardTitle>{{ settings.t("instance.section.adb") }}</CardTitle>
    </CardHeader>
    <CardContent class="space-y-2.5">
      <div class="flex items-center justify-between gap-3">
        <span class="text-muted-foreground">{{ settings.t("instance.field.adbPort") }}</span>
        <Button
          v-if="running && status && !status.adb_port"
          size="sm"
          variant="outline"
          class="h-6 px-2 text-xs"
          :disabled="adbBusy"
          @click="void connectAdb()"
        >
          <Loader2 v-if="adbBusy" class="size-3 animate-spin" />
          {{ settings.t("instance.adb.connect") }}
        </Button>
        <div v-else class="flex items-center gap-1.5">
          <span class="font-mono text-xs">{{ status?.adb_port || "—" }}</span>
          <Button
            v-if="status?.adb_port"
            size="sm"
            variant="ghost"
            class="h-6 px-2 text-xs"
            :disabled="adbBusy"
            :title="settings.t('instance.adb.stopHint')"
            :aria-label="settings.t('instance.adb.stopHint')"
            @click="void stopAdb()"
          >
            <Loader2 v-if="adbBusy" class="size-3 animate-spin" />
            {{ settings.t("instance.adb.stop") }}
          </Button>
        </div>
      </div>
      <div class="flex items-center justify-between gap-3">
        <span class="text-muted-foreground">{{ settings.t("instance.field.adbIp") }}</span>
        <span class="font-mono text-xs">{{ status?.adb_ip ?? "—" }}</span>
      </div>
      <div class="flex items-center justify-between gap-3">
        <span class="text-muted-foreground">{{ settings.t("instance.field.serial") }}</span>
        <div class="flex min-w-0 items-center gap-1.5">
          <span class="truncate font-mono text-xs">{{ status?.adb_serial ?? "—" }}</span>
          <Button
            v-if="status?.adb_serial"
            size="icon-sm"
            variant="ghost"
            class="size-6 shrink-0"
            :aria-label="settings.t('common.copy')"
            @click="copySerial"
          >
            <Check v-if="serialCopied" class="size-3" />
            <Copy v-else class="size-3" />
          </Button>
        </div>
      </div>
    </CardContent>
  </Card>
</template>
