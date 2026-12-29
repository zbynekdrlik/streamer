# streamer API v1

For everything that controls or reads streamer: the Stream Deck (companion-updater), the operator's page, restreamer, dcontroller, mediabox, presenter. Nothing in it comes from obs-websocket. Its words, messages and answers are those of vswitcher's API, so a client of one is quickly a client of the other.

**As of 0.1.0 there are the types (`crates/st-api`) and the rules (`crates/st-core`). The server and the simulator come next (zbynekdrlik/streamer#3).** The tests read the examples below.

## Basics

- **Ids, not names.** `pre`, `pro`, `post`, `test`. There are no other pictures and nobody adds any.
- **Commands say the wanted result** (`"on": true`), so sending one twice does no harm. `"toggle"` exists for simple buttons. The exception is `take`, which swaps preview and program each time.
- **v1 only grows.** New fields, commands and words may come; a client passes over what it does not know. The published schema has the words of its own version, so a client must not refuse others because of it.
- **Times** are whole ms since 1970, by the computer's clock. It can be set back; what streamer waits for is measured apart from it.
- Each client says its name. It decides what the client may do, see [PRO is for people](#pro-is-for-people).

## State

```json state
{
  "api": 1,
  "version": "0.1.0",
  "box": "stream-snv",
  "rev": 1842,
  "atMs": 1797932512033,
  "program": "post",
  "preview": "pro",
  "transition": { "active": true, "kind": "fade", "durationMs": 2000, "from": "pro", "beganMs": 1797932512033 },
  "fadeMs": 2000,
  "sources": [
    { "id": "pre", "name": "PRE", "signal": "ok" },
    { "id": "pro", "name": "PRO", "signal": "ok" },
    { "id": "post", "name": "POST", "signal": "ok" },
    { "id": "test", "name": "TEST", "signal": "off" }
  ],
  "broadcast": { "on": true, "by": "companion", "sinceMs": 1797931800000, "state": "retrying" },
  "recording": { "on": true, "endsAtMs": 1797932542033, "state": "writing", "file": "2026-12-22 10-00-00.mkv" },
  "alerts": [ { "code": "broadcast_down", "text": "Vysielanie nejde von, streamer sa pripája znova" } ]
}
```

- `rev` grows by one with each change and begins at 0 when streamer starts anew. A client that connects takes the state it gets, whatever its number.
- `program` goes out, `preview` goes out next. They are never the same. During a fade `program` is the new source from the first picture on, and `transition.from` the one that fades away.
- `signal` is `ok`, `lost` (the last picture stays), or `off` (none since the start).
- **`broadcast`: `on` is what was asked for, `state` what is.** `on: false` is a wanted end, and `by` says who wanted it. `on: true` with a `state` other than `live` is no end: `connecting` was not live yet, `retrying` is an outage, and streamer connects again by itself.
- `recording.state` is `off`, `starting` (nothing is in the file yet), `writing`, with the name of the `file`, or `failed` (streamer tries again by itself). `by` is missing when streamer began or ended it by its own rule. `endsAtMs` says when it ends by itself.
- `alerts` are for the operator, in Slovak. Their codes: `no_picture` (of what is on the air or in the preview), `broadcast_down` (an outage, or 10 s without restreamer taking it), `recording_failed`, `forgotten` (after a start streamer does not know what was on before; until a person does something), `not_kept` (what is wanted does not get to the disk, so a restart would not go on with it).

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
- A source that is on the air already stays there and the preview stays as it is, for `preview` and for `program`. A cut to it ends a fade that runs.
- The answer has the warning `no_signal` when what went on the air has no picture.
- A fade cannot begin while one runs (`transition_active`). A cut can: `take` with a cut then only ends the fade.

### PRO is for people

The settings name the clients through which people work: the Stream Deck and the operator's page. Every other client is a tool, also one that does not say its name. A program that passes on what a person pressed in it does so under a name of its own that is in the settings.

A tool works with `test`. It gets `people_only` for everything else that would touch people's work:

- when it asks for PRO, and for any change of the program or the preview while PRO is on the air or fades away;
- for any such change while anything is broadcast or recorded, its own test included;
- when it begins or ends a broadcast or a recording and TEST is not on the air, or PRO still fades away.

Asking for what is so already is not refused, PRO excepted.

So a test of the rig goes: TEST on the air, broadcast and recording on, both off, then the former picture back.

It may take PRO out of the preview when nothing is broadcast or recorded: after a service POST is on the air and PRO in the preview, and the rig is tested then.

This guards against mistakes, not against an attacker: there is no password in the house's network, as with vswitcher.

### TEST

TEST is refused (`in_service`) while something else than TEST is broadcast, in the preview too. A tool gets `people_only` then.

### Recording

By itself:

- It begins when PRO comes on the air during a broadcast, or a broadcast begins with PRO on the air.
- It ends 30 s after POST came on the air, or 30 s after the wanted end of the broadcast, whichever is earlier. An outage does not end it.
- PRO on the air again during a broadcast takes the end back.

By hand it begins and ends at any time. Without a broadcast only a hand ends it. One that was begun by hand gets its end by the rule too when POST comes on the air during a broadcast, or a broadcast ends. Off by hand during PRO stays off until PRO comes on the air anew or another broadcast begins. On by hand takes an end back, and from then on it runs until a hand or the next end of a service.

## Refusals

| Code | When |
|---|---|
| `bad_request` | it cannot be read, or a value is wrong (a fade longer than 10 s) |
| `unknown_source` | there is no such source |
| `people_only` | a tool touches PRO or a service |
| `in_service` | TEST during a service |
| `transition_active` | a fade is running; a cut ends it |
