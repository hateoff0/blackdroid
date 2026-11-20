<script setup lang="ts">
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { useSettingsStore } from "@/stores/settings";

withDefaults(defineProps<{ title?: string; message: string; details?: string | null }>(), {
  title: "",
  details: null,
});
const settings = useSettingsStore();
</script>

<template>
  <Alert variant="destructive">
    <AlertTitle>{{ title || settings.t("error.title") }}</AlertTitle>
    <AlertDescription>
      <p class="whitespace-pre-wrap">{{ message }}</p>
      <slot />
      <details v-if="details" class="mt-2">
        <summary class="cursor-pointer text-xs underline underline-offset-2">
          {{ settings.t("common.details") }}
        </summary>
        <pre class="mt-2 max-h-40 overflow-auto whitespace-pre-wrap text-xs">{{ details }}</pre>
      </details>
    </AlertDescription>
  </Alert>
</template>
