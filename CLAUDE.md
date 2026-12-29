# streamer

Our own application that makes the broadcast. It replaces OBS on the stream computers, stream-snv and stream-pp (owner, 28.12.2026, zbynekdrlik/airuleset#1622), as vswitcher replaces OBS on the strih computers. Until the takeover `obs` and `mediabox` (called `camera-box` until 29.12.2026) keep the stream's OBS running.

## Where the current state is described

- What the stream's OBS does today: `docs/HANDOVER.md` and `.claude/rules/` in zbynekdrlik/obs; the computers, their install and the checks before a release in zbynekdrlik/mediabox (`.claude/rules/stream-*.md`, `scripts/mediabox-boxes/stream-*.env`).
- The rig test, the lease and the plan of events: zbynekdrlik/dcontroller.
- The pattern of such a takeover: zbynekdrlik/vswitcher, its tickets 1 (what the strih's OBS does) and 8 (release test, trial, takeover).
- Shared code: zbynekdrlik/vstack (video), zbynekdrlik/dstack (Dante), nstack (network video), zbynekdrlik/wstack (the parts around a web page). A need or a bug in them goes there as a ticket.

Ask the linked projects with `peer_send`; `peers` lists them with the topic of each link.
