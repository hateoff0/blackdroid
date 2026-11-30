<script setup lang="ts">
import { CircleAlert, Info, X } from "@lucide/vue";
import { Button } from "@/components/ui/button";
import { useSettingsStore } from "@/stores/settings";
import { useToastStore } from "@/stores/toasts";

const settings = useSettingsStore();
const toasts = useToastStore();
</script>

<template>
  <div class="pointer-events-none fixed bottom-4 right-4 z-100 flex w-80 flex-col gap-2">
    <div
      v-for="toast in toasts.toasts"
      :key="toast.id"
      class="pointer-events-auto flex items-start gap-2.5 rounded-lg border bg-popover p-3 text-sm shadow-lg"
      :role="toast.tone === 'error' ? 'alert' : 'status'"
    >
      <CircleAlert v-if="toast.tone === 'error'" class="mt-0.5 size-4 shrink-0 text-destructive" />
      <Info v-else class="mt-0.5 size-4 shrink-0 text-muted-foreground" />
      <p class="min-w-0 flex-1 break-words">{{ toast.text }}</p>
      <Button
        variant="ghost"
        size="icon-sm"
        class="size-6 shrink-0"
        :aria-label="settings.t('common.close')"
        @click="toasts.dismiss(toast.id)"
      >
        <X class="size-3.5" />
      </Button>
    </div>
  </div>
</template>
