# 0044 – Downloads as cancellable operations

- **Status:** accepted
- **Date:** 2026-11-20
- **Decisions:** ADR-0043 (events), ADR-0022 (budgets)
- **Gate:** operation state survives a daemon restart, or `instance.up` adopts the same shape

## Context

An image or runtime download takes minutes to hours. The request currently blocks until
the last byte, so a launcher cannot show progress and has no operation id to cancel. A
second connection could kill the `curl` process, but only if it knows which one.

Instance state events (ADR-0043) already provide a one-way server-to-client stream. The
download workers are the second producer that stream was built for.

## Decision

`image.download`, `image.download_official`, `runtime.download` and
`translator.download` return immediately:

```json
{"op_id":"op-7"}
```

The transfer runs on a daemon worker. It publishes `op.progress` with the operation id, a
phase (file name or `archive`), bytes done and bytes total (`0` when the size is unknown).
Terminally it publishes exactly one `op.done` carrying either the same result the blocking
method used to return, or the `RpcError`.

`op.cancel {op_id}` sets a cooperative flag. The transfer loop checks it every 100 ms and
kills `curl`, so the worker ends with `E_CANCELLED`; the partial file stays and the next run
resumes it. Cancelling a finished operation returns `cancelled: false`.

Events are not replayed. A client subscribes before it starts the operation; a subscription
that falls behind gets `daemon.lagged` and loses events. The high-level client treats a lag
while waiting for `op.done` as an error instead of hanging: the download is resumable, so a
retry is safe.

`Client::download_*` keeps its blocking shape for the CLI and for simple callers: it opens
the subscription, starts the operation and waits for `op.done`. `Client::start_*_download`
and `Subscription::wait` expose the asynchronous form for the desktop and a future progress
UI.

`instance.up` and `session.start` stay synchronous. Their long part is an Android boot wait,
not a byte stream, and a cancel would leave the guest half-started; they can adopt the same
pattern once the supervisor exists.

The `bdroid-client` budget rises from **750 to 800**. The daemon fits the 6600 budget raised
by ADR-0043.

## Consequences

- The CLI output is unchanged; it still blocks, but now on an event instead of the request.
- Cancellation is cooperative: hash verification and `unzip` are not interruptible. The
  window is short and the partial bundle is still usable.
- A daemon restart drops the operation registry; the client sees EOF and retries. No
  operation state is persisted, and none is promised after a restart.
- Progress volume is throttled by `download_to` (one update per 100 ms per transfer).
- The operation result is delivered once on the stream; `op.cancel` is not a way to fetch
  a result after the fact.

## Alternatives

- **Cancel by closing the request connection** — the handler is blocked in the transfer,
  so it cannot watch for EOF without a second thread per request.
- **Client-supplied operation ids** — saves one roundtrip but makes collisions and stale
  ids the client's problem.
- **Polling `op.status`** — another request, another cache to invalidate, and no progress
  between polls; the event stream already exists.
- **Async `instance.up` too** — a cancelled boot leaves a container running with no
  supervisor to clean it up.
