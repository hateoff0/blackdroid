# 0020 – Universal runtime families, GPU-mode mixing and delivery order

- **Status:** accepted
- **Date:** 2026-10-28
- **Decisions:** D1 (runtime bundles), D3 (images), D7 (translators), D18 (GPU modes), D22 (proof)
- **Gate:** S1 multi-instance (A/B proven), S2 NVIDIA (A/B proven)

## Context

blackdroid must be useful on AMD/Intel and NVIDIA hosts. The multi-instance work is a
Waydroid patch set; NVIDIA support is a second, WDN-based runtime. Two questions follow:

1. Can instances with different GPU modes run at the same time?
2. What is the delivery order? The shell and desktop must not block the features that make
   instances useful (ADB and ARM translators).

The experiments answer the first question only partially. A+A, B+B and A+B were run live;
C–G were not. A and B share the NVIDIA vendor image. C, D, E, F and G all require the
**official** vendor image. One `images_path` still points at one `system.img`/`vendor.img`
pair.

## Decision

### Runtime families

Ship two hash-verified runtime families, selected by host capability and overridable:

| Family | Base | GPU |
|---|---|---|
| `stock-multi` | Waydroid + multi-instance patch set, no WDN | Mesa native GL/Vulkan on AMD/Intel |
| `nvidia-multi` | the WDN precondition + multi-instance set | NVIDIA prolapse / glibc-shim / venus |

A bundle manifest declares its Waydroid version, patch hashes, capabilities, required
images and whether WDN is present. Instances record `runtime_id`; the manager can install,
select and roll back bundles without touching `/var/lib/waydroid`. The 0027 runtime patch
makes the root-owned tree follow `WAYDROID_ROOT`, so a bundle never needs a second fork.

The multi-instance patch remains mode-agnostic. GPU mode is an instance/runtime property,
not a branch inside the instance-identity patch.

### Which modes can run together

| Combination | Supported | Why |
|---|---|---|
| A+A, B+B, A+B | yes | proven; same NVIDIA vendor image; no staged root |
| C–G with each other | yes in principle | all use the official vendor image; C/D and E/F have distinct global roots; G has one venus socket |
| A/B with C–G | no with one `vendor.img` | A/B need NVIDIA's image; C–G need the official one |
| A/B + C–G, any pair | only with per-instance image sets | each instance needs its own `images_path`: shared `system.img`, mode-specific `vendor.img` |

Two different staged roots of the same driver, or two isolated venus sockets, are not in
the first slice. A farm that mixes A/B and C–G must allocate the vendor image per instance;
the mode itself stays the same validated cfg tuple.

### Delivery order

1. **Runtime + patch manager and container lifecycle** — families, manifests,
   capabilities, image requirements; `rootd container.start/stop` and the user session make
   the first useful instance.
2. **ADB** — a per-instance adb server and port, keys, install/shell; the user daemon owns it.
3. **ARM translators** — pinned Houdini/NDK blobs, downloaded on request, applied by rootd,
   `abilist` verified.
4. **Shell / desktop** — the Smithay compositor and Tauri UI after the instance is useful
   from the CLI.

ADB precedes translators because the translator check and app install path use the same
guest channel. Shell/desktop precedes neither.

## Consequences

- `bdroid image` and `bdroid runtime` become the first-class managers; an instance cannot be
  created against an unknown bundle or image requirement.
- The image catalog must expose system and vendor independently, with an NVIDIA vendor
  channel and the official channel. The current single shared pair is a development shape.
- Mixed A/B + C–G is a product feature gated on per-instance image sets; it is not promised
  for the first release.
- The runtime manager must refuse a mode whose bundle/image/root prerequisites are absent
  instead of surfacing an opaque Waydroid error.

## Not verified

- C–G simultaneous and mixed C–G farms are unrun.
- Per-instance `images_path` and image binding exist in the daemon; live Waydroid validation
  and mixed A/B + C–G are unrun.
- AMD/Intel `stock-multi` has not been run on an NVIDIA-only test host.

## Alternatives

- One mode per host, one runtime — simplest, but fails the universal-product requirement.
- Mount-namespace GPU isolation for every mode — more invasive than per-instance image sets
  and not justified by the proven failures.
- Shell/desktop first — rejected: it delays ADB and translators that make an instance
  useful, and the shell depends on a stable instance/runtime API.
