# `runtime/patches` — exported patch sets

Exported artifacts of the P0 pre-integration experiments, kept here so they survive the experiment worktrees.
These are **not** product code: they are the upstream-diff material that M1.4
(bundle build, `runtime install/use`, drift-watch) consumes.

Each directory:

| File | Meaning |
|---|---|
| `BASE` | upstream repo, tag/commit the set is cut against, and preconditions (foreign patches that must be applied first) |
| `SERIES` | ordered list of the per-commit patches |
| `NNNN-*.patch` | `git format-patch` output, apply with `git am` |
| `*-<set>.patch` | the whole set squashed, apply with `git apply -p1` (this is the rebase-rolling unit) |
| `SHA256SUMS` | integrity of every file above |

| Set | Base | Content |
|---|---|---|
| `s1/` | waydroid `1.6.3` | instance-name threading: `-n NAME`, per-instance container/config dir, bridge+subnet, D-Bus name, per-instance binderfs mountpoint, LXC/cgroup paths. 13 commits, 10 files, +154/−52 |
| `s1-on-wdn/` (v0) | waydroid `a33a5c0` + WDN's own `patches/waydroid` set (see `BASE`) | the same set on the NVIDIA (waydroid-nvidia) base, plus instance-aware venus socket. 16 commits, 11 files, +162/−53. Superseded: base not rebuildable |
| `s1-on-wdn-v1/` | `a33a5c0` + a WDN patch that `patches/waydroid` does not ship, on a local commit that no longer exists | 12 patches, 11 files, +139/−53. **Superseded** (FACTS.md F-042, F-043, F-044): gate fails 5 of 12 |
| **`s1-on-wdn-v2/`** | waydroid `a33a5c0` + WDN rc10's shipped `patches/waydroid/0001-nvidia-integration.patch` | **current set.** 15 patches, 14 files, +201/−81 (tip `7092702`, branch `spike/s1-v2`): 11 instance-scoped (`-n NAME`, per-instance container/config dir, bridge+subnet, D-Bus name, per-instance binderfs mount, venus-free) + 4 fixes: lxc state check by container name, bugreport follows `-n NAME`, nft table per bridge, bridge octet allocated once per instance. Proven root-free: gate 15/15, invariants pass, net-octet self-check 9/9, `git am -3` clean |

## Verify

```sh
# s1-on-wdn-v2 (current). The WDN precondition must be COMMITTED before git am,
# otherwise git am refuses with "does not match index" (dirty working tree).
D=runtime/patches/s1-on-wdn-v2
git -C refs/waydroid worktree add --detach /tmp/ps a33a5c0
git -C /tmp/ps apply refs/waydroid-nvidia/patches/waydroid/0001-nvidia-integration.patch
git -C /tmp/ps commit -qam "wdn precondition"
git -C /tmp/ps apply --check $D/s1-on-wdn-v2.patch                    # squashed applies
git -C /tmp/ps checkout -q -b check && git -C /tmp/ps am -3 $(sed "s|^|$PWD/$D/|" $D/SERIES | tr '\n' ' ')
git -C /tmp/ps rev-list --count HEAD~15..HEAD                         # 15
sh "$BDROID_TOOLS_DIR/spikes/S2/s2-invariants.sh" /tmp/ps                         # INVARIANTS PASS
git -C "$BDROID_TOOLS_DIR/refs/waydroid" worktree remove --force /tmp/ps
```
The root-free machine gate for the series: `sh "$BDROID_TOOLS_DIR/evidence/S1/patchset-gate.sh"` (v2 is the default;
`PSET=<dir>` selects an older set, e.g. v1 as the negative control).

`BASE` + `SHA256SUMS` are the contract: a bundle build fails if the set does not apply to its
recorded base unchanged.

## Known open items in these sets

- v2 **drops** the host-assigned static guest IP (v0 patches 0015/0016, v1's applier commits): the
  control experiment (FACTS.md F-008, ADR-0019) shows guest DHCP died on the host `ufw` rules, not in
  the image. Network = per-instance bridge + dnsmasq DHCP; the BOOTP/mangle rules are host integration
  owned by rootd/the harness, not a fork patch.
- v2 **drops** the instance-aware venus socket (v1 patch 0012): its file `tools/helpers/nvidia_native.py`
  exists only in the private merged S2 tree (F-043). In `prolapse` mode nothing is lost; in `venus` mode
  two guests collide on `/run/waydroid-venus/venus.sock`, so it returns as an S2-scoped patch with a
  per-instance `wd-venus.service`.
- Guest subnet octet: v2 patch 0015 replaced `cksum(name) % 15` (two instances landed on one subnet
  and the second dnsmasq could not bind its gateway; the "guarded in start()" comment described code
  that never existed, F-063). Allocation is now persisted per instance and freed on `waydroid remove`.
  Limits stated in the script: cap 15 named instances, and concurrent first starts of two new
  instances can pick the same octet — the daemon-state allocator (ADR-0018) removes both.
- Config edits are `sed` on generated text; a templated config is the product shape (see ADR-0018).
- `rootfs` stays per instance: the overlay's lowerdir is `overlay:rootfs` and the union mounts **at**
  `rootfs`, so a shared read-only image needs a per-instance merged mountpoint (F-047) — separate card.
