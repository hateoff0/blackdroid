# 0043 – Server-pushed events

- **Status:** accepted
- **Date:** 2026-11-19
- **Decisions:** ADR-0005 (desktop), ADR-0022 (budgets), ADR-0041 (generated bindings)
- **Gate:** a client needs several subscriptions over one connection, or log streaming

## Context

The launcher must show instance state as it changes. A request/response client can poll
`instance.list` and `daemon.status`, but every client would repeat the polling interval and
cache invalidation, and a long operation gives no progress between the request and its
response.

The daemon already owns instance state: every transition goes through one `set_state`
choke point. That is the natural place to publish.

## Decision

Add one server-push method, `events.subscribe`, on its own connection. The daemon answers
the subscribe request and then writes only notifications:

```json
{"jsonrpc":"2.0","method":"event","params":{"kind":"instance.state","id":"gaming","state":"running"}}
```

`Event` is a tagged union in `bdroid-proto` (and therefore in the generated TypeScript).
`instance.state` is published by `set_state`, only when the value changes. Later kinds
(operation progress) reuse the same stream; this change ships the transport and the first
kind.

Each subscriber gets a bounded queue of 256 events. A slow client loses events instead of
stalling the daemon; the next delivered event is preceded by `daemon.lagged` with the
number dropped. A reader thread watches the subscription socket for EOF so an idle
subscriber is reaped instead of leaking a queue and a thread.

The subscription connection is one-way after the ack. Clients keep a normal `Client` for
RPC; `events.subscribe` is not multiplexed with requests.

Raise the `bdroid-client` LOC budget from **600 to 750** and `bdroidd` from **6200 to
6600**. The subscription type and the event bus live in these crates, and the budget also
covers the operation registry that reuses the stream in the next change; a separate event
daemon or a second socket would add a process for a few hundred lines.

## Consequences

- `hello.features` lists `events.subscribe`; the generated protocol page includes it.
- `Client::subscribe` consumes a connection and yields `Event`s; the desktop can run it on
  a reader thread and keep a second client for requests.
- The CLI stays synchronous. It does not subscribe yet; progress output is a separate
  change.
- A dropped event is data (`daemon.lagged`), not a broken stream. The client can refetch a
  snapshot after a gap.
- No log streaming and no multiplexing: `logs.subscribe` stays deferred.

## Alternatives

- **Poll from the desktop** — the launcher would poll at 5 Hz to feel live, and every
  client repeats the invalidation rules.
- **One notification method per kind** — more envelope and client matching code for the
  same tagged union.
- **Multiplex requests and notifications on one connection** — a larger client with an
  id router; the desktop can afford two sockets.
- **Broadcast channel with no per-subscriber queue** — std has no broadcast channel, and
  a second channel dependency is not worth it.
