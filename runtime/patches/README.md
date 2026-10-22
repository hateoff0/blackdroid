# `runtime/patches` — exported patch sets

Exported artifacts of the P0 spikes, kept here so they survive the spike worktrees.
These are **not** product code: they are the upstream-diff material that M1.4
(bundle build, `runtime install/use`, drift-watch) consumes.

Each directory:

| File | Meaning |
|---|---|
| `BASE` | upstream repo, tag/commit the set is cut against, and preconditions (foreign patches that must be applied first) |
| `SERIES` | ordered list of the per-commit patches |
| `NNNN-*.patch` | `git format-patch` output, apply with `git am` |
| `*-v0.patch` | the whole set squashed, apply with `git apply -p1` (this is the rebase-rolling unit) |
| `SHA256SUMS` | integrity of every file above |

| Set | Base | Content |
|---|---|---|
| `s1/` | waydroid `1.6.3` | instance-name threading: `-n NAME`, per-instance container/config dir, bridge+subnet, D-Bus name, per-instance binderfs mountpoint, LXC/cgroup paths. 13 commits, 10 files, +154/−52 |
| `s1-on-wdn/` | waydroid `a33a5c0` + WDN's own `patches/waydroid` set (see `BASE`) | the same set on the NVIDIA (waydroid-nvidia) base, plus instance-aware venus socket. 16 commits, 11 files, +162/−53 |

## Verify

```sh
git worktree add --detach /tmp/ps 1.6.3
git -C /tmp/ps apply --check -p1 runtime/patches/s1/s1-v0.patch        # squashed applies
git -C /tmp/ps checkout -q -b check && git -C /tmp/ps am -3 runtime/patches/s1/$(sed 's,$,/,' SERIES | tr '\n' ' ')
git worktree remove --force /tmp/ps
```

`BASE` + `SHA256SUMS` are the contract: a bundle build fails if the set does not apply to its
recorded base unchanged.

## Known open items in these sets

- `0012`/`0013` (`s1/`) and `0015`/`0016` (`s1-on-wdn/`): host-assigned static guest IP. The
  reason (guest DHCP client never configuring `eth0`) has **no control experiment** behind it yet;
  T-S1.1 decides whether this stays. Treat these patches as provisional.
- Guest IP allocation by `cksum(name) % 15` is collision-prone: replace with a counter from daemon
  state before it becomes product code.
- Config edits are `sed` on generated text; a templated config is the product shape (see ADR-0018).
