import { ref } from "vue";
import { defineStore } from "pinia";
import { useDebounceFn } from "@vueuse/core";
import { Channel, invoke, isTauri } from "@tauri-apps/api/core";
import { errorText, loadOverview, rpc } from "@/api/daemon";
import type {
  DaemonStatus,
  EnsureResult,
  Event,
  InstanceDeleteParams,
  InstanceOpParams,
  InstanceOpResult,
  InstanceResetParams,
  InstanceResetResult,
  InstanceSummary,
} from "@/api/generated";
import { useToastStore } from "@/stores/toasts";

export type InstanceAction = "start" | "stop" | "open" | "delete" | "reset";

export const useDaemonStore = defineStore("daemon", () => {
  const daemon = ref<DaemonStatus | null>(null);
  const instances = ref<InstanceSummary[]>([]);
  const loading = ref(false);
  const error = ref<string | null>(null);
  const busy = ref<Partial<Record<string, InstanceAction>>>({});
  const ops = ref<Record<string, { phase: string; done: number; total: number }>>({});
  const opsDone = ref(0);
  const live = ref(false);
  const toasts = useToastStore();
  let connecting = false;
  let channel: Channel<LiveEvent> | null = null;
  // `op.done` can arrive before `waitForOp` is called; keep the outcome briefly.
  const finishedOps = new Map<string, string | null>();
  const opWaiters = new Map<string, (error: string | null) => void>();

  type LiveEvent = Event | { kind: "subscribed" } | { kind: "disconnected" };

  const refreshSoon = useDebounceFn(() => void refresh(), 150);

  async function refresh(): Promise<void> {
    if (loading.value) return;
    loading.value = true;
    try {
      const loaded = await loadOverview();
      daemon.value = loaded.daemon;
      instances.value = loaded.instances;
      error.value = null;
    } catch (reason) {
      daemon.value = null;
      error.value = errorText(reason);
    } finally {
      loading.value = false;
    }
  }

  function find(id: string): InstanceSummary | undefined {
    return instances.value.find((instance) => instance.id === id);
  }

  function apply(event: Event): void {
    if (event.kind === "window.state") {
      const instance = find(event.id);
      if (instance) instance.window = event.window;
    } else if (event.kind === "instance.state") {
      const instance = find(event.id);
      if (instance) instance.state = event.state;
    }
  }

  /// Live updates come from `events.subscribe`; polling covers a dead subscription.
  async function connectEvents(): Promise<void> {
    if (connecting || live.value || !isTauri()) return;
    connecting = true;
    channel = new Channel<LiveEvent>();
    channel.onmessage = (event) => {
      if (event.kind === "subscribed") {
        live.value = true;
        void refresh();
      } else if (event.kind === "disconnected") {
        live.value = false;
        for (const waiter of opWaiters.values()) {
          waiter("daemon event stream disconnected; the operation may still be running");
        }
        opWaiters.clear();
      } else if (event.kind === "daemon.lagged") {
        void refresh();
      } else if (event.kind === "op.progress") {
        ops.value[event.op_id] = { phase: event.phase, done: event.done, total: event.total };
      } else if (event.kind === "op.done") {
        delete ops.value[event.op_id];
        opsDone.value += 1;
        if (event.error) toasts.push(event.error.message);
        const error = event.error?.message ?? null;
        const waiter = opWaiters.get(event.op_id);
        if (waiter) {
          waiter(error);
          opWaiters.delete(event.op_id);
        } else {
          finishedOps.set(event.op_id, error);
          if (finishedOps.size > 64) {
            const oldest = finishedOps.keys().next().value;
            if (oldest) finishedOps.delete(oldest);
          }
        }
      } else {
        apply(event);
        void refreshSoon();
      }
    };
    try {
      await invoke("subscribe", { events: channel });
    } catch {
      live.value = false;
    } finally {
      connecting = false;
    }
    if (!live.value) setTimeout(() => void connectEvents(), 5000);
  }

  async function run<T>(
    id: string,
    action: InstanceAction,
    call: () => Promise<T>,
  ): Promise<T | null> {
    if (busy.value[id]) return null;
    busy.value[id] = action;
    try {
      const result = await call();
      await refresh();
      return result;
    } catch (reason) {
      toasts.push(errorText(reason));
      return null;
    } finally {
      delete busy.value[id];
    }
  }

  const op = (id: string): InstanceOpParams => ({ name: id, pointer: false });

  /// `instance.up` waits for Android to finish booting. Keep the button on the
  /// live state instead, so it stops spinning once the guest container runs.
  function start(id: string): void {
    const instance = find(id);
    if (!instance || instance.state === "starting") return;
    instance.state = "starting";
    void rpc<EnsureResult>("instance.up", op(id))
      .then((result) => {
        if (result.warning) toasts.push(result.warning);
        return refresh();
      })
      .catch((reason) => {
        toasts.push(errorText(reason));
        return refresh();
      });
  }

  function stop(id: string): Promise<InstanceOpResult | null> {
    return run(id, "stop", () => rpc<InstanceOpResult>("container.stop", op(id)));
  }

  function open(id: string): Promise<InstanceOpResult | null> {
    return run(id, "open", () => rpc<InstanceOpResult>("window.open", op(id)));
  }

  function remove(id: string): Promise<InstanceOpResult | null> {
    const params: InstanceDeleteParams = { name: id, force: false };
    return run(id, "delete", () => rpc<InstanceOpResult>("instance.delete", params));
  }

  function reset(id: string): Promise<InstanceResetResult | null> {
    const params: InstanceResetParams = { name: id };
    return run(id, "reset", () => rpc<InstanceResetResult>("instance.reset", params));
  }

  function cancelOp(opId: string): void {
    void rpc("op.cancel", { op_id: opId }).catch((reason) => toasts.push(errorText(reason)));
  }

  /// Resolve with the daemon's error text, or null on success.
  function waitForOp(opId: string): Promise<string | null> {
    const finished = finishedOps.get(opId);
    if (finished !== undefined) {
      finishedOps.delete(opId);
      return Promise.resolve(finished);
    }
    return new Promise((resolve) => opWaiters.set(opId, resolve));
  }

  return {
    daemon,
    instances,
    loading,
    error,
    busy,
    ops,
    opsDone,
    live,
    refresh,
    connectEvents,
    find,
    start,
    stop,
    open,
    remove,
    reset,
    cancelOp,
    waitForOp,
  };
});
