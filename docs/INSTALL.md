# How streamer is installed on a stream computer

Every version on `main` is a release on GitHub with two files: `streamer-vX.Y.Z-linux-amd64.tar.zst` and `SHA256SUMS` of it. The archive is the whole installation, for Ubuntu 24.04 and newer:

| In the archive | What |
|---|---|
| `bin/` | `streamer-engine`, `-out`, `-server`, `-view` |
| `pages/` | `streamer-pages` with the files of Chromium. It runs only from this folder |
| `systemd/` | The units, all of them for the user who has the desktop |
| `SHA256SUMS` | Of every file in it |

## Putting it there

As the user of the desktop, without root:

1. Unpack it in `~/.local/lib`. It makes `~/.local/lib/streamer-vX.Y.Z`.
2. `ln -sfn streamer-vX.Y.Z ~/.local/lib/streamer`. The units name their programs behind this link, so all of them change at once.
3. Copy `systemd/*` to `~/.config/systemd/user/`, then `systemctl --user daemon-reload`.
4. `systemctl --user enable` the five services. This starts none of them: they belong to `streamer.target`.

A new version is the same, from 1 to 4, and then `systemctl --user restart streamer.target`. The broadcast is interrupted for as long as the engine starts. Do 2 to 4 and the restart without a pause: parts of different versions need not understand each other. The way back to an older version is the same from step 2 on.

## streamer or OBS

Both want the port of the strih's program, the Dante device and the encoder, so only one of them runs.

- `systemctl --user enable --now streamer.target` starts streamer, also after the next start of the computer.
- `systemctl --user disable --now streamer.target` stops all of it. Nothing answers at its port then.

Nothing here knows OBS. That one is stopped before the other starts, and that neither starts beside the other, is said on the computer: a drop-in for `streamer-engine.service`.

## What belongs to the computer and is not in the archive

- **`~/.config/streamer/engine.env`**, needed. `OPTIONS=` with:
  - `--box stream-snv`, the name of this computer;
  - `--strih strih-snv` and `--listen ADDRESS:PORT`, which computer sends the program and where its JPEG XS comes;
  - `--hold-ms`, how long a picture waits for what is sent again; `--latency-ms`, how long after it was captured a picture goes out; `--sound-ms`, how long after it was heard the sound goes out. These three make picture and sound fit, and they are different in each house;
  - `--dante IFACE` and `--dante-name NAME`, the network card and the name of the Dante device. What it hears is set in Dante Controller and kept.

  `streamer-engine --help` has the rest.
- **`~/.config/streamer/out.env`**, needed. `FOLDER=` is where the recordings go. It is not made, because its disk may be away: then the recording waits for it. `OPTIONS=--keep-free-gb 20` when something else than 5 GB has to stay free.
- **`~/.config/streamer/pages.env`**, needed. `OPTIONS=--pre ADDRESS --post ADDRESS`, the pages of Presenter. A `%` in an address is written as it is.
- **`/run/vstack/share`**, the folder in which programs give pictures to each other on the graphics card. It has to be there after each boot and belong to the user of streamer, so it is made by `tmpfiles.d`. Without it the page has no picture; the broadcast goes on.
- **`dleg.slice`.** The engine runs in it, because the network of Dante takes nothing from outside of it (dstack, `docs/two-networks.md`).
- **`/etc/mediabox/machine.json`** says which machine it is. Without it the status says so.
- **The cores.** Nothing here chooses any. A computer that keeps some for others says so in a drop-in (`CPUAffinity=`).
- The driver of the graphics card is used as it is there. The card has to encode H.264 through Vulkan.

What streamer keeps itself is in `~/.local/state/streamer` (what is on, the settings, the Dante device) and `~/.local/state/streamer-pages`. A new version leaves both.

## Seeing that it runs

`curl http://127.0.0.1:8785/api/status` says the version, `health` and `problems`. `systemctl --user list-dependencies streamer.target` shows the five parts, and `journalctl --user -u 'streamer-*'` what they say.

`scripts/pack.sh` makes the archive and `scripts/check-pack.sh` installs it in an empty home folder and looks at it. CI does both for every pull request.
