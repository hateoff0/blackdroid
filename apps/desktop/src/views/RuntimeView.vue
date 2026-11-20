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
import type { RuntimeInfo, RuntimeList } from "@/api/generated";

const runtimes = ref<RuntimeInfo[]>([]);
const loading = ref(false);
const error = ref<string | null>(null);

async function refresh(): Promise<void> {
  if (loading.value) return;
  loading.value = true;
  try {
    const list = await rpc<RuntimeList>("runtime.list");
    runtimes.value = list.runtimes;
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
        <h1 class="text-xl font-semibold">Runtime</h1>
        <p class="mt-1 text-sm text-muted-foreground">
          Installed bundles, their modes and the instances bound to them.
        </p>
      </div>
      <Button variant="outline" size="sm" :disabled="loading" @click="refresh">
        <RefreshCw :class="{ 'animate-spin': loading }" />
        Refresh
      </Button>
    </header>

    <Alert v-if="error" variant="destructive">
      <AlertTitle>Cannot read the runtime list</AlertTitle>
      <AlertDescription>{{ error }}</AlertDescription>
    </Alert>

    <Card>
      <CardHeader>
        <CardTitle>Bundles</CardTitle>
        <CardDescription>From runtime.list; installs still go through the CLI.</CardDescription>
      </CardHeader>
      <CardContent>
        <div v-if="loading && !runtimes.length" class="space-y-2">
          <Skeleton class="h-8 w-full" />
          <Skeleton class="h-8 w-full" />
        </div>
        <p v-else-if="!runtimes.length" class="text-sm text-muted-foreground">
          No runtimes installed. Install one with <code>bdroid runtime install</code>.
        </p>
        <Table v-else>
          <TableHeader>
            <TableRow>
              <TableHead>ID</TableHead>
              <TableHead>Family</TableHead>
              <TableHead>Waydroid</TableHead>
              <TableHead>Patches</TableHead>
              <TableHead>Modes</TableHead>
              <TableHead>State</TableHead>
            </TableRow>
          </TableHeader>
          <TableBody>
            <TableRow v-for="runtime in runtimes" :key="runtime.id">
              <TableCell class="font-medium">{{ runtime.id }}</TableCell>
              <TableCell>{{ runtime.family }}</TableCell>
              <TableCell>{{ runtime.waydroid_version }}</TableCell>
              <TableCell>{{ runtime.patches }}</TableCell>
              <TableCell class="whitespace-normal text-muted-foreground">{{ runtime.modes.join(", ") }}</TableCell>
              <TableCell class="space-x-1">
                <Badge v-if="runtime.default" variant="default">default</Badge>
                <Badge v-if="runtime.instances" variant="secondary">
                  in use by {{ runtime.instances }}
                </Badge>
                <Badge v-if="runtime.cached && !runtime.installed" variant="outline">cached</Badge>
                <Badge v-if="runtime.broken" variant="destructive">broken</Badge>
                <Badge v-if="!runtime.default && !runtime.instances && !runtime.broken" variant="outline">
                  installed
                </Badge>
              </TableCell>
            </TableRow>
          </TableBody>
        </Table>
      </CardContent>
    </Card>
  </section>
</template>
