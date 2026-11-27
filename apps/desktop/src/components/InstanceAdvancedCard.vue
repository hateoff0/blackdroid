<script setup lang="ts">
import { Loader2 } from "@lucide/vue";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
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
        <CardHeader class="flex flex-row items-center justify-between space-y-0">
          <CardTitle>{{ settings.t("instance.adv.title") }}</CardTitle>
          <div class="flex items-center gap-2">
            <span v-if="advDirty" class="text-xs text-warning">{{ settings.t("instance.adv.dirty") }}</span>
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
          </div>
        </CardHeader>
        <CardContent class="space-y-5">
          <p class="text-xs text-muted-foreground">
            {{ canEdit ? (stoppedOrBroken ? settings.t("instance.adv.hint") : settings.t("instance.adv.runningHint")) : settings.t("instance.adv.startingHint") }}
          </p>
          <p v-if="advProblems.length" class="text-xs text-destructive">
            {{ settings.t("instance.adv.invalid", { fields: advProblems.map((key) => settings.t(key)).join(", ") }) }}
          </p>

          <fieldset class="m-0 min-w-0 space-y-6 border-0 p-0" :disabled="!canEdit">
            <div class="space-y-2">
              <div class="flex flex-wrap items-center justify-between gap-3">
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
              <div class="flex flex-wrap items-center justify-between gap-2">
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
                <span class="font-mono text-xs text-muted-foreground">
                  {{
                    adv.width && adv.height
                      ? `${adv.width} × ${adv.height} px`
                      : settings.t("common.auto")
                  }}
                </span>
              </div>
              <div class="flex items-center gap-2 pt-1">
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
                <div class="flex items-baseline justify-between gap-3">
                  <span class="text-sm font-medium">{{ settings.t("instance.adv.density") }}</span>
                  <span class="text-xs text-muted-foreground">DPI</span>
                </div>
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
                <Input
                  v-model="adv.lcd_density"
                  type="number"
                  min="72"
                  :aria-label="settings.t('instance.adv.density')"
                  :placeholder="settings.t('common.auto')"
                  class="h-8 w-24 text-right font-mono text-xs"
                  @input="advMark"
                />
              </div>
              <div class="space-y-2">
                <div class="flex items-baseline justify-between gap-3">
                  <span class="text-sm font-medium">{{ settings.t("instance.adv.refresh") }}</span>
                  <span class="text-xs text-muted-foreground">Hz</span>
                </div>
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
                <Input
                  v-model="adv.refresh_hz"
                  type="number"
                  min="1"
                  :aria-label="settings.t('instance.adv.refresh')"
                  :placeholder="settings.t('common.auto')"
                  class="h-8 w-24 text-right font-mono text-xs"
                  @input="advMark"
                />
              </div>
            </div>

            <div class="space-y-4 rounded-lg border bg-muted/20 p-3">
              <div class="space-y-2">
                <div class="flex items-center justify-between gap-3">
                  <span class="text-sm font-medium">{{ settings.t("instance.adv.cpu") }}</span>
                  <div class="flex items-center gap-1">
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
                      class="h-8 w-24 text-right font-mono text-xs"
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
                <p class="text-[11px] text-muted-foreground">
                  {{ settings.t("instance.adv.cpuHint", { n: cpuMax }) }}
                </p>
              </div>
              <div class="space-y-2">
                <div class="flex items-center justify-between gap-3">
                  <span class="text-sm font-medium">{{ settings.t("instance.adv.mem") }}</span>
                  <div class="flex items-center gap-1">
                    <Button
                      variant="ghost"
                      size="xs"
                      :disabled="!adv.memory_limit_mib"
                      @click="clearAdv('memory_limit_mib')"
                    >
                      {{ settings.t("common.auto") }}
                    </Button>
                    <span class="text-xs text-muted-foreground">{{ memoryGiB(adv.memory_limit_mib) }}</span>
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
                <p class="text-[11px] text-muted-foreground">
                  {{ settings.t("instance.adv.memHint") }}
                </p>
              </div>
              <div class="space-y-2">
                <div class="flex items-center justify-between gap-3">
                  <span class="text-sm font-medium">{{ settings.t("instance.adv.memHigh") }}</span>
                  <div class="flex items-center gap-1">
                    <Button
                      variant="ghost"
                      size="xs"
                      :disabled="!adv.memory_high_mib"
                      @click="clearAdv('memory_high_mib')"
                    >
                      {{ settings.t("common.auto") }}
                    </Button>
                    <span class="text-xs text-muted-foreground">{{ memoryGiB(adv.memory_high_mib) }}</span>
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
                <p class="text-[11px] text-muted-foreground">
                  {{ settings.t("instance.adv.memHighHint") }}
                </p>
              </div>
            </div>

            <details class="rounded-lg border px-3 py-2">
              <summary class="cursor-pointer text-sm font-medium">{{ settings.t("instance.adv.advanced") }}</summary>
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

            <div class="grid gap-3 sm:grid-cols-2">
              <div class="flex items-center justify-between gap-3" :title="canEdit ? undefined : settings.t('instance.adv.startingHint')">
                <span class="text-sm font-medium">{{ settings.t("instance.adv.gpu") }}</span>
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
              <div class="flex items-center justify-between gap-3" :title="canEdit ? undefined : settings.t('instance.adv.startingHint')">
                <span class="text-sm font-medium">{{ settings.t("instance.adv.nativeGl") }}</span>
                <div class="flex items-center gap-0.5 rounded-md border p-0.5">
                  <Button
                    type="button"
                    size="sm"
                    class="h-7 px-2.5 text-xs"
                    :variant="advNativeGl ? 'ghost' : 'secondary'"
                    :aria-pressed="!advNativeGl"
                    @click="advNativeGl = false; advMark()"
                  >
                    {{ settings.t("common.off") }}
                  </Button>
                  <Button
                    type="button"
                    size="sm"
                    class="h-7 px-2.5 text-xs"
                    :variant="advNativeGl ? 'secondary' : 'ghost'"
                    :aria-pressed="advNativeGl"
                    @click="advNativeGl = true; advMark()"
                  >
                    {{ settings.t("common.on") }}
                  </Button>
                </div>
              </div>
              <div class="flex items-center justify-between gap-3" :title="canEdit ? undefined : settings.t('instance.adv.startingHint')">
                <span class="text-sm font-medium">{{ settings.t("instance.adv.adb") }}</span>
                <div class="flex items-center gap-0.5 rounded-md border p-0.5">
                  <Button
                    type="button"
                    size="sm"
                    class="h-7 px-2.5 text-xs"
                    :variant="advAdb ? 'ghost' : 'secondary'"
                    :aria-pressed="!advAdb"
                    @click="advAdb = false; advMark()"
                  >
                    {{ settings.t("common.off") }}
                  </Button>
                  <Button
                    type="button"
                    size="sm"
                    class="h-7 px-2.5 text-xs"
                    :variant="advAdb ? 'secondary' : 'ghost'"
                    :aria-pressed="advAdb"
                    @click="advAdb = true; advMark()"
                  >
                    {{ settings.t("common.on") }}
                  </Button>
                </div>
              </div>
            </div>
          </fieldset>
        </CardContent>
      </Card>
</template>
