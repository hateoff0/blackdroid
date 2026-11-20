<script setup lang="ts">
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
import type { InstanceState } from "@/api/generated";
import { useDaemonStore } from "@/stores/daemon";

const daemon = useDaemonStore();

function stateVariant(state: InstanceState) {
  if (state === "running") return "default" as const;
  if (state === "broken") return "destructive" as const;
  return "secondary" as const;
}
</script>

<template>
  <section class="space-y-6">
    <header class="flex items-start justify-between gap-4">
      <div>
        <h1 class="text-xl font-semibold">Instances</h1>
        <p class="mt-1 text-sm text-muted-foreground">
          {{ daemon.counts.running }} running<template v-if="daemon.counts.detached">
            · {{ daemon.counts.detached }} detached</template
          >
        </p>
      </div>
      <Button variant="outline" size="sm" :disabled="daemon.loading" @click="daemon.refresh">
        <RefreshCw :class="{ 'animate-spin': daemon.loading }" />
        Refresh
      </Button>
    </header>

    <Alert v-if="daemon.error" variant="destructive">
      <AlertTitle>Cannot reach the daemon</AlertTitle>
      <AlertDescription>
        <p>{{ daemon.error }}</p>
        <p>
          Start it with <code>systemctl --user start bdroidd.service</code> or run
          <code>bdroid doctor</code>.
        </p>
      </AlertDescription>
    </Alert>

    <Card>
      <CardHeader>
        <CardTitle>All instances</CardTitle>
        <CardDescription>Live state from instance.list, refreshed every 5 seconds.</CardDescription>
      </CardHeader>
      <CardContent>
        <div v-if="daemon.loading && !daemon.instances.length" class="space-y-2">
          <Skeleton class="h-8 w-full" />
          <Skeleton class="h-8 w-full" />
          <Skeleton class="h-8 w-full" />
        </div>
        <p v-else-if="!daemon.instances.length" class="text-sm text-muted-foreground">
          No instances yet. Create one with <code>bdroid create</code>.
        </p>
        <Table v-else>
          <TableHeader>
            <TableRow>
              <TableHead>Instance</TableHead>
              <TableHead>State</TableHead>
              <TableHead>Window</TableHead>
              <TableHead>ADB</TableHead>
              <TableHead>Runtime</TableHead>
              <TableHead>Image</TableHead>
            </TableRow>
          </TableHeader>
          <TableBody>
            <TableRow v-for="instance in daemon.instances" :key="instance.id">
              <TableCell class="font-medium">{{ instance.name }}</TableCell>
              <TableCell>
                <Badge :variant="stateVariant(instance.state)">{{ instance.state }}</Badge>
              </TableCell>
              <TableCell>{{ instance.window ?? "—" }}</TableCell>
              <TableCell>{{ instance.adb_port || "—" }}</TableCell>
              <TableCell class="text-muted-foreground">{{ instance.runtime_id ?? "—" }}</TableCell>
              <TableCell class="text-muted-foreground">{{ instance.image_system ?? "—" }}</TableCell>
            </TableRow>
          </TableBody>
        </Table>
      </CardContent>
    </Card>
  </section>
</template>
