<script setup lang="ts">
import { ref } from "vue";
import { ChevronRight, Loader2, PackagePlus, RefreshCw, Trash2 } from "@lucide/vue";
import ConfirmDialog from "@/components/ConfirmDialog.vue";
import { Button } from "@/components/ui/button";
import { errorText, rpc } from "@/api/daemon";
import { listApps } from "@/lib/instance-apps";
import { stageFile, stageFileCleanup } from "@/lib/stage-file";
import { useSettingsStore } from "@/stores/settings";
import { useToastStore } from "@/stores/toasts";

const props = defineProps<{ id: string }>();

const settings = useSettingsStore();
const toasts = useToastStore();

const apps = ref<string[] | null>(null);
const appsLoading = ref(false);
const appsError = ref<string | null>(null);
const pendingUninstall = ref<string | null>(null);
const uninstallBusy = ref(false);
const apkInput = ref<HTMLInputElement | null>(null);
const apkBusy = ref(false);

async function loadApps(): Promise<void> {
  if (appsLoading.value) return;
  appsLoading.value = true;
  try {
    const result = await listApps(props.id);
    if (result.failed) {
      appsError.value = settings.t("instance.apps.failed");
    } else {
      apps.value = result.apps;
      appsError.value = null;
    }
  } catch (reason) {
    appsError.value = errorText(reason);
  } finally {
    appsLoading.value = false;
  }
}

function onToggle(event: Event): void {
  if ((event.target as HTMLDetailsElement).open && !apps.value) void loadApps();
}

function pickApk(): void {
  apkInput.value?.click();
}

async function onApkPicked(event: Event): Promise<void> {
  const input = event.target as HTMLInputElement;
  const file = input.files?.[0];
  input.value = "";
  if (!file || apkBusy.value) return;
  apkBusy.value = true;
  let staged: string | null = null;
  try {
    staged = await stageFile(file);
    const result = await rpc<{ state: string; output?: string | null }>("adb.install", { name: props.id, apk: staged });
    if (result.state !== "installed") {
      throw new Error(result.output?.trim() || settings.t("instance.apps.installFailed"));
    }
    toasts.push(settings.t("instance.apps.installed", { file: file.name }));
    await loadApps();
  } catch (reason) {
    toasts.push(errorText(reason));
  } finally {
    apkBusy.value = false;
    if (staged) await stageFileCleanup(staged);
  }
}

async function confirmUninstall(): Promise<void> {
  const pkg = pendingUninstall.value;
  pendingUninstall.value = null;
  if (!pkg || uninstallBusy.value) return;
  uninstallBusy.value = true;
  try {
    const result = await rpc<{ state: string; output?: string | null }>("adb.uninstall", { name: props.id, package: pkg });
    if (result.state !== "uninstalled") {
      throw new Error(result.output?.trim() || settings.t("instance.apps.uninstallFailed", { pkg }));
    }
    toasts.push(settings.t("instance.apps.uninstalled", { pkg }));
    if (apps.value) apps.value = apps.value.filter((entry) => entry !== pkg);
  } catch (reason) {
    toasts.push(errorText(reason));
  } finally {
    uninstallBusy.value = false;
  }
}
</script>

<template>
  <details class="group rounded-xl border bg-card" @toggle="onToggle">
    <summary class="flex cursor-pointer list-none items-center gap-2 px-4 py-3 text-sm font-medium [&::-webkit-details-marker]:hidden">
      <ChevronRight class="size-4 shrink-0 text-muted-foreground transition-transform group-open:rotate-90" />
      {{ settings.t("instance.apps.title") }}
      <span v-if="apps" class="font-normal text-muted-foreground">· {{ apps.length }}</span>
      <span class="font-normal text-muted-foreground">· {{ settings.t("instance.apps.hint") }}</span>
    </summary>
    <div class="space-y-2 px-4 pb-4">
      <div class="flex flex-wrap gap-2">
        <Button
          size="sm"
          variant="outline"
          class="h-7 px-2 text-xs"
          :disabled="apkBusy"
          @click="pickApk"
        >
          <Loader2 v-if="apkBusy" class="size-3.5 animate-spin" />
          <PackagePlus v-else class="size-3.5" />
          {{ settings.t("instance.apps.install") }}
        </Button>
        <Button
          size="sm"
          variant="ghost"
          class="h-7 px-2 text-xs"
          :disabled="appsLoading"
          @click="void loadApps()"
        >
          <RefreshCw class="size-3.5" :class="appsLoading && 'animate-spin'" />
          {{ settings.t("instance.apps.refresh") }}
        </Button>
      </div>
      <input
        ref="apkInput"
        type="file"
        accept=".apk,application/vnd.android.package-archive"
        class="hidden"
        @change="onApkPicked"
      />
      <p v-if="appsError" class="text-sm text-destructive">{{ appsError }}</p>
      <p v-else-if="apps && !apps.length" class="text-sm text-muted-foreground">
        {{ settings.t("instance.apps.empty") }}
      </p>
      <ul v-else-if="apps" class="divide-y">
        <li v-for="pkg in apps" :key="pkg" class="flex items-center gap-3 py-1.5">
          <span class="min-w-0 flex-1 truncate font-mono text-xs">{{ pkg }}</span>
          <Button
            size="icon-sm"
            variant="ghost"
            class="size-7 shrink-0 text-muted-foreground hover:text-destructive"
            :disabled="uninstallBusy"
            :aria-label="settings.t('instance.apps.uninstall')"
            @click="pendingUninstall = pkg"
          >
            <Trash2 class="size-3.5" />
          </Button>
        </li>
      </ul>
    </div>
  </details>

  <ConfirmDialog
    :open="!!pendingUninstall"
    :title="settings.t('instance.apps.uninstall.title', { pkg: pendingUninstall ?? '' })"
    :description="settings.t('instance.apps.uninstall.body')"
    :confirm-label="settings.t('instance.apps.uninstall')"
    destructive
    @update:open="pendingUninstall = null"
    @confirm="confirmUninstall"
  />
</template>
