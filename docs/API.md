# streamer API v1

For everything that controls or reads streamer: the Stream Deck (companion-updater), the operator's page, restreamer, dcontroller, mediabox, presenter. Nothing in it comes from obs-websocket. Its words, messages and answers are those of vswitcher's API, so a client of one is quickly a client of the other.

The exact description is made from the code and served by streamer itself: a page to read at `/api/v1/docs`, OpenAPI at `/api/v1/openapi.json`, and JSON Schema of the WebSocket messages at `/api/v1/messages.json`. This file explains the ideas. The tests read the examples below.

## Basics

- HTTP at `/api/v1/...` and a WebSocket at `/api/v1/ws`, on one port. JSON everywhere.
- **WebSocket** is for a program that shows something: the whole state at connect, every change at once, commands on the same connection. **HTTP** has the same state and the same commands, for scripts and simple buttons.
- **Ids, not names.** `pre`, `pro`, `post`, `test`. There are no other pictures and nobody adds any.
- **Commands say the wanted result** (`"on": true`), so sending one twice does no harm. `"toggle"` exists for simple buttons that show nothing. One that shows the state sends what it wants, `true` or `false`: the state can change as it is pressed, and a toggle would begin then what it was to end. The exception is `take`, which swaps preview and program each time.
- **v1 only grows.** New fields, commands and words may come; a client passes over what it does not know. The published schema has the words of its own version, so a client must not refuse others because of it. One field has gone so far: `dante` in the outputs, which was there from 0.15.0 to 1.0.0 and only on a computer that sent the program's sound back over Dante. It does not come back.
- **Times** are whole ms since 1970, by the computer's clock. It can be set back; what streamer waits for is measured apart from it.
- Each client says its name: `hello` over the WebSocket, the header `x-client` over HTTP. It decides what the client may do, see [PRO is for people](#pro-is-for-people), and it is in the log with every command. There is no password inside the house's network.
- A web page may use the API only from the computer that it talks to; a page from elsewhere is refused (`foreign_page`).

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
  "settings": { "fadeMs": 2000, "pre": "http://presenter.lan/stream/pre", "post": "http://presenter.lan/stream/post", "tailMs": 30000, "keepFreeGb": 5, "soundMs": 147 },
  "sources": [
    { "id": "pre", "name": "PRE", "signal": "ok" },
    { "id": "pro", "name": "PRO", "signal": "ok" },
    { "id": "post", "name": "POST", "signal": "ok" },
    { "id": "test", "name": "TEST", "signal": "off" }
  ],
  "broadcast": { "on": true, "by": "companion", "sinceMs": 1797931800000, "state": "retrying", "to": "127.0.0.1:1234" },
  "recording": { "on": true, "sinceMs": 1797932100000, "endsAtMs": 1797932542033, "state": "writing", "file": "2026-12-22 10-00-00.mkv", "fitsHours": 61, "finished": "/recordings/2026-12-21 09-31-07.mkv" },
  "alerts": [ { "code": "broadcast_down", "text": "Vysielanie nejde von, streamer sa pripája znova" } ]
}
```

- The first start has PRE on the air and POST in the preview, and so does one after which streamer does not know what was on. A start goes on with what was on, the broadcast and the recording too, when streamer ended no more than an hour ago. Later it begins like the first one; the settings stay.
- `atMs` is when the state last changed, not the time of the answer: after an hour without a change it is an hour old. A client that reckons with the clock of this computer takes `Date` from the answer's head.
- `rev` grows by one with each change and begins at 0 when streamer starts anew. A client that connects takes the state it gets, whatever its number.
- `program` goes out, `preview` goes out next. They are never the same. During a fade `program` is the new source from the first picture on, and `transition.from` the one that fades away.
- `signal` is `ok`, `late` (pictures come, but too late for their place), `lost` (they stopped), or `off` (none since the start, or a page without an address). With `late` and `lost` the last picture stays.
- **`broadcast`: `on` is what was asked for, `state` what is.** `on: false` is a wanted end, and `by` says who wanted it; it is missing when streamer [ended a test](#pro-is-for-people) by its own rule, and before anybody has asked for anything. `on: true` with a `state` other than `live` is no end: `connecting` was not live yet, `retrying` is an outage, and streamer connects again by itself. `to` is the address and the port of the restreamer that gets every broadcast, never its key. With `127.0.0.1` it is the one on this computer.
- `recording.state` is `off`, `starting` (nothing is in the file yet), `writing`, with the name of the `file`, or `failed` (streamer tries again by itself). `by` is missing when streamer began or ended it by its own rule. `sinceMs` says since when it is on, `endsAtMs` when it ends by itself. `fitsHours` is how many whole hours the disk still takes, also while nothing is recorded; it is missing while nobody knows it. `finished` is the whole path of the last file that is complete, on the disk of this computer. It comes a moment after the end of the recording, stays until the next file is complete, and is missing after a new start of streamer.
- `settings` are those that hold now, see [Settings](#settings). `fadeMs` beside them is the same number, for older clients.
- `alerts` are for the operator, in Slovak, and the first one is the worst: whoever has room for one shows that. Their codes: `no_picture` (of what is on the air or in the preview), `no_sound` (the sound of the strih does not come, or too late, while PRO is on the air or in the preview), `pictures_missing` (the computer had no time for pictures, twice within a minute; for a minute after the last time), `broadcast_down` (an outage, or 10 s without restreamer taking it), `recording_failed`, `disk_low` (less than 8 hours of a recording fit on the disk), `forgotten` (streamer does not know what was on before its start; until a person switches, begins or ends something, also over another start), `not_kept` (what is wanted, or a saved setting, does not get to the disk, so a restart would not go on with it), `settings_lost` (the settings on the disk are damaged; the usual ones hold until somebody saves some, also over another start).

## What comes from the strih

`GET /api/v1/inputs` has the counts of the strih's picture and of its sound. They are not in the state, because they change all the time. The words are those of vswitcher's `/api/v1/cameras` and `/api/v1/sound`.

```json inputs
{
  "sinceMs": 1798560000000,
  "picture": {
    "from": "strih-snv", "way": "jpeg-xs", "signal": "ok",
    "received": 90000, "damaged": 0, "lost": 0,
    "shown": 90000, "repeated": 0, "dropped": 0, "offClock": 0, "latencyMs": 893,
    "quality": { "bitsPerPixel": 8, "lowestInHour": 6 },
    "resendHoldMs": 800, "asked": 12, "askedSlices": 30, "recovered": 12, "tooLate": 0
  },
  "sound": { "signal": "ok", "delayMs": 147, "packets": 9000000, "lost": 0, "gaps": 0, "underruns": 0 }
}
```

- **The numbers count since `sinceMs`** and only grow. With another `sinceMs` they began at 0 again: the part of streamer that makes the picture was started anew, which the `run_id` of `/api/status` does not say.
- Of the pictures, `received` came and could be read, `damaged` of them with a part missing, `lost` never came or could not be read, `dropped` came too late or gave their place to another one. `repeated` are the places on the grid that had to show the last picture again, so they grow at once when nothing comes. There can also be `leftOut` (of the lost ones, those that the sender did not send), `surplus` (of the dropped ones, those for which there was no place) and `hasSignal` (whether the sender has a picture itself; without one it sends black).
- `quality` is how well the picture comes, in bits a pixel, from 4 to 8, now and at its lowest in the last hour, as vswitcher says it of its cameras. The strih goes down as soon as a picture is lost or late, and up again by one after ten good seconds or more. It is missing while nothing comes.
- **`lost` of the pictures stands still during an outage** and grows when the next picture comes. After more than ten seconds without one it has only those that the sender says it has sent; it may have been off. Whether anything comes now is said by `signal`.
- Of the sound, `lost` are samples, 48,000 for a second. From the first sound on also all the time in which nothing comes, as it passes. `underruns` says how often it was not there when it had to be heard, or did not go on where it ended. After two seconds of that `signal` is `late`, also when none of it is lost.
- What nobody knows is left out and never 0. While the part that makes the picture does not answer, the answer is 503 (`unavailable`).

## What goes out

`GET /api/v1/outputs` has the counts of what streamer makes and sends.

```json outputs
{
  "sinceMs": 1798560000000,
  "pictures": { "made": 107991, "late": 6, "leftOut": 9, "leftOutAtMs": 1798561200000, "takesMs": 21 },
  "seconds": [ { "longestMs": 21, "leftOut": 0, "kbit": 19004 }, { "longestMs": 48, "leftOut": 9, "kbit": 13310 } ],
  "encoding": {
    "picture": { "codec": "H.264 High", "by": "NVIDIA GeForce RTX 3050", "width": 3840, "height": 2160, "perSecond": 30, "kbit": 19000, "keyMs": 2000 },
    "sound": { "codec": "AAC-LC", "kbit": 320, "hz": 48000, "channels": 2 }
  },
  "broadcast": { "width": 3840, "height": 2160, "bytes": 8694000000, "leftOut": 0, "outages": 1, "waitsMs": 33 },
  "recording": { "bytes": 4347000000, "freeBytes": 412000000000, "leftOut": 0 },
  "ndi": { "name": "STREAM-SNV (stream)", "signal": "ok", "receivers": 2 },
  "back": { "sinceMs": 1798560000000, "from": "restreamer", "pictures": 107980, "missing": 9, "late": 2, "damaged": 0, "silentMs": 21, "unseen": 4, "unseenAtMs": 1798561260000, "faultAtMs": 1798561200000 }
}
```

- The numbers count since `sinceMs`, like those of the strih.
- Without the part that makes the picture the answer is 503 (`unavailable`), as for what comes.
- `pictures` are made 30 times a second, also while nothing is broadcast. `late` of them were made after their time, because something had held up the computer; nobody sees that. `leftOut` had no time at all: there the last picture stayed, and `leftOutAtMs` is when the last of them was. `takesMs` is how long a picture takes until it is encoded, the mean of the last second. The next one comes after 33 ms. It is missing until the first one is encoded.
- `seconds` is the last minute second by second, the newest one at the end, and shorter right after the start: `longestMs` is how long the slowest picture took until it was encoded, `leftOut` the places without a picture, and `kbit` how much the pictures had, without the sound. Also while nothing is broadcast.
- `encoding` is what the encoders are asked for, the same for the broadcast and the recording: at most `kbit` a second for the picture, of which a still one needs less, and a key picture at least every `keyMs`. `by` is the graphics card that does it. What comes of it is in `seconds`.
- `broadcast.bytes` are those that restreamer has got, over all broadcasts. Two answers say how many bits a second go out. `leftOut` are the pictures for which the way to it was too slow. Those of a time without any connection are not among them: that is said by `broadcast` of the state. `outages` is how often the connection was lost while something was broadcast. `waitsMs` is how much waits to be sent; when it comes near 2000, the way is too slow, and pictures are left out next.
- `recording.bytes` is the size of the file that is written now, and missing without one. `freeBytes` is what is free on its disk, with what has to stay free; how many hours of a recording that is, says `fitsHours` of the state. Both are looked at every two seconds. It is missing while the disk is away or the program that writes says nothing. `leftOut` are the pictures that are missing in the recordings, because the disk was too slow.
- `ndi` is missing while the program that sends it says nothing. `signal` is `ok` or `lost`, and then `error` says why, in English.
- `back` is the output as the viewers get it: streamer takes the broadcast back from restreamer, and decodes and plays it, and a fault there is a fault in the broadcast. `from` is `restreamer` then. While nothing is broadcast it is `engine`, what the encoders write, which is what a broadcast would be. Without `from` nothing of it comes. Of its pictures `missing` never came and `late` came after their time: the one before stayed there. Missing ones are counted when the next one comes, or the next connection with restreamer; until a broadcast or a connection has given its first one, each slot has lost its picture. `damaged` could not be decoded whole; they are decoded only while somebody looks at them on the page. `silentMs` is how long there was no sound where there should have been some. `unseen` are the pictures for which the computer had no time to look: they are missing in PGM, and nobody knows of a fault of the broadcast, so they are none. `unseenAtMs` is when the last of them was. `faultAtMs` is when the last fault was, and is missing without one. It counts since its own `sinceMs`, also when nobody looks. `back` is missing while the program that does it says nothing.

## The computer

`GET /api/v1/computer` says how the computer is and the programs of streamer on it. It is there without the part that makes the picture too.

```json computer
{
  "processor": { "percent": 34, "celsius": 61 },
  "card": { "percent": 41, "celsius": 58 },
  "memoryPercent": 36, "clockLocked": true,
  "programs": [
    { "id": "engine", "state": "runs", "sinceMs": 1798560000000, "restarts": 0 },
    { "id": "out", "state": "starts", "restarts": 0 },
    { "id": "ndi", "state": "fails", "restarts": 7 },
    { "id": "pages", "state": "off", "restarts": 0 }
  ]
}
```

- `card` is the graphics card. What nobody knows is left out.
- `memoryPercent` is how much of the memory is taken, by all programs together. `clockLocked` says whether the clock of the computer goes with the one that all of the rig go by, as dsync says it.
- `programs`: `engine` makes the picture and the sound and sends the broadcast, `out` writes the recording, `ndi` sends the broadcast over NDI, `pages` draws PRE and POST, `view` makes the live picture of the preview and the sources for the page, `final` takes the output back and shows it on the page. One that `runs` does so since `sinceMs`, one that `starts` is not ready yet, and one that is `off` was stopped or is not installed. One that `fails` hung or ended by itself, and is started again; one that did so twice within a minute also while it runs in between, for a minute after the last time. `restarts` counts how often that was since somebody started it. The list is empty when systemd does not say how they run.

## The live pictures

**`/api/v1/view/program`** is a WebSocket with a picture of 1920x1080, in H.264, 30 times a second: what goes out, as it comes back (`back` above), so a fault of the broadcast is seen in it. It is a broadcast's way to restreamer and back behind the preview, less than half a second. While nothing of the output comes there is no picture.

**`/api/v1/view`** is another one with a picture of 1280x900, up to 30 times a second: the preview above, 1280x720, and under it a strip with the four sources in their order, each 320x180. So they need one decoder, and are of the same moment. What goes out comes first: a picture is left out when the graphics card is late with the broadcast.

Both are encoded only while somebody watches. The messages are those of `wstack-view`, and a page takes its `Player`. Where each part lies is said by `Part` in `crates/st-api/src/view.rs`. Browsers decode only on `https://` or on the computer itself.

## Levels and listening

For a page that shows a meter or lets people listen. Each is a WebSocket of its own, and streamer measures and encodes only while somebody is connected. Neither changes anything, so tools may use them too.

**`/api/v1/levels`** says about thirty times a second how loud it is:

```json levels
{ "program": { "peakDb": [-14.2, -15.0], "lufs": -18.4 }, "preview": { "peakDb": [-60.0, -60.0] } }
```

- `program` is what goes out, as it comes back (`back` above), and is missing while nothing of it comes. `preview` is what goes out next.
- `peakDb` is the highest peak of the left and of the right side in the last thirtieth of a second, in dBTP and never under -60. How fast a bar falls and how long its highest peak stays is up to the page.
- `lufs` is the loudness of the last three seconds. Silence has none.
- `{}` comes once a second while the part that makes the sound does not answer.

**`/api/v1/listen/program` and `/api/v1/listen/preview`**: what goes out, as it comes back, and what goes out next. Each binary message is the time of its first sample, 8 bytes in ns since 1970 with the smallest first, and then an Opus packet of 20 ms, stereo at 48 kHz. The pictures of `/api/v1/view/program` and `/api/v1/view` have the time of the same clock, so that a page can show each with its sound. A text says in Slovak why there is no sound. The time is there since 1.1.0. A page takes the player of `wstack-listen`, which reads both. Whoever is too slow misses packets and goes on with the newest.

## Messages

`GET /api/v1/state` answers with the state. Over the WebSocket the client sends:

```json client
[
  { "type": "hello", "client": "companion" },
  { "type": "command", "id": "7", "name": "take", "args": { "kind": "fade" } },
  { "type": "state" }
]
```

and streamer:

```json server
[
  { "type": "change", "rev": 1843, "atMs": 1797932514033, "set": { "transition": { "active": false, "kind": "fade", "durationMs": 2000 } } },
  { "type": "result", "id": "7", "ok": true, "rev": 1843 },
  { "type": "result", "id": "8", "ok": true, "rev": 1844, "warning": "no_signal" },
  { "type": "result", "id": "9", "ok": false, "error": { "code": "people_only", "message": "this client is a tool" } },
  { "type": "error", "error": { "code": "bad_request", "message": "it is no JSON" } },
  { "type": "alive", "rev": 1844 }
]
```

- The first message is `{ "type": "state", "state": … }` with the whole state. A `change` has the new values of the fields of the state that are different, each of them whole. Its `rev` is one more than the one before; when it is not, something was missed, and the client asks for the `state` again.
- The change that a command made comes before its `result`. The `id` is the client's own.
- `alive` comes every second. After three seconds without a message the connection is dead and the client connects anew. A client that is not heard for three seconds, not even with the answer to a ping, is let go.

## Commands

```json commands
[
  { "name": "preview", "args": { "source": "post" } },
  { "name": "take", "args": { "kind": "fade" } },
  { "name": "take", "args": { "kind": "fade", "durationMs": 500 } },
  { "name": "take", "args": { "kind": "cut" } },
  { "name": "program", "args": { "source": "pro", "kind": "fade" } },
  { "name": "broadcast", "args": { "on": true } },
  { "name": "recording", "args": { "on": "toggle" } },
  { "name": "settings", "args": { "fadeMs": 1500 } },
  { "name": "reload", "args": { "source": "pre" } }
]
```

Over HTTP each has an address of its own, with the `args` for a body:

```
curl -X POST http://<streamer>/api/v1/take -H 'x-client: companion' -H 'content-type: application/json' -d '{"kind": "fade"}'
```

- `preview` puts a source into the preview, `take` puts the preview on the air, `program` puts a source straight on the air. What was on the air goes into the preview.
- `take` exchanges the two, whatever they are when it comes: sent twice, or as a fade ends, it puts back what was on the air before. A client that shows people the state can name the source instead, with `program`: the one that the state has in the preview, or while its own `preview` is not answered yet, the one that it asked for there. What comes late or twice then changes nothing, unless somebody else has changed it meanwhile. While a fade runs, a cut to the source on the air ends it.
- A person cannot answer what has changed just now, and only the client can know when it showed it. For half a second after the preview has changed, the operator's page goes by the source that was there half a second before, and for half a second after a fade a cut is still about that fade. What is on the air already it does not ask for again. So a double click is one press, and when two people cut to the same source, the second one does not take it back.
- A source that is on the air already stays there and the preview stays as it is, for `preview` and for `program`. A cut to it ends a fade that runs.
- The answer has the warning `no_signal` when what went on the air has no picture.
- A fade cannot begin while one runs (`transition_active`). A cut can: `take` with a cut then only ends the fade.

### Settings

`settings` changes those that it names and leaves the others as they are. When one of them is wrong, none is changed. They hold at once and over every start.

| Setting | Values | What it is |
|---|---|---|
| `fadeMs` | 0 to 10,000 | how long a fade takes when the command does not say it. One that runs stays as it is |
| `pre`, `post` | an address with `http://` or `https://`, or empty | the web page that is PRE or POST. Another address closes the page that was there: its last picture stays, without sound, until the new one is drawn, also with an empty address between them. An empty one is no page: the picture is black, and `signal` is `off` |
| `tailMs` | 0 to 600,000 | how long the [recording](#recording) goes on after POST came on the air or the broadcast ended. An end that is known already does not move |
| `keepFreeGb` | 1 to 10,000 | so many GB of the disk stay free of recordings |
| `soundMs` | 65 to 9000 | how long after it was heard the sound of the strih goes out. More makes it later against the picture |

What nobody has changed is as the computer says it, in the options of `streamer-engine`.

`reload` loads the page of `pre` or `post` anew, with the same address. The one that was there goes on until the new one is drawn. Without an address there is nothing to load (`bad_request`).

### PRO is for people

What starts streamer names the clients through which people work: the Stream Deck and the operator's page. Every other client is a tool, also one that does not say its name. A program that passes on what a person pressed in it does so under a name of its own that is among them. So `dcontroller` is a tool, and `dcontroller-page` the person who has confirmed a correction of the sound (`soundMs`) on dcontroller's page. That program gets the name mcontrol, so `mcontrol-page` is the same person.

A tool works with `test`. It gets `people_only` for everything else that would touch people's work:

- when it asks for PRO, and for any change of the program or the preview while PRO is on the air or fades away;
- for any such change while anything is broadcast or recorded, its own test included;
- for a change of the [settings](#settings) and for `reload` in both cases;
- when it begins or ends a broadcast or a recording and TEST is not on the air, or PRO still fades away;
- when it ends a broadcast or a recording that people have, or asks one that is to end soon to go on.

Asking for what is so already is not refused, PRO excepted.

So a test of the rig goes: TEST on the air, two seconds of [waiting for its marker](#test), broadcast and recording on, both off, then the former picture back. Before the broadcast it looks at `broadcast.to`. While it records it takes the name in `recording.file`, and the file is complete when `recording.finished` ends with that name.

**What a tool began ends by itself when somebody takes TEST off the air**, the broadcast and the recording, in the same moment as the picture changes. Nothing else goes out into the event of the test, and nothing of it runs on through the night. `by` is missing then, and the file is complete as always when `recording.finished` ends with its name. A test that sees another `program` than `test` is over: nothing of it runs any more, and what is on the air is what a person wants now, so it does not put the former picture back. While TEST is on the air it ends itself what it began, also when a person has ended one of the two.

A person who asks for `on` while a tool's broadcast or recording runs makes it their own: `by` is that person from then on, and it goes on whatever comes on the air. What people have, no tool ends: it gets `people_only`, with TEST on the air too.

It may take PRO out of the preview when nothing is broadcast or recorded: after a service POST is on the air and PRO in the preview, and the rig is tested then.

This guards against mistakes, not against an attacker: there is no password in the house's network, as with vswitcher.

### TEST

TEST is the strih's program with a marker in the lower right corner of each picture: a square code with a number that goes up by one from picture to picture, and with the time when it goes out. By it the rig test finds a picture that was lost. Nothing switches the marker on or off, and no other source has one. It is drawn only while TEST is in the preview or on the air, so wait two seconds after TEST was put there: the pictures that had arrived before have none.

TEST is refused (`in_service`) while something else than TEST is broadcast, in the preview too. A tool gets `people_only` then.

### Recording

By itself:

- It begins when PRO comes on the air during a broadcast, or a broadcast begins with PRO on the air.
- It ends 30 s after POST came on the air, or 30 s after the wanted end of the broadcast, whichever is earlier. The [settings](#settings) can say another time than 30 s. An outage does not end it, and the end of a [test](#pro-is-for-people) ends no recording that people have.
- PRO on the air again during a broadcast takes the end back.

By hand it begins and ends at any time. Without a broadcast only a hand ends it, and that of a test ends when TEST leaves the air. One that was begun by hand gets its end by the rule too when POST comes on the air during a broadcast, or a broadcast ends. Off by hand during PRO stays off until PRO comes on the air anew or another broadcast begins. On by hand takes an end back, and from then on it runs until a hand or the next end of a service.

## Refusals

| Code | HTTP | When |
|---|---|---|
| `bad_request` | 400 | it cannot be read, or a value is wrong (a fade longer than 10 s, an address without `http://`). An address that is asked in another way, such as `GET /take`, has it with 405 |
| `unknown_source` | 404 | there is no such source |
| `people_only` | 403 | a tool touches PRO or a service |
| `in_service` | 409 | TEST during a service |
| `transition_active` | 409 | a fade is running; a cut ends it |
| `foreign_page` | 403 | a web page from another computer asks |
| `not_found` | 404 | nothing is at this address |
| `not_supported` | 501 | this streamer does not have what is needed; it is of no use to ask again |
| `unavailable` | 503 | the part that makes the picture does not answer; it is started again by itself |

## Status and settings for dcontroller

Beside the API streamer serves the contract of the rig's services, version 2 (`docs/rig-service-contract.md` in zbynekdrlik/dcontroller). Everybody may read it; whoever controls or shows streamer takes the API.

- `GET /api/status`: `health` is `bad` with the alerts `broadcast_down` and `recording_failed`, or when streamer does not answer; `warn` with every other alert, when NDI does not go, when one of the [programs](#the-computer) ended and is started again or does not run, or when nobody knows how they run or which computer it is. It comes within two seconds also when the engine or systemd hangs. `problems` says each of them for people, in Slovak. `switchable` is `false`: one command of mediabox changes between OBS and streamer. `https` is there when the page has a public name: the name, `until` when its certificate is good (in seconds since 1970) and the `error`, which is one of the `problems` too.
- `GET /api/config`: the settings, with an `ETag`. `PUT /api/config` takes all of them with `If-Match`: 412 when somebody has changed them since, 400 with the field when one is wrong, 403 for a tool while PRO is on the air or anything is broadcast or recorded. `GET /api/schema` describes them. There `soundMs` has `"x-live": true` while `dcontroller-page` or `mcontrol-page` is [among the people](#pro-is-for-people): dcontroller may then offer to put a late sound right during a broadcast. They are the same [settings](#settings) as in the API, where a client changes one of them without the others.

```json config
{ "version": 2, "fadeMs": 2000, "pre": "http://presenter.lan/stream/pre", "post": "http://presenter.lan/stream/post", "tailMs": 30000, "keepFreeGb": 5, "soundMs": 147 }
```

`version` is another one than before 0.13.0, because there are more of them. The clients see a change in the state. The names of the people are no setting here, because they decide who may touch PRO.

## The simulator

`streamer-sim` is for making and testing a client: the real server and the real rules, with pictures, restreamer and a disk that are only pretended. Its sound is a tone for each source: PRE 220 Hz, PRO 440 Hz, POST 330 Hz, TEST 1000 Hz, the right side quieter than the left, and silence for a source with the signal `off`. It touches nothing on the rig. One runs all the time on dev1: `http://dev1.lan:8785`, to read at http://dev1.lan:8785/api/v1/docs. Everybody uses the same one, so for the tests of a CI take one of your own:

```
cargo run --release --bin streamer-sim -- --listen 0.0.0.0:8785
```

People are `companion` and `page`; `--people` says others. `--box` is the name of the computer that it pretends to be. With `--keep <folder>` a new start goes on with what was on and with the settings, as the real one does. The operator's page is at `/` of a simulator that was built with `--features ui`, after `scripts/build-ui.sh`; it has no live pictures unless `--view <socket>` and `--program-view <socket>` name programs that give them. What a test makes happen is outside of the API and only here:

| `PUT` | Body | What happens |
|---|---|---|
| `/sim/sources/{id}/signal` | `{"signal": "ok"}`, `late`, `lost`, `off` | a picture comes, too late, or not at all; with `pro` its counts go that way too. PRE and POST without an address are `off` whatever is said here |
| `/sim/inputs` | `{"picture": {"lost": 3}, "sound": {"lost": 480, "signal": "lost"}}`, or a part of it | so many of the next pictures and samples are lost, less than half a second of them, and the sound comes (`ok`) or not. An outage of the picture is the `signal` above, one of the sound the `signal` here |
| `/sim/outputs` | `{"pictures": {"late": 2, "leftOut": 1}, "ndi": {"name": "STREAM-SIM (stream)", "signal": "lost", "receivers": 0, "error": "no nstack"}, "back": {"missing": 3, "late": 1, "damaged": 2, "silentMs": 200, "unseen": 4}}`, or a part of it | so many of the next pictures are made late or not at all, and NDI is like this from now on; `null` is a program that says nothing. So many faults more were in the output that came back |
| `/sim/computer` | the whole answer of `/api/v1/computer` | the computer is like this from now on |
| `/sim/restreamer` | `{"works": false}` | an outage of the broadcast, of which nothing comes back |
| `/sim/disk` | `{"works": false}` | the recording cannot be written |
| `/sim/disk/room` | `{"hours": 5}` | so many hours of a recording still fit |

`GET /sim/pages` says which pages would be drawn: the `address` of `pre` and of `post`, and as `reloads` how many times each was to be loaded anew. `--pre` and `--post` say others for the start.
