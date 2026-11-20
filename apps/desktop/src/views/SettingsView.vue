<script setup lang="ts">
import { onMounted, ref } from "vue";
import { RefreshCw } from "@lucide/vue";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { Skeleton } from "@/components/ui/skeleton";
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "@/components/ui/table";
import { errorText, rpc } from "@/api/daemon";
import type { GpuReport } from "@/api/generated";
import { useDaemonStore } from "@/stores/daemon";

const daemon = useDaemonStore();
const gpu = ref<GpuReport | null>(null);
const loading = ref(false);
const error = ref<string | null>(null);

async function refresh(): Promise<void> {
  if (loading.value) return;
  loading.value = true;
  try {
    const [report] = await Promise.all([rpc<GpuReport>("gpu.status"), daemon.refresh()]);
    gpu.value = report;
    error.value = null;
  } catch (reason) {
    error.value = errorText(reason);
  } finally {
    loading.value = false;
  }
}

onMounted(refresh);
</script>

<template>
  <section class="space-y-6">
    <header class="flex items-start justify-between gap-4">
      <div>
        <h1 class="text-xl font-semibold">Settings</h1>
        <p class="mt-1 text-sm text-muted-foreground">
          Daemon and host renderer inventory. Nothing here changes the system.
        </p>
      </div>
      <Button variant="outline" size="sm" :disabled="loading" @click="refresh">
        <RefreshCw :class="{ 'animate-spin': loading }" />
        Refresh
      </Button>
    </header>

    <Alert v-if="error" variant="destructive">
      <AlertTitle>Cannot read the host report</AlertTitle>
      <AlertDescription>{{ error }}</AlertDescription>
    </Alert>

    <Card>
      <CardHeader>
        <CardTitle>Daemon</CardTitle>
        <CardDescription>The process the launcher talks to over the local socket.</CardDescription>
      </CardHeader>
      <CardContent>
        <div v-if="daemon.daemon" class="grid grid-cols-2 gap-x-6 gap-y-2 text-sm md:grid-cols-4">
          <div>
            <p class="text-muted-foreground">Version</p>
            <p>{{ daemon.daemon.version }}</p>
          </div>
          <div>
            <p class="text-muted-foreground">Protocol</p>
            <p>{{ daemon.daemon.protocol }}</p>
          </div>
          <div>
            <p class="text-muted-foreground">PID</p>
            <p>{{ daemon.daemon.pid }}</p>
          </div>
          <div>
            <p class="text-muted-foreground">Instances</p>
            <p>{{ daemon.daemon.instances }}</p>
          </div>
          <div class="col-span-full">
            <p class="text-muted-foreground">Methods</p>
            <p>{{ daemon.daemon.features?.length ?? "not reported by this daemon" }}</p>
          </div>
        </div>
        <p v-else-if="daemon.error" class="text-sm text-destructive">{{ daemon.error }}</p>
        <p v-else class="text-sm text-muted-foreground">Connecting…</p>
      </CardContent>
    </Card>

    <Card>
      <CardHeader>
        <CardTitle>Graphics</CardTitle>
        <CardDescription>Render nodes and product modes reported by gpu.status.</CardDescription>
      </CardHeader>
      <CardContent class="space-y-6">
        <div v-if="loading && !gpu" class="space-y-2">
          <Skeleton class="h-6 w-64" />
          <Skeleton class="h-8 w-full" />
        </div>
        <template v-else-if="gpu">
          <div>
            <p class="text-sm font-medium">Render nodes</p>
            <p v-if="!gpu.renderers.length" class="text-sm text-muted-foreground">
              No DRM render nodes found.
            </p>
            <ul v-else class="mt-1 space-y-1 text-sm">
              <li v-for="renderer in gpu.renderers" :key="renderer.node">
                <span class="font-mono">{{ renderer.node }}</span>
                <span class="text-muted-foreground"> · {{ renderer.driver ?? "unknown driver" }}</span>
              </li>
            </ul>
          </div>

          <div>
            <p class="text-sm font-medium">Recommended mode</p>
            <p class="mt-1 flex items-center gap-2 text-sm">
              <Badge v-if="gpu.recommended">{{ gpu.recommended }}</Badge>
              <span v-else class="text-muted-foreground">none</span>
              <span class="text-muted-foreground">{{ gpu.recommended_reason }}</span>
            </p>
          </div>

          <Table>
            <TableHeader>
              <TableRow>
                <TableHead>Mode</TableHead>
                <TableHead>State</TableHead>
                <TableHead>Native GL</TableHead>
                <TableHead>Detail</TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              <TableRow v-for="mode in gpu.modes" :key="mode.mode">
                <TableCell class="font-medium">{{ mode.mode }}</TableCell>
                <TableCell>
                  <Badge :variant="mode.state === 'ready' ? 'default' : 'secondary'">
                    {{ mode.state }}
                  </Badge>
                </TableCell>
                <TableCell>{{ mode.native_gl }}</TableCell>
                <TableCell class="text-muted-foreground">{{ mode.detail }}</TableCell>
              </TableRow>
            </TableBody>
          </Table>
        </template>
      </CardContent>
    </Card>
  </section>
</template>
