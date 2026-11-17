# 0034 – Guest network: DHCP owns `eth0`, the static fallback waits for it

- **Status:** accepted
- **Date:** 2026-11-17
- **Decisions:** ADR-0019 (guest network), ADR-0002 (privilege model)
- **Gate:** a fresh instance reaches ADB without manual routes and `netd` logs no
  `Error adding route`

## Context

ADR-0019 made the guest's own DHCP client the owner of `eth0`. `rootd` still kept a
static fallback from the S1 experiment: on the first `instance.network` call it added
`<gateway + 1>/24` and a `main` default as soon as the container had a pid.

That fallback races Android's boot. In the 2026-11-17 live run, `rootd` added
`192.168.242.2/24` seven seconds before the guest's DHCP ACK. `netd` then logged:

```
E Netd: Removing unknown address 192.168.242.2/24 from ifindex 2
E netd: Error adding route 0.0.0.0/0 -> 192.168.242.1 eth0 to table 1002: Network is unreachable
```

Android held the lease (`192.168.242.105/24`, DNS and routes in `LinkProperties`), but the
kernel's interface table `eth0` (1002) stayed empty. The host's pings and ADB SYNs reached
the guest; every reply died at `32000: from all unreachable`. Only manually adding the
connected and default routes to table 1002 restored connectivity.

Android policy routing never consults `main` for guest traffic, so the old fallback was
also incomplete on its own.

## Decision

`configure_guest_ip` waits up to 15 seconds (200 ms poll) for an IPv4 address on `eth0`
inside the container. If one appears, it logs `network.dhcp` and leaves the interface to
`netd`. Only when the guest still has no address does it install the static fallback:

- `192.168.242.2/24` on `eth0` and a default route via the bridge in `main`;
- the connected subnet route and the default route in the guest's interface table
  (`table eth0`), because Android policy routing ignores `main`.

All fallback routes use `replace`, so repeated calls are idempotent. The fallback runs only
after DHCP had its chance; it must never be present while `netd` is configuring `eth0`.

## Consequences

- `netd` no longer sees a foreign address, so it applies the lease and installs the
  connected and default routes in table 1002. ADB connects to the leased IP.
- The first `instance.network` call without a lease can block for up to 15 seconds. Rootd
  handles each connection in its own thread, and the daemon prefers the dnsmasq lease file,
  so this delay only happens before the first lease or when DHCP is broken.
- If DHCP never completes, the fallback still gives the host an address to report, but
  Android connectivity depends on `netd` having installed its routing rules; the
  `network.static` log line records each route's exit status.
- The interface table name `eth0` comes from the guest's `/data/misc/net/rt_tables`, which
  `netd` creates. Without `netd`, the fallback's table routes fail and are logged as such.

## Proof

- `parse_ipv4` parses the `inet` line of `ip -o addr show` and ignores `inet6`.
- Live on 2026-11-17: the dnsmasq lease was removed and `instance.network` was called while
  the container was stopped. The call waited 5 s, logged `network.dhcp` when the guest
  reached `192.168.242.105`, and never ran the static fallback. The guest's table `eth0`
  held the connected and default routes, host ping was 0 % loss, ADB connected, and
  `logcat -s netd` had no route errors. No manual routes were used.

## Alternatives

- **Remove the static fallback entirely.** Considered: DHCP is the product path (ADR-0019).
  The fallback stays as a last resort for guests whose DHCP never completes, now that it
  can no longer run during netd's setup.
- **Wait for DHCP forever.** Rejected: the RPC would hang and the fallback would never run.
- **Delay the fallback by a fixed sleep only.** Rejected: a slow host can start `netd`
  after any fixed delay; the address check is the actual signal.
- **Add routes only to `main`.** Rejected: Android policy routing ends in an unreachable
  rule and ignores `main`.
