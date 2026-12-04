<script setup lang="ts">
import { AlertTriangle, ChevronRight, Cpu, Loader2, Monitor, Sparkles } from "@lucide/vue";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardFooter, CardHeader, CardTitle } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Switch } from "@/components/ui/switch";
import type { AdvancedSettings } from "@/lib/advanced-settings";
import { memoryMax, memoryMin } from "@/lib/instance-settings";
import { useSettingsStore } from "@/stores/settings";

const props = defineProps<{
  advanced: AdvancedSettings;
  canEdit: boolean;
  stoppedOrBroken: boolean;
}>();
const emit = defineEmits<{ apply: []; reset: [] }>();

const settings = useSettingsStore();
const gpuModeOptions = ["mesa", "nvidia-prolapse", "glibc-shim", "venus"] as const;
const {
  densityPresets,
  refreshPresets,
  memoryStep,
  cpuMax,
  adv,
  advGpu,
  advNativeGl,
  advAdb,
  advDirty,
  applying,
  advProblems,
  advMark,
  setAdvNumber,
  clearAdv,
  setResolution,
  resolutionActive,
  portrait,
  resolutionPresets,
  setPortrait,
  setMemoryLimit,
  setMemoryHigh,
  setCpu,
  onRangeInput,
  memoryGiB,
  memoryLimitSlider,
  memoryHighSlider,
  cpuSlider,
} = props.advanced;
</script>

<template>
  <Card size="sm">
    <CardHeader>
      <div class="flex flex-wrap items-center justify-between gap-2">
        <CardTitle>{{ settings.t("instance.adv.title") }}</CardTitle>
        <Badge v-if="advDirty" variant="outline" class="text-[10px] text-amber-600 dark:text-amber-400">
          {{ settings.t("instance.adv.dirty") }}
        </Badge>
      </div>
      <p class="text-xs text-muted-foreground">
        {{ canEdit ? (stoppedOrBroken ? settings.t("instance.adv.hint") : settings.t("instance.adv.runningHint")) : settings.t("instance.adv.startingHint") }}
      </p>
    </CardHeader>
    <CardContent class="space-y-5">
      <p
        v-if="advProblems.length"
        class="flex items-start gap-2 rounded-lg border border-destructive/30 bg-destructive/5 px-3 py-2 text-xs text-destructive"
      >
        <AlertTriangle class="mt-0.5 size-3.5 shrink-0" />
        {{ settings.t("instance.adv.invalid", { fields: advProblems.map((key) => settings.t(key)).join(", ") }) }}
      </p>

      <fieldset class="m-0 min-w-0 space-y-5 border-0 p-0" :disabled="!canEdit">
        <section class="space-y-3">
          <h3 class="flex items-center gap-1.5 text-[11px] font-medium uppercase tracking-wide text-muted-foreground">
            <Monitor class="size-3.5" />
            {{ settings.t("instance.adv.display") }}
          </h3>
          <div class="space-y-3 rounded-lg border bg-muted/20 p-3">
            <div class="flex flex-wrap items-center justify-between gap-2">
              <span class="text-sm font-medium">{{ settings.t("instance.adv.resolution") }}</span>
              <div class="flex items-center gap-0.5 rounded-md border p-0.5" role="group" :aria-label="settings.t('instance.adv.aspect')">
                <Button
                  type="button"
                  size="sm"
                  class="h-7 px-2.5 text-xs"
                  :variant="portrait ? 'ghost' : 'secondary'"
                  :aria-pressed="!portrait"
                  @click="setPortrait(false)"
                >
                  16:9
                </Button>
                <Button
                  type="button"
                  size="sm"
                  class="h-7 px-2.5 text-xs"
                  :variant="portrait ? 'secondary' : 'ghost'"
                  :aria-pressed="portrait"
                  @click="setPortrait(true)"
                >
                  9:16
                </Button>
              </div>
            </div>
            <div class="flex flex-wrap items-center gap-2">
              <div class="flex flex-wrap gap-1.5">
                <Button
                  v-for="[width, height] in resolutionPresets"
                  :key="`${width}x${height}`"
                  type="button"
                  size="sm"
                  :variant="resolutionActive(width, height) ? 'default' : 'outline'"
                  :aria-pressed="resolutionActive(width, height)"
                  class="h-7 px-2.5 text-xs"
                  @click="setResolution(width, height)"
                >
                  {{ width }} × {{ height }}
                </Button>
              </div>
              <span class="ml-auto font-mono text-xs text-muted-foreground">
                {{
                  adv.width && adv.height
                    ? `${adv.width} × ${adv.height} px`
                    : settings.t("common.auto")
                }}
              </span>
            </div>
            <div class="flex items-center gap-2 border-t pt-3">
              <Input
                v-model="adv.width"
                type="number"
                min="1"
                :aria-label="settings.t('instance.adv.width')"
                :placeholder="settings.t('common.auto')"
                class="h-8 w-24 text-right font-mono text-xs"
                @input="advMark"
              />
              <span class="text-muted-foreground">×</span>
              <Input
                v-model="adv.height"
                type="number"
                min="1"
                :aria-label="settings.t('instance.adv.height')"
                :placeholder="settings.t('common.auto')"
                class="h-8 w-24 text-right font-mono text-xs"
                @input="advMark"
              />
              <span class="text-xs text-muted-foreground">px</span>
            </div>
          </div>
          <div class="grid gap-4 sm:grid-cols-2">
            <div class="space-y-2">
              <span class="text-sm font-medium">{{ settings.t("instance.adv.density") }}</span>
              <div class="flex flex-wrap gap-1.5">
                <Button
                  v-for="dpi in densityPresets"
                  :key="dpi"
                  type="button"
                  size="sm"
                  :variant="Number(adv.lcd_density) === dpi ? 'default' : 'outline'"
                  :aria-pressed="Number(adv.lcd_density) === dpi"
                  class="h-7 px-2.5 text-xs"
                  @click="setAdvNumber('lcd_density', dpi)"
                >
                  {{ dpi }}
                </Button>
              </div>
              <div class="flex items-center gap-2">
                <Input
                  v-model="adv.lcd_density"
                  type="number"
                  min="72"
                  :aria-label="settings.t('instance.adv.density')"
                  :placeholder="settings.t('common.auto')"
                  class="h-8 w-28 text-right font-mono text-xs"
                  @input="advMark"
                />
                <span class="text-xs text-muted-foreground">DPI</span>
              </div>
            </div>
            <div class="space-y-2">
              <span class="text-sm font-medium">{{ settings.t("instance.adv.refresh") }}</span>
              <div class="flex flex-wrap gap-1.5">
                <Button
                  v-for="hz in refreshPresets"
                  :key="hz"
                  type="button"
                  size="sm"
                  :variant="Number(adv.refresh_hz) === hz ? 'default' : 'outline'"
                  :aria-pressed="Number(adv.refresh_hz) === hz"
                  class="h-7 px-2.5 text-xs"
                  @click="setAdvNumber('refresh_hz', hz)"
                >
                  {{ hz }}
                </Button>
              </div>
              <div class="flex items-center gap-2">
                <Input
                  v-model="adv.refresh_hz"
                  type="number"
                  min="1"
                  :aria-label="settings.t('instance.adv.refresh')"
                  :placeholder="settings.t('common.auto')"
                  class="h-8 w-28 text-right font-mono text-xs"
                  @input="advMark"
                />
                <span class="text-xs text-muted-foreground">Hz</span>
              </div>
            </div>
          </div>
        </section>

        <section class="space-y-3 border-t pt-4">
          <h3 class="flex items-center gap-1.5 text-[11px] font-medium uppercase tracking-wide text-muted-foreground">
            <Cpu class="size-3.5" />
            {{ settings.t("instance.adv.resources") }}
          </h3>
          <div class="space-y-4 rounded-lg border bg-muted/20 p-3">
            <div class="space-y-2">
              <div class="flex flex-wrap items-start justify-between gap-2">
                <div class="min-w-0">
                  <span class="text-sm font-medium">{{ settings.t("instance.adv.cpu") }}</span>
                  <p class="text-xs text-muted-foreground">
                    {{ settings.t("instance.adv.cpuHint", { n: cpuMax }) }}
                  </p>
                </div>
                <div class="flex shrink-0 items-center gap-1">
                  <Button
                    variant="ghost"
                    size="xs"
                    :disabled="!adv.cpu_limit"
                    @click="clearAdv('cpu_limit')"
                  >
                    {{ settings.t("common.auto") }}
                  </Button>
                  <Input
                    v-model="adv.cpu_limit"
                    type="number"
                    :aria-label="settings.t('instance.adv.cpu')"
                    min="1"
                    :placeholder="settings.t('common.auto')"
                    class="h-8 w-20 text-right font-mono text-xs"
                    @input="advMark"
                  />
                </div>
              </div>
              <input
                type="range"
                min="1"
                :max="cpuMax"
                step="1"
                :value="cpuSlider"
                :aria-label="settings.t('instance.adv.cpu')"
                class="w-full cursor-pointer accent-primary disabled:cursor-not-allowed disabled:opacity-50"
                @input="onRangeInput($event, setCpu)"
              />
              <div class="flex justify-between text-[11px] text-muted-foreground">
                <span>1</span>
                <span>{{ cpuMax }}</span>
              </div>
            </div>
            <div class="space-y-2 border-t pt-3">
              <div class="flex flex-wrap items-start justify-between gap-2">
                <div class="min-w-0">
                  <span class="text-sm font-medium">{{ settings.t("instance.adv.mem") }}</span>
                  <p class="text-xs text-muted-foreground">{{ settings.t("instance.adv.memHint") }}</p>
                </div>
                <div class="flex shrink-0 items-center gap-1">
                  <Button
                    variant="ghost"
                    size="xs"
                    :disabled="!adv.memory_limit_mib"
                    @click="clearAdv('memory_limit_mib')"
                  >
                    {{ settings.t("common.auto") }}
                  </Button>
                  <Input
                    v-model="adv.memory_limit_mib"
                    type="number"
                    :aria-label="settings.t('instance.adv.mem')"
                    :min="memoryMin"
                    :step="memoryStep"
                    :placeholder="settings.t('common.auto')"
                    class="h-8 w-24 text-right font-mono text-xs"
                    @input="advMark"
                  />
                  <span class="w-12 shrink-0 text-right text-xs text-muted-foreground">
                    {{ memoryGiB(adv.memory_limit_mib) }}
                  </span>
                </div>
              </div>
              <input
                type="range"
                :min="memoryMin"
                :max="memoryMax"
                :step="memoryStep"
                :value="memoryLimitSlider"
                :aria-label="settings.t('instance.adv.mem')"
                class="w-full cursor-pointer accent-primary disabled:cursor-not-allowed disabled:opacity-50"
                @input="onRangeInput($event, setMemoryLimit)"
              />
              <div class="flex justify-between text-[11px] text-muted-foreground">
                <span>{{ memoryMin }} MiB</span>
                <span>{{ memoryMax / 1024 }} GiB</span>
              </div>
            </div>
            <div class="space-y-2 border-t pt-3">
              <div class="flex flex-wrap items-start justify-between gap-2">
                <div class="min-w-0">
                  <span class="text-sm font-medium">{{ settings.t("instance.adv.memHigh") }}</span>
                  <p class="text-xs text-muted-foreground">{{ settings.t("instance.adv.memHighHint") }}</p>
                </div>
                <div class="flex shrink-0 items-center gap-1">
                  <Button
                    variant="ghost"
                    size="xs"
                    :disabled="!adv.memory_high_mib"
                    @click="clearAdv('memory_high_mib')"
                  >
                    {{ settings.t("common.auto") }}
                  </Button>
                  <Input
                    v-model="adv.memory_high_mib"
                    type="number"
                    :aria-label="settings.t('instance.adv.memHigh')"
                    :min="memoryMin"
                    :step="memoryStep"
                    :placeholder="settings.t('common.auto')"
                    class="h-8 w-24 text-right font-mono text-xs"
                    @input="advMark"
                  />
                  <span class="w-12 shrink-0 text-right text-xs text-muted-foreground">
                    {{ memoryGiB(adv.memory_high_mib) }}
                  </span>
                </div>
              </div>
              <input
                type="range"
                :min="memoryMin"
                :max="memoryMax"
                :step="memoryStep"
                :value="memoryHighSlider"
                :aria-label="settings.t('instance.adv.memHigh')"
                class="w-full cursor-pointer accent-primary disabled:cursor-not-allowed disabled:opacity-50"
                @input="onRangeInput($event, setMemoryHigh)"
              />
              <div class="flex justify-between text-[11px] text-muted-foreground">
                <span>{{ memoryMin }} MiB</span>
                <span>{{ memoryMax / 1024 }} GiB</span>
              </div>
            </div>
          </div>
        </section>

        <section class="space-y-3 border-t pt-4">
          <h3 class="flex items-center gap-1.5 text-[11px] font-medium uppercase tracking-wide text-muted-foreground">
            <Sparkles class="size-3.5" />
            {{ settings.t("instance.adv.renderer") }}
          </h3>
          <div class="divide-y rounded-lg border">
            <div class="flex flex-wrap items-center justify-between gap-3 px-3 py-2.5">
              <div class="min-w-0">
                <span class="text-sm font-medium">{{ settings.t("instance.adv.gpu") }}</span>
                <p class="text-xs text-muted-foreground">{{ settings.t("instance.adv.gpuHint") }}</p>
              </div>
              <Select
                :model-value="advGpu"
                :disabled="!canEdit"
                @update:model-value="advGpu = String($event); advMark()"
              >
                <SelectTrigger class="h-8 w-44" :aria-label="settings.t('instance.adv.gpu')">
                  <SelectValue :placeholder="settings.t('common.auto')" />
                </SelectTrigger>
                <SelectContent>
                  <SelectItem value="__auto__">{{ settings.t("instance.adv.gpuAuto") }}</SelectItem>
                  <SelectItem v-for="mode in gpuModeOptions" :key="mode" :value="mode">
                    {{ settings.t(`instance.gpu.${mode}`) }}
                  </SelectItem>
                </SelectContent>
              </Select>
            </div>
            <div class="flex flex-wrap items-center justify-between gap-3 px-3 py-2.5">
              <div class="min-w-0">
                <span class="text-sm font-medium">{{ settings.t("instance.adv.nativeGl") }}</span>
                <p class="text-xs text-muted-foreground">{{ settings.t("instance.adv.nativeGlHint") }}</p>
              </div>
              <Switch
                :model-value="advNativeGl"
                :disabled="!canEdit"
                :aria-label="settings.t('instance.adv.nativeGl')"
                @update:model-value="advNativeGl = $event; advMark()"
              />
            </div>
            <div class="flex flex-wrap items-center justify-between gap-3 px-3 py-2.5">
              <div class="min-w-0">
                <span class="text-sm font-medium">{{ settings.t("instance.adv.adb") }}</span>
                <p class="text-xs text-muted-foreground">{{ settings.t("instance.adv.adbHint") }}</p>
              </div>
              <Switch
                :model-value="advAdb"
                :disabled="!canEdit"
                :aria-label="settings.t('instance.adv.adb')"
                @update:model-value="advAdb = $event; advMark()"
              />
            </div>
          </div>
        </section>

        <details class="group rounded-lg border px-3 py-2">
          <summary class="flex cursor-pointer list-none items-center gap-2 text-sm font-medium [&::-webkit-details-marker]:hidden">
            <ChevronRight class="size-4 shrink-0 text-muted-foreground transition-transform group-open:rotate-90" />
            {{ settings.t("instance.adv.advanced") }}
          </summary>
          <div class="grid gap-3 pt-3 sm:grid-cols-3">
            <label class="space-y-1.5">
              <span class="text-xs text-muted-foreground">{{ settings.t("instance.adv.pids") }}</span>
              <Input
                v-model="adv.pids_limit"
                type="number"
                :aria-label="settings.t('instance.adv.pids')"
                min="1"
                :placeholder="settings.t('common.auto')"
                class="h-8 w-full text-right font-mono text-xs"
                @input="advMark"
              />
            </label>
            <label class="space-y-1.5">
              <span class="text-xs text-muted-foreground">{{ settings.t("instance.adv.io") }}</span>
              <Input
                v-model="adv.io_limit_mib"
                type="number"
                :aria-label="settings.t('instance.adv.io')"
                min="1"
                :placeholder="settings.t('common.auto')"
                class="h-8 w-full text-right font-mono text-xs"
                @input="advMark"
              />
            </label>
            <label class="space-y-1.5">
              <span class="text-xs text-muted-foreground">{{ settings.t("instance.adv.data") }}</span>
              <Input
                v-model="adv.data_size_mib"
                type="number"
                :aria-label="settings.t('instance.adv.data')"
                min="1"
                :placeholder="settings.t('common.auto')"
                class="h-8 w-full text-right font-mono text-xs"
                @input="advMark"
              />
            </label>
          </div>
          <p class="pt-2 text-[11px] text-muted-foreground">{{ settings.t("instance.adv.dataHint") }}</p>
        </details>
      </fieldset>
    </CardContent>
    <CardFooter class="flex-wrap justify-end gap-2 border-t">
      <span v-if="advDirty" class="mr-auto text-xs text-amber-600 dark:text-amber-400">{{ settings.t("instance.adv.dirty") }}</span>
      <Button
        v-if="canEdit && advDirty"
        size="sm"
        variant="ghost"
        :disabled="applying"
        @click="emit('reset')"
      >
        {{ settings.t("common.cancel") }}
      </Button>
      <Button
        size="sm"
        :disabled="!canEdit || !advDirty || applying || advProblems.length > 0"
        :title="
          !canEdit
            ? settings.t('instance.adv.startingHint')
            : advProblems.length
              ? settings.t('instance.adv.invalid', { fields: advProblems.map((key) => settings.t(key)).join(', ') })
              : undefined
        "
        @click="emit('apply')"
      >
        <Loader2 v-if="applying" class="animate-spin" />
        {{ applying ? settings.t("instance.adv.applying") : settings.t("instance.adv.apply") }}
      </Button>
    </CardFooter>
  </Card>
</template>
