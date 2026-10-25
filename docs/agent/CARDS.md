# Task cards

One card = one agent session. Cards are self-contained: a fresh session (after a context
compaction) must be able to finish the card without re-reading the 12-file plan.

**Every card starts with the same preamble:**

1. Read `docs/agent/DIGEST.md` (ground truth, terms, decisions) and `STATE.md`.
2. Evidence rules are binding (D22): a cause is only established by a control run; label every
   claim `verified` (command + raw log path) / `inferred` / `unknown`; a report without raw logs
   is rejected. Environment details come from `ENV.private.md` (outside the repo), never from
   memory — do not write hardware, distro or driver versions into repo files.
3. Long operations: run in the background, write to a log file, poll at most 8 times; if nothing
   changes across polls, stop and report. Never block a single call for more than 2 minutes.
4. Root: only through documented wrappers; log every privileged command with timestamp
   (`YYYY-MM-DDTHH:MM:SS+05:00` + full command) into the spike's `root-cmds.log`. Never create
   global sudoers entries. Never touch persistent host configuration
   (`/etc/...`, systemd units, firewall persistence) — runtime changes only, and revert them in
   the same session.
5. Cleanup: `spikes/S1/cleanup.sh --dry-run` then `--status`; use `--apply` only for the card's
   own instances. The script never deletes instance data.
6. Report: verdict (PASS / FAIL / TBD), per-criterion table, raw log paths, open questions,
   next card to run. Deviations from the plan are proposals (ADR draft), never code.

**Stop conditions (all cards):** a step needs host-persistent changes, a reboot, a driver swap,
a second machine, or a decision the plan marks as human-gated → stop and report; do not improvise.

---

## S2.1 — patch set on stock, one instance

Goal: reproduce the S2.0 control result with our fork patch set (no functional divergence).

Read: `docs/adr/0018`, `docs/adr/0019`, `runtime/patches/s1-on-wdn-v2/{BASE,SERIES,SHA256SUMS}` (v1
is superseded: unreproducible base, F-042, F-052),
`../docs/spikes/S2-control-report.md` (baseline to reproduce), `plan/09` §1.2 (S2.0/S2.1 rows).

Steps:
1. Fresh tree at `BASE`; `git apply --check` then `git am` the series. Record output.
2. Build/install the fork the way the spike packaging does (`spikes/S2/wdn/packaging/aur`).
3. One instance; start container + session; log time to `sys.boot_completed=1`.
4. Run the upstream release-gate battery (same suite, unmodified): stage `gatebin/`, `gatedata/`,
   `gateref/`, `gatepay/` into the instance's host-side data dir
   (`$XDG_DATA_HOME/waydroid-<n>/data/local/tmp/…`, guest path `/data/local/tmp/…`), then run
   the suite's `run-all.sh` with `LD_LIBRARY_PATH=/data/local/tmp/gatepay` through
   `lxc-attach` (needs `export PATH=/system/bin`). Use the vendor's
   `native/release/run-gpu-gfx-gate.sh` as the reference for the staging layout.
5. Record host-side proof: `nvidia-smi --query-compute-apps`, guest `getprop` for
   `ro.hardware.egl|vulkan|gralloc`, `dumpsys SurfaceFlinger` backend line.

Acceptance: same verdicts as the baseline (10/11 `rc=0`; `gl-gradient` failing by ≤1 LSB is the
known upstream reference tolerance); guest Vulkan device is the real GPU (not `llvmpipe`);
boot time logged; no writes to the stock instance dir.

Harness (this host, `/home/user/Downloads/blackdroid/spikes/S2/`, scripts are the only root
channel: narrow sudoers + root-owned 0555 wrappers, journal in `/var/log/bdroid-spike-cmds.log`):
`s21-preflight.sh` (user, read-only, prints the order) → `s21-install.sh` (root) → user
`waydroid session start` (FOREGROUND - Ctrl-C kills the session; keep that terminal open, or
`setsid waydroid session start >/tmp/s21-session.log 2>&1 &`) → `s21-wait.sh` (user, session-liveness poll) → `s21-gate.sh` (root) → `s21-cleanup.sh`
(root). Verdicts print as `GATE <id>: PASS|FAIL` in `spikes/S2/logs-s21/gate-verdict.txt`;
guest-network lines print as `INFO` because stock fails them too (ADR-0019) - they are not an
S2.1 pass condition. The gate refuses to run under host load (needs >=4 GB available RAM, GPU
<=20 % util, <=2 GB used): the 11-case battery's wall time is only comparable to the S2.0
baseline (227 s) on a quiet GPU. The 16 GATE ids: container_running, patch_set_installed,
boot_completed, boot_under_5min, gpu_device_nodes_in_guest, guest_nvidia_egl_gralloc,
surfaceflinger_not_swiftshader, gpu_render_evidence (a guest binary in
`nvidia-smi --query-compute-apps`, immune to host GPU users), battery_ran_all_cases (11 cases and
the `total_seconds` marker), battery_no_new_failures, gradient_within_baseline_tolerance,
gl_dmabuf_pass, vulkan_cases_pass, data_marker_roundtrip, suite_no_host_oom.
`s21-rollback.sh` restores the stock manager tree from
`/var/lib/bdroid-spike/waydroid-stock`.

Baseline facts to reproduce (S2.0, stock, `spikes/S2/logs/`): `sys.boot_completed` ~2 min;
10/11 battery cases `rc=0`; `gl-gradient` fails by 1 LSB (160/4096 px); Vulkan device
`example-gpu (NVK NV1B5)`; SurfaceFlinger `GLES: … ANGLE …`, no SwiftShader;
`/dev/nvidia0` in the guest; guest IPv4 absent on stock (empty dnsmasq lease).

Stop: patches do not apply cleanly; battery cannot be staged; GPU path falls back to software.

---

## S2.2 — two guests on one GPU; D18 test (harness ready)

Goal: two instances render simultaneously on one NVIDIA GPU; no leaks; teardown clean. This card
also answers **D18**: can the *unmodified* upstream `waydroid-nvidia-setup` serve a second instance?

Read: S2.1 card above (gate, net rules, baseline), `docs/adr/0019`, `spikes/S1/counters.sh`.

**Blocker (F-045):** the v1 net patch put every bridge's rules in the host-shared nft table `lxc`, so
starting guest B flushed guest A's NAT/forward/masquerade rules and stopping either deleted both.
**Resolved in v2** (card "S1 patch-set re-export", invariant I5): the set is now 15 patches,
14 files, +201/−81, tip `7092702` on branch `spike/s1-v2` (`spike/s1` is the obsolete v1 line, F-065);
`sh spikes/S1/patchset-gate.sh` prints `GATE PASS` 15 of 15 and `sh spikes/S2/s2-invariants.sh
<applied-tree>` prints `INVARIANTS PASS` (I2, I3, I3b, I5; F-064). The bridge octet is a persisted
per-instance allocation, not a name hash (F-063).

Harness, `spikes/S2/` (self-checked: `sh -n` + verdict logic positive/negative):
- `s22-run.sh` installs the set under test **before** anything else (in phase `prepare`, via
  s21-install.sh): it swaps `/usr/lib/waydroid/{tools,data}` to `spikes/S1/v2-work/` (the v2 tree
  rebuilt by `spikes/S1/v2-rebuild.sh`, clean tip `7092702`, no venus hunk) and refuses to proceed
  unless **every path the package ships hashes like the tree under test** (`s21-hashgate.sh`,
  sha256 from the package's own mtree; F-057 — symbol greps alone let a tree that was not the set
  under test through once). `tools/helpers/nvidia_native.py` is package content, not fork content,
  so the install restores the pristine package copy and requires it to match
  (F-054) — that is the D18 "unmodified upstream GPU generator" condition. Roll back with
  `sh spikes/S2/s21-rollback.sh` (stock backup from the first install).
- `s22-ns-setup.sh <inst> [setup args]` (root) — the D18 test. First argument = the instance name,
  the rest passes verbatim to `waydroid-nvidia-setup` (no args = GPU auto-detect; `--force` = restage).
  Runs upstream `waydroid-nvidia-setup` untouched in
  a private mount namespace: bind `/var/lib/waydroid/<inst>/lxc/waydroid-<inst>` →
  `/var/lib/waydroid/lxc/waydroid`, bind `~/.local/share/waydroid-<inst>` → `~/.local/share/waydroid`,
  `PATH` shim mapping `systemctl {start,stop,is-active} waydroid-container` to
  `lxc-{start,stop,info} -P /var/lib/waydroid/<inst>/lxc -n waydroid-<inst>`. Why binds suffice: the
  setup hardcodes `lxc-config /var/lib/waydroid/lxc/waydroid/config`; that shared cfg carries no
  per-instance paths (data/rootfs come from `set_instance`, patches 0001+0002), and
  `/var/lib/waydroid/images` is shared and already NVIDIA-staged (`is_our_image` → no restage, no
  container stop). Guard: stop the default container before this run (the setup stops containers
  when it restages).
- `s22-gate.sh` (root) — per-instance prerequisites, then the two S2.1 suites **concurrently**
  (GPU contention), then machine GATEs appended to `spikes/S2/logs-s22/verdict.txt`:
  `gate_<inst>_all_pass` (`total_failures: 0`), `gate_<inst>_battery_ran`,
  `gate_<inst>_boot_completed` (×2), `isolation_writes_invisible_cross` (marker written in one
  guest's `/data` must not read in the other), `gpu_processes_from_both_guests` (`nvidia-smi`
  processes mapped to each container's cgroup), `host_no_leak_growth` (host waydroid mount count),
  `both_containers_running`.
- `s22-cleanup.sh` (root) — net rules for every bridge, guest marker removal, leaked-spec sweep.
- `s22-start.sh <inst>` (root) — brings a non-default instance up. Starts the **supervisor**
  (`waydroid -n <inst> container start`: per-instance binderfs mount, overlay rootfs and `lxc-start`
  need CAP_SYS_ADMIN, the host sudoers is narrow) detached, then the **instance's own session client**
  as the owner (`waydroid -n <inst> session start`, via `runuser`). The supervisor only owns its D-Bus
  name and waits in epoll; the session client calls `Start()` and drives first boot, so starting the
  supervisor alone leaves the container STOPPED forever (observed 2026-10-22; ev: FACTS.md F-015,
  F-016): 12 min idle, empty log.
  Logs `/var/log/bdroid-spike-s22-{daemon,session}-<inst>.log` — root-owned dir, because a user-owned
  file of the same name in sticky `/tmp` made root's redirect fail with `EACCES` — and
  `PYTHONUNBUFFERED=1`, because Python block-buffers stdout into a file and the log was empty for the
  whole first boot. Kills stale per-instance `waydroid -n <inst> {container,session} start` processes
  first (a leftover supervisor holds the D-Bus name; the stock unit has no `-n`, so it is not
  matched). Polls up to 600s for RUNNING. `HOME`/`XDG_DATA_HOME` pinned to the instance owner keeps
  the `/data` bind inside the user's tree (as baked in the pre-generated `config_session`); the tree
  is chowned back afterwards. Instance name is validated.
- `s22-status.sh [inst]` (root, **read-only**) — answers "why is the container not RUNNING?":
  supervisor liveness and where it blocks (process state, `wchan`, unix sockets, 5s `strace` sample),
  per-instance waydroid log tail, supervisor/session log tails, `waydroid-container` journal tail,
  owned `id.waydro.*` names on the system bus, staging layout, `.bootcomplete`, bridges. Safe to run
  while a start is in flight.
- `s22-preflight.sh [inst]` (self-elevating, **read-only**) — seconds. Machine-checks the known
  blockers in the order they killed previous runs: setup integrity hashes (F-018, F-019), unit
  enabled, instance `waydroid.cfg`, per-instance D-Bus policy, staging marker, GPU nodes, Wayland
  socket (F-032), RAM/disk floors (F-030, F-031), live net-rule state (F-033), and whether the
  installed manager is the set under test (`s21-hashgate.sh`, F-057; FAIL is expected pre-install). Prints
  `PREFLIGHT PASS/FAIL (n)`.
- `s22-run.sh [inst]` (self-elevating) — **single entry point**, four resumable phases
  (`prepare boot measure collect`, contract in F-062): preflight → install (v2 set, hash-gated) →
  unit restart → default session (stale clients stopped first, F-059) → bounded instance boot →
  counters base → D18 ns-setup → gates → counters snap → cleanup. `--plan` prints the exact sudo
  command and runs nothing; `--from <phase>` resumes. Every leaf's rc lands in
  `spikes/S2/logs-s22/phases.txt`, and `verdict.json` (phase rc, gate pass/fail counts, the D18
  verdict, counters, `boot_resume_needed`) is written by the exit trap, so it exists after an abort.
  The archived `spikes/S2/logs-s22/s22-<time>.tgz` printed at the end is **the deliverable**.
- `s22-fixture.sh` (root-free, ~6 s) — runs the driver end to end against stub leaves and asserts
  phase order, resume semantics, the "setup unreachable" D18 case, and that `--plan` runs nothing:
  `sh spikes/S2/s22-fixture.sh` → `fixture: 22 ok, 0 failed` (F-061). Run it **before** scheduling
  any root run; it is the only way to exercise the harness without touching the host.

Steps (this host, 2026-10-22: `inst1`/`inst2` exist from the S1 spike; their
`images/{system,vendor}.img` are byte-identical to the shared NVIDIA-staged
`/var/lib/waydroid/images/` — hash-verified, so no `init` is needed). Step 0 is the machine path;
steps 1-6 are the same phases by hand, for resumes and for knowing what each phase means:
0. **Free the host first** (F-066): stop the local model server (`example-host-a`, `example-host-b` —
   measured at <rss> GiB RSS and <used> MiB of the GPU's <vram> MiB). Confirm with `free -m` and
   `nvidia-smi --query-compute-apps`. Preflight will NOT stop a loaded host — its RAM floor is 2 GiB,
   so it prints `ok ram <available> of <total> MiB (swap: …; top: <rss>G example-host-a)` and proceeds
   (`spikes/S2/s22-preflight.sh:82`): stopping the server is a human prerequisite, and its evidence is
   that `top:` field in `preflight.txt`. Then root-free `sh spikes/S2/s22-fixture.sh` (22 ok),
   `sh spikes/S2/s22-run.sh inst2 --plan`, then `sudo sh spikes/S2/s22-run.sh inst2` in an interactive
   terminal (first boot 5-10 min; exit 75 → paste back the printed `--from boot` command). Send back
   the printed `.tgz` and `verdict.json`.
1. root: `systemctl restart waydroid-container`. The unit's daemon keeps a tracked-session record;
   after an interrupted start it refuses new ones — `RuntimeError: Already tracking a session` at
   `container_manager.py:158` (observed 2026-10-22; ev: FACTS.md F-029) — and the default container
   stays STOPPED.
2. user: `waydroid session stop` **first** — a stale client (from an earlier run) makes a new one
   print "Session is already running" and exit, so the container stays STOPPED (F-059). Then
   `setsid waydroid session start >/tmp/s22-i1.log 2>&1 &`, and `waydroid status` must show the
   default container RUNNING (Session.Start starts the container as well).
3. root: `sh spikes/S2/s22-ns-setup.sh inst2` — the D18 run of the unmodified upstream setup.
4. root: `sh spikes/S2/s22-start.sh inst2` — starts the supervisor and the instance's session
   client, both detached. The poll is bounded at 120s (AGENTS addendum): if the container is not
   RUNNING it exits 75 with the state, and re-running the same command **resumes** the wait without
   killing a live start. A first start needs 5-10 min (guest APEX rebuild; suspected memory
   pressure, F-031). Diagnosis while it runs: `sh spikes/S2/s22-status.sh inst2` (root, read-only).
   Never Ctrl-C: SIGINT is Session.Stop, which stops the container (F-001).
5. root: `mkdir -p spikes/S2/logs-s22 && sh spikes/S2/s22-gate.sh | tee spikes/S2/logs-s22/gate.txt`
   → read `spikes/S2/logs-s22/verdict.txt` (10 GATE). The gate adds the per-instance bridge net
   rules (ADR-0019) itself; instance 2 runs with its own session client (a second compositor window).
6. root: `sh spikes/S2/s22-cleanup.sh` — sweeps firewall rules from the live ruleset, so it also
   clears rules whose bridge `waydroid session stop` already destroyed.

D-Bus, corrected 2026-10-22 (the earlier note in this card was wrong): the S1 spike installed
`/etc/dbus-1/system.d/waydroid-s1-<inst>.conf` on this host (`<policy user="root"><allow
own="id.waydro.Container-<inst>"/>` + send/receive), so the root supervisor **does** own
`id.waydro.Container-<inst>` and it appears in the system bus `ListNames` (observed). Nothing on this
host blocks the per-instance session client — and that client is not optional: it is what starts the
container (step 4). For the product the requirement is unchanged: one static
`own_prefix="id.waydro.Container"` in the upstream policy (plan 02 §4, ADR proposal), not per-instance
conf files; the files on this host are spike-only artifacts and must not be treated as the design.

Extra machine checks the card demands beyond the harness (run by hand, record in the report):
`sh spikes/S1/counters.sh > base.txt` before and `> snap.txt` after ≥20 start/stop cycles, then
`cargo run -p xtask -- integ --baseline base.txt --current snap.txt`; stopping A must leave B
running (`sys.boot_completed` + one battery case on B after A stops).

Acceptance: all 10 harness GATEs PASS; concurrent suites finish with no new battery failures and
GPU processes from both containers in the same `nvidia-smi` window; extra checks PASS.

Stop / real finding: if instance 2 renders in software (Vulkan `llvmpipe`, SwiftShader), the D18
blocker is the shared per-user host renderer (`wd_manager`, `venus` socket,
`/tmp/waydroid-nvidia/properties` is one path per user) — that is a design fact, not a script bug:
write it as an ADR proposal (per-instance socket/props dir, renderer multi-client) and stop.
Rule out host occupancy **before** writing that ADR: a model server holding <used> GiB of the <vram> GiB
GPU leaves no room for a second context (F-066), and the venus server is already `--multi-clients` on
one shared socket by upstream design (F-067), so "instance 2 renders in software" measured on a
loaded host is not evidence about the renderer's multi-client capability.
The per-instance NVIDIA pieces the upstream setup cannot serve (it writes GPU props and
`lxc.config_nodes` for the *default* container path only) are product scope, not fork patches: they
are recorded as an open item in `docs/adr/0018` and must never be smuggled into the S1 patch set.
If a second guest makes the first lose its GPU context, record that too: it changes D18's scope.

---

## S2.3 — driver change detection

Goal: after the NVIDIA driver version changes, a start must refuse with a precondition error and
a repair hint, not start a broken guest.

Read: `plan/02` §6 (GPU modes, driver binding), `spikes/S2/wdn/pkg/waydroid-nvidia-bin/usr/lib/
waydroid-nvidia/driver-update-note`, `native/dev/driver-mode`.

Steps: record `/sys/module/nvidia/version` and the vendor's recorded mode/driver files; change
**only the recorded version file** (do not reload kernel modules, do not reboot) and start the
instance; observe verdict, message and exit code.

Acceptance: start refuses with `E_PRECONDITION` (or upstream's equivalent), names the expected
and found version, and suggests the refresh action; after restoring the file, start succeeds.

Stop: if a real driver swap is required to reproduce (module reload/reboot) → stop, report.

---

## S2.4 — upstream setup wrapped in a mount namespace (D18)

Goal: run the unmodified upstream `waydroid-nvidia-setup` with `/var/lib/waydroid` bind-mounted
to an instance dir; the wrapper is what we ship.

Read: `plan/02` §6.3, `spikes/S2/wdn/pkg/.../usr/bin/waydroid-nvidia-setup`, `docs/adr/0018`.

Steps: snapshot the stock dir (mtimes + hashes of the files setup writes);
`unshare -m` + `mount --rbind <instance-dir> /var/lib/waydroid`; run setup with the same arguments
as S2.0; compare outputs; verify the stock dir is untouched and the instance dir contains the
produced vendor image and mode files.

Acceptance: setup completes with no patch to its source; stock dir byte-identical afterwards;
instance boots with the produced image (S2.0 acceptance applies).

Stop: setup requires network writes to fixed host paths that cannot be redirected (record them —
that narrows D18 to the "port a subset" branch).

---

## S1 acceptance — machine criteria

Goal: close ADR-0018's "not verified" list; the verdict becomes a machine-checked gate.

Read: `docs/adr/0018` (Not verified section), `plan/09` §1.2 S1 row, `spikes/S1/{RUNBOOK,cleanup.sh,logs/}`,
`docs/adr/0019`.

Steps: ≥ 20 start/stop cycles of two instances with baseline-diff counters (list in S2.2 step 4);
≥ 5 repeated `adb connect` per instance; boot time per cycle logged; "stop A leaves B" check;
`/data` isolation (marker file in A invisible from B, both host-side and guest-side views);
`/proc/mounts` masking check (host metadata must not be visible in the guest); AppArmor profile
presence on the host; second OS/kernel run is a follow-up on other hardware.

Acceptance: `cargo run -p xtask -- integ --baseline base.txt --current snap.txt` exits 0 (no
counter grew; base taken on an idle host, snap after the last cycle; snapshots saved under
`spikes/S1/logs/`), and every criterion above has a `verified` log line (boot time per cycle,
`adb connect` repeats, isolation and `/proc/mounts` checks).

Patch-set base, updated 2026-10-23 (ev: FACTS.md F-039, F-040, F-041, F-042): the series' declared base
is `a33a5c0` — the commit the wdn package builds and wdn's own waydroid base — not tag 1.6.3, which is
only the pin of the local `refs/waydroid` clone. The gate is `sh spikes/S1/patchset-gate.sh`
(`git apply` of the SERIES on a33a5c0 + wdn's shipped 0001). It FAILED: 5 of 12 on wdn rc10's 0001
(F-042's "4 of 12" is the stale count; the 2026-10-23 re-run gives 5, `spikes/S1/logs/patchset-gate-v2-20261023.log`
runs the v1 set as the negative control), and the recorded local base commit is absent from
the object store. Upstream main is +5 from a33a5c0 and touches `tools/__init__.py` and
`tools/helpers/lxc.py` (2 of the 13 v2 files); wdn rc10 moves the setup, the gate and SELinux support
(F-040), so moving the base is an ADR, not a chore.

Stop: any counter grows monotonically across cycles (leak) → stop, report with data; no AppArmor
on the host → record `unknown`, do not simulate.

---

## S1 patch-set re-export (reproducible base) — DONE 2026-10-23

Goal: `sh spikes/S1/patchset-gate.sh` exits 0 on a base anyone can rebuild.
Outcome: `runtime/patches/s1-on-wdn-v2/` = 14 patches (11 instance-scoped from `spike/s1` + 3 fixes:
I3, I3b, I5), gate `GATE PASS` 14/14, `INVARIANTS PASS` on the ported tree, and the export proven
end to end: `git apply` wdn 0001 → commit → `git apply --check s1-on-wdn-v2.patch` → `git am -3
$(sed "s|^|<dir>/|" SERIES)` = 14 commits, clean tree (F-052). The wdn precondition must be
**committed**, not left in the working tree, or `git am` refuses (dirty index, lxc.py).

Read: `runtime/patches/s1-on-wdn-v2/BASE` (its `unverified:` lines), `spikes/S1/patchset-gate.sh`,
FACTS.md F-042, F-043, F-044, `spikes/S1/logs/patchset-gate-20261023.log`.

Steps: base = `a33a5c0` + wdn rc10 `patches/waydroid/0001-nvidia-integration.patch`; rewrite BASE to
record only resolvable commits (the local sha `18004a4` and the `0001-lxc-nvidia-native-mounts.patch`
precondition are gone — F-042); port the instance-scoped hunks from branch `spike/s1` onto that base
as new commits (the branch is the source of the changes, not of the context: patches 0001, 0005, 0006
fail on every wdn version because their lxc.py context is private, F-044); drop patch 0012, whose
target `tools/helpers/nvidia_native.py` exists only in the private S2 tree (F-043) — GPU scope moves
to the S2 area; re-export as `s1-on-wdn-v2` (SERIES, BASE, loc line, `exported:` date).

Fix list the ported set must carry, machine-checked by `sh spikes/S2/s2-invariants.sh <tree>` (fails
on `spikes/S2/wdn-waydroid` today; ev: FACTS.md F-045, F-046, F-047, F-048):
- `tools/helpers/lxc.py:578`, `tools/actions/initializer.py:138`, `tools/actions/upgrader.py:37` —
  the lxc dir is `defaults["lxc"]/<container_name>`, never the literal `waydroid` (I3). Stock 1.6.3
  has four such sites (lxc.py:144,212 too), which the instance patch already converts.
- `tools/actions/bugreport.py:126-130` — five hardcoded `/var/lib/waydroid/*` paths: `waydroid -n
  inst2 bugreport` collects the **default** instance's cfg/log/prop/base.prop/lxc dir, so diagnostics
  leak across instances (I3b).
- `data/scripts/waydroid-net.sh:124,131,139,256,258,263` — nft tables `ip lxc`, `ip6 lxc`, `inet lxc`
  are flushed/deleted wholesale: name them per bridge (`lxc-$vnic`) and flush only your own (I5).
- Keep `rootfs` per instance in v2: the overlay's lowerdir is `defaults["overlay"]:defaults["rootfs"]`
  and the union is mounted **at** `rootfs`, so sharing the extracted image needs a per-instance merged
  mountpoint = separate refactor. v2 cost: one extracted system+vendor copy per instance (F-034);
  plan 05's "shared read-only images" stays a follow-up card.
- Dropping 0012 (GPU scope, F-043) loses nothing in `prolapse` mode (venus is unused there); in
  `venus` mode two guests collide on `/run/waydroid-venus/venus.sock`, so the per-instance socket
  (patch 0012's hunk) returns as an **S2-scoped** patch, with per-instance `wd-venus.service`.
- `waydroid-net.sh` already keys bridge run dir, dnsmasq pid and lease file on the bridge name
  (`/run/waydroid-lxc-$vnic`, `/var/lib/misc/dnsmasq.$vnic.leases`) — nothing to do; its `cksum % 15`
  octet allocator can collide and says so in its own `shortcut:` comment (F-048).

Acceptance (met): `sh spikes/S1/patchset-gate.sh` prints `GATE PASS` for all 14; the v2 SERIES is 14
patches (11 instance + 3 fix); BASE names no absent objects;
`sh spikes/S2/s2-invariants.sh <ported-tree>` prints `INVARIANTS PASS` (I2, I3, I3b, I5).
In the ported tree I3 has 2 sites, not 3: `lxc.py:578` is wdn's private nvidia-mount hunk (F-043).
The I3b fix uses `args.log`/`args.config`/`args.work`, the codebase's own per-instance convention.

Stop: a hunk that cannot port without a private file → stop, record the file and the hunks, propose
the scope split as an ADR; do not invent context to make the gate green.


## H1 — harness refactor (bench repo)

Seven sub-cards; one sub-card = one session, in order. Commit, update `STATE.md`, report, stop.
Rules: ONE script path per human command (host shell is fish); a STEP that says STOP means stop.

### Decisions already made (do not re-open; deviations = ADR proposal)

- A1. `tools/bdroid-instance.sh` is the ONLY way to prepare or check an instance
  (`prepare <name>`, `check [name...]`, `thaw <name>`, `rules <name>`). Harness phases call it.
  They never re-implement its steps (cfg keys, symlink, `upgrade -o`, DHCP rules).
- A2. `tools/waydroid-net-octet.sh` is the shared allocator of the bridge third octet. Name only.
  State dir: `/var/lib/waydroid/.octets` (one dir for all instances).
- A3. Patch set v2 is the only live set. v1 is removed after `s21-gate.sh` is migrated (H1.4).
- A4. D18 is a MEASUREMENT. The harness records its verdict and continues. Never abort on it.
  Never touch the default container or the shared `images/` from the D18 step.
- A5. Do not move or rename anything under `spikes/` in this card. `FACTS.md` `ev:` paths and
  `s22-run.sh` point there.
- A6. `LOG.md` stays as is until H1.7 and needs a human OK first.

### H1.1 — intake (no root, no code)

Read: `STATE.md`, `FACTS.md` (tail 40). The human saves the evidence first:
`sudo sh tools/bdroid-instance.sh check > spikes/S2/logs-s22/bdroid-check-20261025.txt`
(if the file is missing: STOP and ask for it).

Steps:
1. Append these to `FACTS.md` (next free `F-nnn`, format from its header). `ev:` is the file above.
   - observed: `default` and `inst2` both pass `check`: system_server stable, netd and
     surfaceflinger running, DHCP lease, ping 1.1.1.1.
   - observed: inst2 was `FROZEN` (Session RUNNING, Container FROZEN) and `lxc-attach` into it hung;
     `thaw` brought it back. Cause of the freeze: **hypothesis**, `check:` run
     `sh tools/bdroid-instance.sh check inst2` again after 10 min idle. Do NOT write "idle
     suspend" as a cause; `grep -i freez /tmp/inst2.log` found nothing.
   - observed: `default` and `inst2` have the same guest MAC `00:16:3e:f9:d3:03`.
   - observed: `inst1` has no GPU keys and no NVIDIA-layer symlink, and is STOPPED.
   - observed: `/var/lib/waydroid/before-vendor-image-*` (5 dirs) hold only a cfg, no lxc dir.
2. Update `STATE.md` (≤60 lines): the S2.2 "Now" block must say both guests are healthy by hand-made
   fixes, and the next work is this card. Move nothing else.
3. `sh tools/doclint.sh`.

Acceptance: doclint passes; `git diff --stat` touches only `FACTS.md` and `STATE.md`.

### H1.2 — tools in, tidy

Human, once: `cp ~/Downloads/bdroid-instance.sh ~/Downloads/bdroid-instance-test.sh ~/Downloads/waydroid-net-octet.sh ~/Downloads/net-octet-test.sh ~/Downloads/tidy.sh .`
(from the bench repo root). Then the agent:

1. `mkdir -p tools`, then `mv` the four tool scripts into `tools/`. Keep `tidy.sh` in the root.
2. `sh tools/bdroid-instance-test.sh` must print `15 ok, 0 failed`.
   `sh tools/net-octet-test.sh` must print `10 ok, 0 failed`. Any other number: STOP.
3. `sh tidy.sh` (dry run). Paste the output into the report.
4. `sh tidy.sh --apply` (no `--patches`). Then `sh tools/doclint.sh`.
5. Commit: `chore: tidy bench repo, add tools/`.

Acceptance: both tests green; no dangling references reported; doclint passes;
tag `pre-cleanup` exists (undo path).

### H1.3 — docs: one rule file

Goal: `AGENTS-ADDENDUM.md` stops being a second place for rules.

1. Read both files. List rules that exist in both (by meaning). Put the list in the report.
2. Append the addendum's unique content to `AGENTS.md` under `## Appendix: long-form rules`,
   keeping the heading structure. Do not renumber the "Stop rules" 1–8.
3. Replace `AGENTS-ADDENDUM.md` by a 3-line stub pointing to the appendix. Delete it in H1.7.
4. Fix `AGENTS.md` Map entry "Long-form rules".
5. `sh tools/doclint.sh`, commit.

Acceptance: `grep -c` of every stop-rule number 1–8 in `AGENTS.md` is unchanged; doclint passes.

### H1.4 — migrate `s21-gate.sh` to v2, retire legacy patch sets

Read: `spikes/S2/s21-gate.sh`, `spikes/S2/logs-s21/preflight.txt`, `runtime/patches/s1-on-wdn-v2/{BASE,SERIES,SHA256SUMS}`.

1. In `s21-gate.sh` and its comments, replace the v1 set name by `s1-on-wdn-v2`. Only the name/paths.
   If the script uses a v1-only hash or file, STOP and report it.
2. `sh -n spikes/S2/s21-gate.sh`. No root run is needed; record in `FACTS.md`:
   `hypothesis: s21-gate.sh works with v2 unchanged`, `check:` the next S2.1 gate run.
3. `git grep -n 's1-on-wdn-v1'` outside `FACTS.md`, `LOG.md`, `logs-*`, `docs/adr/`: each hit gets
   fixed (v2) or reported.
4. `sh tidy.sh --apply --patches` is refused on `pre-cleanup`: delete the tag
   (`git tag -d pre-cleanup`) after H1.2 is committed, then run it. It drops `s1` and `s1-on-wdn`.
5. In the nested repo: `git rm -r runtime/patches/s1-on-wdn-v1` (tag `legacy-patches` already
   exists from step 4). Fix `runtime/patches/README.md` and the `CARDS.md` mentions.
6. Fix the `AGENTS.md` Map entry to `s1-on-wdn-v2`.

Acceptance: only `s1-on-wdn-v2` is left in `runtime/patches/`; `git grep s1-on-wdn-v1` outside the
excluded files is empty; `xtask integ` passes (`cargo run -p xtask -- integ`).

### H1.5 — product patch 0015: shared octet and per-instance MAC

Why: `cksum % 15` in the net shim can collide; the guests share one MAC. Both were manual fixes.
Read: `docs/adr/0018`, `docs/adr/0019`, patch 0003 (`waydroid-net.sh`), `tools/waydroid-net-octet.sh`,
`tools/net-octet-test.sh`, the card section "S1 patch-set re-export".

1. Fresh tree at `BASE`, apply v2 (`git am`), as in the re-export card.
2. In `data/scripts/waydroid-net.sh` take the third octet from
   `waydroid-net-octet.sh <name>` (name only; state dir comes from the environment or the default
   `/var/lib/waydroid/.octets`). Install the script next to `waydroid-net.sh` through the same
   packaging path. Remove the `cksum` computation. On `free`, call `waydroid-net-octet.sh free <name>`
   from the instance-removal path.
3. MAC: find the single place where `lxc.net.0.hwaddr` is generated (`grep -rn hwaddr` in the tree).
   If there is not exactly one place: STOP. For a named instance, the last byte is the octet in
   hex (241 -> `f1`); the default instance keeps its current MAC.
4. Add a root-free test for both (name -> octet, name -> MAC) next to the other helper tests.
5. Commit as ONE new patch `0015`; re-export with the card's procedure (`BASE`, `SERIES`,
   `SHA256SUMS`, `git diff` of tips). The first 14 patches stay byte-identical.

Acceptance: new test green; `xtask integ` green; `sha256sum -c SHA256SUMS` OK.
Runtime proof is a human step: `sudo sh tools/bdroid-instance.sh check` shows no `duplicate guest MAC`
warning and bridges on distinct subnets. Until then the claim is `inferred`, not `verified`.

### H1.6 — `s22-run.sh`: plan mode, fixture tests, four phases

Read: `spikes/S2/s22-run.sh` and the other `s22-*.sh`, `docs/agent/CARDS.md` section S2.2.

Part A (no behaviour change; own commit):
1. Add `--plan`: print each phase, what it will do, and the host state it needs. No root, no side
   effects, exit 0.
2. Add `spikes/S2/test/s22-fixtures.sh`: fake `waydroid`, `lxc-info`, `lxc-attach`, `pgrep` in a temp
   `PATH`, root-free. Cases (each must be a named check): stale session client; container FROZEN;
   `config_nodes` without NVIDIA entries; instance not initialised. Each case: the phase either
   repairs the state (`ensure_*`) or stops with a message naming the cause.

Part B (own commit, after the human reviews Part A):
3. Collapse to four phases: `prepare` (calls `tools/bdroid-instance.sh prepare` for default and
   inst2, restarts the unit, clears stale sessions), `boot` (default, inst2; wait with
   `tools/bdroid-instance.sh check`, never a bare `lxc-attach`), `measure` (counters, D18 verdict,
   gate), `collect` (tgz, cleanup in a `trap`, always runs).
4. Replace `--from` by one state file `logs-s22/state.json`; each phase is idempotent.
5. Guards that abort become `ensure_*` (repair, or fail with a named reason).

Acceptance: `sh spikes/S2/test/s22-fixtures.sh` green without root; `sh spikes/S2/s22-run.sh --plan`
lists exactly the four phases. A root run is NOT part of this card (human-gated).

### H1.7 — verdict.json, ADR draft, docs generation

1. `collect` writes `verdict.json` into the tgz: phases and exit codes, tree and generator hashes,
   patch-set `SERIES` hash, D18 status, counters before and after, results of `check`.
   Add a fixture test that validates the keys of a fake run.
2. Draft `blackdroid/docs/adr/0020-d18-verdict.md` from `template.md`, status `proposed`. Wording of
   the measured fact only: the unpatched NVIDIA layer reads `lxc/waydroid/config_nodes` and has no
   `-n NAME`. No decision, the human decides.
3. With the human's OK only: make `LOG.md` generated from `FACTS.md` + run archives
   (`tools/log-gen.sh`), delete `AGENTS-ADDENDUM.md`, archive the old `LOG.md` to `docs/archive/`.

Acceptance: fixture test green; the ADR exists and says `proposed`; doclint passes.

### Stop conditions (this card)

A step needs root or a reboot; a test count differs from the one stated; a grep that must find
exactly one place finds none or several; a deviation from A1–A6 is needed; the same step fails 3
times. Report with the raw output.

### Report (every sub-card)

Verdict (PASS / FAIL / TBD), per-step table, raw output paths, what was NOT run, next sub-card.

## Report template

```
Card: <id>   Date: <ISO>   Model: <agent model>
Verdict: PASS | FAIL | TBD
Criteria:
  <criterion>  ->  PASS/FAIL  [<verified|inferred|unknown>]  evidence: <command> → <log path>
Environment: from ENV.private.md (do not restate in the repo)
Raw logs: <paths>
Root commands: <path to root-cmds.log>
Reverted: <runtime changes rolled back, how>
Findings (new): <what the plan did not predict>
Proposed ADR (if any): <title + one-paragraph rationale>
Next: <card id>
```
