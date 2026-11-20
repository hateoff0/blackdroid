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
import type { ImageView } from "@/api/generated";

const view = ref<ImageView | null>(null);
const loading = ref(false);
const error = ref<string | null>(null);

function megabytes(bytes: number): string {
  return `${Math.round(bytes / 1024 / 1024)} MB`;
}

async function refresh(): Promise<void> {
  if (loading.value) return;
  loading.value = true;
  try {
    view.value = await rpc<ImageView>("image.view", {});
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
        <h1 class="text-xl font-semibold">Images</h1>
        <p class="mt-1 text-sm text-muted-foreground">
          Installed, cached and catalog system/vendor pairs.
        </p>
      </div>
      <Button variant="outline" size="sm" :disabled="loading" @click="refresh">
        <RefreshCw :class="{ 'animate-spin': loading }" />
        Refresh
      </Button>
    </header>

    <Alert v-if="error" variant="destructive">
      <AlertTitle>Cannot read the image inventory</AlertTitle>
      <AlertDescription>{{ error }}</AlertDescription>
    </Alert>

    <Card>
      <CardHeader>
        <CardTitle>Image sets</CardTitle>
        <CardDescription>
          From image.view<template v-if="view?.source"> · catalog {{ view.source }}</template>
          <template v-if="view?.from_cache"> · cached catalog</template>.
        </CardDescription>
      </CardHeader>
      <CardContent>
        <Alert v-if="view?.catalog_error" class="mb-4">
          <AlertTitle>Catalog unavailable</AlertTitle>
          <AlertDescription>{{ view.catalog_error }} Local rows are still shown.</AlertDescription>
        </Alert>
        <div v-if="loading && !view" class="space-y-2">
          <Skeleton class="h-8 w-full" />
          <Skeleton class="h-8 w-full" />
        </div>
        <p v-else-if="!view?.images.length" class="text-sm text-muted-foreground">
          No images yet. Download one with <code>bdroid image download</code>.
        </p>
        <Table v-else>
          <TableHeader>
            <TableRow>
              <TableHead>ID</TableHead>
              <TableHead>Android</TableHead>
              <TableHead>Variant</TableHead>
              <TableHead>Channel</TableHead>
              <TableHead>Size</TableHead>
              <TableHead>State</TableHead>
            </TableRow>
          </TableHeader>
          <TableBody>
            <TableRow v-for="image in view.images" :key="image.id">
              <TableCell class="font-medium">{{ image.id }}</TableCell>
              <TableCell>{{ image.android }}</TableCell>
              <TableCell>{{ image.variant }}</TableCell>
              <TableCell>{{ image.channel }}</TableCell>
              <TableCell class="text-muted-foreground">
                {{ megabytes(image.system_size + image.vendor_size) }}
              </TableCell>
              <TableCell class="space-x-1">
                <Badge v-if="image.installed" variant="default">installed</Badge>
                <Badge v-if="image.cached && !image.installed" variant="secondary">cached</Badge>
                <Badge v-if="image.available && !image.cached && !image.installed" variant="outline">
                  catalog
                </Badge>
                <Badge v-if="image.broken" variant="destructive">broken</Badge>
                <span v-if="image.used_by.length" class="text-xs text-muted-foreground">
                  used by {{ image.used_by.join(", ") }}
                </span>
              </TableCell>
            </TableRow>
          </TableBody>
        </Table>
      </CardContent>
    </Card>
  </section>
</template>
