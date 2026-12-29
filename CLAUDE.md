# streamer

<!-- airuleset:stack-exception Vulkan (ash) — https://github.com/zbynekdrlik/streamer/issues/1#issuecomment-8182120614 -->
<!-- airuleset:stack-exception Chromium (CEF) — https://github.com/zbynekdrlik/streamer/issues/1#issuecomment-8182120614 -->

Our own application that makes the broadcast. It replaces OBS on the stream computers, stream-snv and stream-pp (owner, 28.12.2026, zbynekdrlik/airuleset#1622), as vswitcher replaces OBS on the strih computers. Until the takeover `obs` and `mediabox` (called `camera-box` until 29.12.2026) keep the stream's OBS running.

## Where the current state is described

- What the stream's OBS does today: `docs/HANDOVER.md` and `.claude/rules/` in zbynekdrlik/obs; the computers, their install and the checks before a release in zbynekdrlik/mediabox (`.claude/rules/stream-*.md`, `scripts/mediabox-boxes/stream-*.env`).
- The rig test, the lease and the plan of events: zbynekdrlik/dcontroller.
- The pattern of such a takeover: zbynekdrlik/vswitcher, its tickets 1 (what the strih's OBS does) and 8 (release test, trial, takeover).
- Shared code: zbynekdrlik/vstack (video), zbynekdrlik/dstack (Dante), nstack (network video), zbynekdrlik/wstack (the parts around a web page). A need or a bug in them goes there as a ticket.

Ask the linked projects with `peer_send`; `peers` lists them with the topic of each link.

## Work here

- The one valid design: https://github.com/zbynekdrlik/streamer/issues/1#issuecomment-8181054755. Its steps are the tickets #2 to #8.
- `crates/st-api` has the types of the API, `crates/st-core` the rules (no clock, no threads, no disk), `crates/st-desk` the owner of the state (clock, memory on the disk, answers), `crates/st-server` the server on `wstack-state`, `crates/st-sim` the simulator. One runs on dev1 for the other projects, `http://dev1.lan:8785`; after a change of the API or the rules it gets the new version, how: `systemd/streamer-sim.service`. In words: `docs/API.md`; its examples are read by the tests. `streamer-server`, the server's program, talks with the engine over a unix socket.
- The engine (#4): `crates/st-picture` (the fade and the filter to 4K, exact on the processor), `crates/st-sound` (the fade of the sound, AAC), `crates/st-send` (the queue to restreamer, FLV, the connection; `crates/st-intake`, a workspace of its own, tries it in restreamer's own intake, in the release that runs on the stream computers), `crates/st-beside` (the ways to the programs beside the engine: `streamer-out` in `crates/st-out`, which writes the recording, and `streamer-pages` in `crates/st-pages`, which draws PRE and POST with Chromium, only with the feature `chromium`), `crates/st-card` (the same drawing on the graphics card, its H.264, and the small picture for the page), `crates/st-engine` (what is made slot by slot out of the sources, the strih's program, Dante, and the program `streamer-engine`) and `crates/st-view` (the program `streamer-view`, which encodes the small picture while a page watches). To build it takes `nasm`, to test it a Vulkan (`mesa-vulkan-drivers` has one that computes on the processor). `streamer-pages` also takes `cmake` and `ninja`, and its first build downloads Chromium, some 1.9 GB unpacked, into the folder `CEF_PATH`; its test is `cargo test -p st-pages --features chromium --test chromium`.
- The page (#7): `crates/st-ui`, Leptos in WebAssembly. What it shows and asks for are the rules in `control.rs` and `words.rs`, `app` only draws them. `scripts/build-ui.sh` makes it (Trunk) and `--features ui` puts it into `st-sim` and `st-server`. The tests in browsers are in `e2e`: after both, `npm ci && npm test` there (`STREAMER_SIM` names another simulator than `target/debug`). `live-picture.sh` there makes the picture that they show; it repeats the division of `st-api/src/view.rs`.
- The icon in the bar: `crates/st-tray`, wstack's `Application` with our picture. The program `streamer-tray` is built only with the feature `gtk`, which takes `libgtk-3-dev`; its test is `cargo test -p st-tray --features gtk --test icon`.
- The archive of a release: `scripts/pack.sh` makes it, `scripts/check-pack.sh` installs it in an empty home folder and draws PRE and POST with it. How it is installed, and what the units and the computer have to have: `docs/INSTALL.md`. A new option of a program that a computer needs goes there too, mediabox writes it from its facts.
- **After a change of what the card encodes, test it by hand on a computer whose card does it,** CI has none: `cargo nextest run -p st-card --test encoder --test offer`, `cargo nextest run -p st-view --test card` and, in real time, `cargo nextest run --release -p st-engine --test card --test program`. What the card draws and how the encoders begin and end goes through `scripts/card_validated.sh` as well, the encoders with `--test encoder`, the picture for the page with `--test offer`; the script says which layer that takes.
- Before a push: `cargo fmt --all && cargo clippy --locked --workspace --all-targets -- -D warnings && cargo nextest run --locked --workspace`. CI adds coverage, `cargo deny`, mutants of the diff and the version (`Cargo.toml`, `[workspace.package]`).
- **No tool ever puts PRO on the air or into the preview** (the owner's rule for the stream's OBS): it holds for tests on the rig too, there use TEST.
- A stream computer is touched only under dcontroller's lease for it (`stream-snv`, `stream-pp`), which this account takes itself; how: https://github.com/zbynekdrlik/streamer/issues/2#issuecomment-8182207688.
