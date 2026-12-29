# streamer API v1

For everything that controls or reads streamer: the Stream Deck (companion-updater), the operator's page, restreamer, dcontroller, mediabox, presenter. Nothing in it comes from obs-websocket. Its words, messages and answers are those of vswitcher's API, so a client of one is quickly a client of the other.

**As of 0.1.0 there are the types (`crates/st-api`) and the rules (`crates/st-core`). The server and the simulator come next (zbynekdrlik/streamer#3).** The tests read the examples below.

## Basics

- **Ids, not names.** `pre`, `pro`, `post`, `test`. There are no other pictures and nobody adds any.
- **Commands say the wanted result** (`"on": true`), so sending one twice does no harm. `"toggle"` exists for simple buttons. The exception is `take`, which swaps preview and program each time.
- **v1 only grows.** New fields, commands and words may come; a client passes over what it does not know.
- **Times** are whole ms since 1970.
- Each client says its name. It decides what the client may do, see [PRO is for people](#pro-is-for-people).

## State

```json state
{
  "api": 1,
  "version": "0.1.0",
  "box": "stream-snv",
  "rev": 1842,
  "atMs": 1797932512033,
  "program": "pro",
  "preview": "pre",
  "transition": { "active": true, "kind": "fade", "durationMs": 2000, "from": "pre", "beganMs": 1797932512033 },
  "fadeMs": 2000,
  "sources": [
    { "id": "pre", "name": "PRE", "signal": "ok" },
    { "id": "pro", "name": "PRO", "signal": "ok" },
    { "id": "post", "name": "POST", "signal": "lost" },
    { "id": "test", "name": "TEST", "signal": "off" }
  ],
  "broadcast": { "on": true, "by": "companion", "sinceMs": 1797931800000, "state": "retrying" },
  "recording": { "on": true, "endsAtMs": 1797932530000, "state": "writing", "file": "2026-12-22 10-00-00.mkv" },
  "alerts": [ { "code": "broadcast_down", "text": "Vysielanie vypadlo, streamer sa pripája znova" } ]
}
```

- `program` goes out, `preview` goes out next. They are never the same. During a fade `program` is the new source from the first picture on, and `transition.from` the one that fades away.
- `signal` is `ok`, `lost` (the last picture stays), or `off` (none since the start).
- **`broadcast`: `on` is what was asked for, `state` what is.** `on: false` is a wanted end, and `by` says who wanted it. `on: true` with a `state` other than `live` is no end: `connecting` was not live yet, `retrying` is an outage, and streamer connects again by itself.
- `recording.by` is missing when streamer began or ended it by its own rule. `endsAtMs` says when it ends by itself.
- `alerts` are for the operator, in Slovak.

## Commands

```json commands
[
  { "name": "preview", "args": { "source": "post" } },
  { "name": "take", "args": { "kind": "fade" } },
  { "name": "take", "args": { "kind": "fade", "durationMs": 500 } },
  { "name": "take", "args": { "kind": "cut" } },
  { "name": "program", "args": { "source": "pro", "kind": "fade" } },
  { "name": "broadcast", "args": { "on": true } },
  { "name": "recording", "args": { "on": "toggle" } }
]
```

- `preview` puts a source into the preview, `take` puts the preview on the air, `program` puts a source straight on the air. What was on the air goes into the preview.
- A source that is on the air already changes nothing, for `preview` and for `program`.
- A fade cannot begin while one runs (`transition_active`). A cut can: `take` with a cut then only ends the fade.

### PRO is for people

The settings name the clients through which people work: the Stream Deck and the operator's page. Every other client is a tool, also one that does not say its name. A tool gets `people_only` when it asks for PRO, when PRO is on the air, and during a broadcast also when PRO is in the preview. A tool uses `test`.

This guards against mistakes, not against an attacker: there is no password in the house's network, as with vswitcher.

### TEST

TEST is refused (`in_service`) while something else than TEST is broadcast, in the preview too. A test of the rig puts TEST on the air first and begins its broadcast then.

### Recording

By itself:

- It begins when PRO comes on the air during a broadcast, or a broadcast begins with PRO on the air.
- It ends 30 s after POST came on the air, or 30 s after the wanted end of the broadcast, whichever is earlier. An outage does not end it.
- PRO on the air again takes the end back.

By hand it begins and ends at any time. Without a broadcast only a hand ends it. One that runs when the service ends gets its end by the rule, so none writes until the disk is full. Off by hand during PRO stays off until PRO comes anew. On by hand takes an end back.

## Refusals

| Code | When |
|---|---|
| `bad_request` | it cannot be read, or a value is wrong (a fade longer than 10 s) |
| `unknown_source` | there is no such source |
| `people_only` | a tool touches PRO |
| `in_service` | TEST during a service |
| `transition_active` | a fade is running; a cut ends it |
