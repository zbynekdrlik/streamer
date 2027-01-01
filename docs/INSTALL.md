# How streamer is installed on a stream computer

Every version on `main` is a release on GitHub with two files: `streamer-vX.Y.Z-linux-amd64.tar.zst` and `SHA256SUMS` of it. The archive has all of streamer, for Ubuntu 24.04 and newer; what it needs besides is below.

| In the archive | What |
|---|---|
| `bin/` | `streamer-engine`, `-final`, `-ndi`, `-out`, `-server`, `-tray`, `-view` |
| `pages/` | `streamer-pages` with the files of Chromium. It runs only from this folder |
| `systemd/` | The units, all of them for the user who has the desktop |
| `SHA256SUMS` | Of every file in it |

## Putting it there

As the user of the desktop, without root:

1. Unpack it in `~/.local/lib`. It makes `~/.local/lib/streamer-vX.Y.Z`.
2. `ln -sfn streamer-vX.Y.Z ~/.local/lib/streamer`. The units name their programs behind this link, so all of them change at once.
3. Copy `systemd/*` to `~/.config/systemd/user/`, then `systemctl --user daemon-reload`.
4. `systemctl --user enable` the eight services. This starts none of them: they belong to `streamer.target`.

A new version is the same, from 1 to 4, and then `systemctl --user try-restart streamer.target`. It does nothing when streamer is off; `restart` would start it beside OBS. When streamer is on, the broadcast is interrupted for as long as the engine starts. Do 2 to 4 and the restart without a pause: parts of different versions need not understand each other. The way back to an older version is the same from step 2 on; a service that it does not have is ended and disabled first, else systemd tries to start it for ever: `systemctl --user disable --now streamer-final` before 1.1.0, and `streamer-ndi` too before 0.9.0. An option that a version does not know is taken out of its file first, else the engine ends at every start and nothing is broadcast. Only 0.15.0 to 1.0.0 know `--sends` in `engine.env`.

**From 0.15.1 or older to a newer version not during a broadcast.** From 0.15.2 on a start goes on with what was on only when streamer ended no more than an hour ago, and it takes that from the time of `~/.local/state/streamer/wanted.json`. An older one gives the file no time while it runs, so its last command counts: when that was more than an hour ago, the new version begins with PRE and without the broadcast.

**Between 0.12 and 0.13 options change their file.** From 0.13.0 on `--pre` and `--post` stand in `engine.env` and no longer in `pages.env`, and `--keep-free-gb` there in place of `out.env`. Nothing reads them in the old place: PRE and POST would be black, and 5 GB of the disk would stay free. They are moved together with step 2, and `pages.env` is not needed any more. On the way back they go to their old files again and `--tail-ms`, which is new, is taken out, because the engine of 0.12 ends at once with an option that it does not know, and `~/.local/state/streamer/settings.json` is copied to another place first: 0.12 takes one without a changed fade for damaged and writes over it.

## streamer or OBS

Both want the port of the strih's program, the Dante device, the encoder and the port of NDI, so only one of them runs.

- `systemctl --user enable --now streamer.target` starts streamer, also after the next start of the computer.
- `systemctl --user disable --now streamer.target` stops all of it. Nothing answers at its port then, and its icon is gone from the bar.

Nothing here knows OBS. That one is stopped before the other starts, and that neither starts beside the other, is said on the computer, in drop-ins: for `streamer-engine.service`; for `streamer-ndi.service`, which has the name and the port 5961 of OBS's NDI, and would send a black picture beside it; and for `streamer.target`, because only its end ends all eight.

## What belongs to the computer and is not in the archive

- **`~/.config/streamer/engine.env`**, needed. `OPTIONS=` with:
  - `--box stream-snv`, the name of this computer;
  - `--restreamer rtmp://127.0.0.1:1234/live/KEY`, where the broadcast goes, with the same key as OBS has;
  - `--strih strih-snv` and `--listen ADDRESS:PORT`, which computer sends the program and where its JPEG XS comes;
  - `--hold-ms`, how long a picture waits for what is sent again; `--latency-ms`, how long after it was captured a picture goes out; `--sound-ms`, how long after it was heard the sound goes out. These three make picture and sound fit, and they are different in each house;
  - `--dante IFACE` and `--dante-name NAME`, the network card and the name of the Dante device;
  - `--hears LEFT RIGHT`, the two channels that it hears, each as `CHANNEL@DEVICE` and in quotes when there is a space in it: `--hears "STREAM master L@soundgrid-pp" "STREAM master R@soundgrid-pp"`. Another source that Dante Controller sets is kept and counts more, also when this option changes later; what is only taken away there comes back at the next start. Without this it hears nothing until Dante Controller says what.

  - `--pre ADDRESS` and `--post ADDRESS`, the pages of Presenter. A `%` in an address is written as it is;
  - `--keep-free-gb 20`, when something else than 5 GB of the disk with the recordings has to stay free.
  - `--people companion,page,dcontroller-page,mcontrol-page`, the names under which people work: the Stream Deck, the page of streamer, and the button on dcontroller's page that puts a late sound right during a broadcast, by the old and the new name of dcontroller. Without this it is the first two, and that button gets a `403`.

  With an address that is none, or a number out of its bounds, the engine does not start, and the log says why.

  People can change `--pre`, `--post`, `--keep-free-gb`, `--sound-ms`, `--fade-ms` and `--tail-ms` on the page. What they have changed counts more than what stands here, also after a new version.

  `streamer-engine --help` has the rest.
- **`~/.config/streamer/out.env`**, needed. `FOLDER=` is where the recordings go. It is not made, because its disk may be away: then the recording waits for it.
- **`~/.config/streamer/server.env`**, when others open the page: `OPTIONS=--site NAME`, its public name. A browser on another computer plays the live picture and the sound only on `https://`. It takes:
  - `~/.config/streamer/cloudflare.token`, readable only by this user, the token with which the certificate is got and renewed. Its first line is read at each attempt, so a new one needs no restart;
  - the port 443. **On stream-snv and stream-pp it is Restreamer's, so `--site` is not set there:** `https://streamersnv.newlevel.media` and `https://streamerpp.newlevel.media` lead through Cloudflare to port 8785, from the hall too, and need nothing on the computer;
  - the name itself in the network of the house and at Cloudflare, behind its login.

  Without all this the page is only at `http://ADDRESS:8785`, and there always. What is missing is in `problems` of the status.

  `--clock ADDRESS:PORT` belongs there too when dsync answers elsewhere than at `127.0.0.1:8898`. From it the page knows whether the clock goes with that of the rig.
- **`~/.config/streamer/tray.env`**, when others open the page at another address than this computer: `OPTIONS=--url https://…`. The icon opens and copies it.
- **`/run/vstack/share`**, the folder in which programs give pictures to each other on the graphics card. It has to be there after each boot and belong to the user of streamer, so it is made by `tmpfiles.d`. Without it the page has no picture; the broadcast goes on.
- **The ports from 319 on for programs of a user:** `net.ipv4.ip_unprivileged_port_start = 319` in `/etc/sysctl.d`, as mediabox sets it where OBS takes its sound from Dante. The Dante device of the engine follows Dante's clock on 319, and without it runs on the clock of the computer. The page needs 443 under its public name. A higher value there would take the clock away.
- **`libnstack.so`** in `/usr/lib/nstack`, our own library for NDI. The file is private and not in the archive. With it the broadcast is in the network as `STREAM-SNV (stream)`, on the port 5961, where those who take it know it from. It goes by the same settings of NDI as OBS (`~/.ndi/ndi-config.v1.json`). Without it `streamer-ndi` says so in the log and tries again, and everything else goes on.
- **The memory.** The engine, the recording and NDI keep their memory in place, so that no picture waits for the disk when another program takes the rest of it. For that the user may lock as much as it wants: `[Service]` and `LimitMEMLOCK=infinity` in `/etc/systemd/system/user@.service.d/`. It holds from the next start of the computer on. Without it they run too, and the log says that the memory can be put on the disk.
- **The processor.** The engine comes before the other programs, so that a browser on the same computer does not hold up the broadcast (streamer#34). For that the user may give a real-time priority up to 10: `[Service]` and `LimitRTPRIO=0:10` in `/etc/systemd/system/user@.service.d/`. Only the engine's unit asks for it. It holds from the next start of the computer on. Without it the engine runs too, and the log says that other programs can hold it up.
- **`dleg.slice`.** The engine runs in it, because the network of Dante takes nothing from outside of it (dstack, `docs/two-networks.md`).
- **`/etc/mediabox/machine.json`** says which machine it is. Without it the status says so.
- **The cores.** Nothing here chooses any. A computer that keeps some for others says so in a drop-in (`CPUAffinity=`).
- **Libraries for Chromium**, from Ubuntu: `libasound2t64 libatk-bridge2.0-0t64 libatspi2.0-0t64 libcairo2 libcups2t64 libgbm1 libnss3 libpango-1.0-0 libxcomposite1 libxdamage1 libxfixes3 libxkbcommon0 libxrandr2`. Without them `streamer-pages` ends at every start.
- **Libraries for the icon**, from Ubuntu: `libgtk-3-0t64 libayatana-appindicator3-1`. It is shown on the desktop `:0`.
- The driver of the graphics card is used as it is there. The card has to encode H.264 through Vulkan, and from 1.1.0 on to decode it too, in 4K: PGM on the page is the broadcast itself, taken back from restreamer and decoded again. Without that `streamer-final` ends at every start, PGM stays black with the reason in it, and the broadcast goes on.

What streamer keeps itself is in `~/.local/state/streamer` (what is on, the settings, the Dante device, the certificate) and `~/.local/state/streamer-pages`. A new version leaves both.

## Seeing that it runs

`curl http://127.0.0.1:8785/api/status` says the version, `health` and `problems`. `systemctl --user list-dependencies streamer.target` shows the eight parts, and `journalctl --user -u 'streamer-*'` what they say.

`scripts/pack.sh` makes the archive and `scripts/check-pack.sh` installs it in an empty home folder and looks at it. CI does both for every pull request.
