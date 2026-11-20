<script setup lang="ts">
import { computed, onMounted, ref } from "vue";
import { loadOverview } from "./api/daemon";
import type { DaemonStatus, InstanceSummary } from "./api/generated";
import { summarize } from "./api/overview";

const daemon = ref<DaemonStatus | null>(null);
const instances = ref<InstanceSummary[]>([]);
const error = ref<string | null>(null);
const busy = ref(false);
const counts = computed(() => summarize(instances.value));

function message(value: unknown): string {
  if (typeof value === "string") return value;
  if (value instanceof Error) return value.message;
  return JSON.stringify(value);
}

async function refresh(): Promise<void> {
  busy.value = true;
  try {
    const loaded = await loadOverview();
    daemon.value = loaded.daemon;
    instances.value = loaded.instances;
    error.value = null;
  } catch (reason) {
    error.value = message(reason);
  } finally {
    busy.value = false;
  }
}

onMounted(refresh);
</script>

<template>
  <main>
    <header>
      <div>
        <h1>blackdroid</h1>
        <p v-if="daemon" class="muted">
          daemon {{ daemon.version }} · protocol {{ daemon.protocol }} ·
          {{ instances.length }} instances
        </p>
      </div>
      <div class="actions">
        <span class="pill">{{ counts.running }} running</span>
        <span v-if="counts.detached" class="pill warn">{{ counts.detached }} detached</span>
        <button :disabled="busy" @click="refresh">{{ busy ? "Refreshing…" : "Refresh" }}</button>
      </div>
    </header>

    <section v-if="error" class="card error">
      <strong>Cannot reach the daemon</strong>
      <p>{{ error }}</p>
      <p class="muted">
        Start it with <code>systemctl --user start bdroidd.service</code>
        or check <code>bdroid doctor</code>.
      </p>
    </section>

    <section v-else-if="!busy && instances.length === 0" class="card">
      <p>No instances yet. Create one with <code>bdroid create</code>.</p>
    </section>

    <table v-else-if="instances.length">
      <thead>
        <tr>
          <th>Instance</th>
          <th>State</th>
          <th>Window</th>
          <th>ADB</th>
          <th>Runtime</th>
          <th>Image</th>
        </tr>
      </thead>
      <tbody>
        <tr v-for="instance in instances" :key="instance.id">
          <td>{{ instance.name }}</td>
          <td>{{ instance.state }}</td>
          <td>{{ instance.window ?? "—" }}</td>
          <td>{{ instance.adb_port || "—" }}</td>
          <td>{{ instance.runtime_id ?? "—" }}</td>
          <td>{{ instance.image_system ?? "—" }}</td>
        </tr>
      </tbody>
    </table>
  </main>
</template>

<style>
:root {
  color-scheme: dark;
  font-family: Inter, system-ui, -apple-system, "Segoe UI", sans-serif;
  background: #0d1014;
  color: #e6e9ee;
}

body {
  margin: 0;
}

main {
  padding: 24px 28px;
}

header {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 16px;
  margin-bottom: 24px;
}

h1 {
  margin: 0;
  font-size: 22px;
  letter-spacing: 0.02em;
}

p {
  margin: 4px 0 0;
}

.actions {
  display: flex;
  align-items: center;
  gap: 10px;
}

.pill {
  padding: 4px 10px;
  border-radius: 999px;
  background: #1d2530;
  color: #9fb2c8;
  font-size: 13px;
}

.pill.warn {
  background: #3a2f16;
  color: #f2c14e;
}

button {
  padding: 7px 14px;
  border: 1px solid #2b3746;
  border-radius: 8px;
  background: #18202a;
  color: inherit;
  font: inherit;
  cursor: pointer;
}

button:disabled {
  opacity: 0.5;
  cursor: default;
}

table {
  width: 100%;
  border-collapse: collapse;
  font-size: 14px;
}

th,
td {
  padding: 10px 12px;
  border-bottom: 1px solid #1e2733;
  text-align: left;
}

th {
  color: #8fa2b8;
  font-weight: 500;
}

.card {
  padding: 16px 18px;
  border: 1px solid #1e2733;
  border-radius: 10px;
  background: #111821;
}

.card.error {
  border-color: #5a2a2a;
  background: #1d1214;
}

.muted {
  color: #8fa2b8;
  font-size: 13px;
}

code {
  padding: 1px 5px;
  border-radius: 4px;
  background: #1d2530;
}
</style>
