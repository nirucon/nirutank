# NIRUTANK

A retro hidden-grid artillery game on land. Both sides hide their vehicles
on a map of forests, hills, lakes, dunes, ruins and snow, then take turns
shelling the other's sector until one side has nothing left. Play a
campaign against the computer, a friend at the same computer, or anyone on
your local network or Tailscale. Written in Rust, with its own pixel
renderer and chip-sound synthesizer, for Linux and Windows. Part of the
[NIRUX](https://github.com/nirucon/nirux) suite as an optional extra.

![The title screen with the CRT effect](docs/screenshots/title-field-crt.png)

![A battle in the forest: the enemy sector on the radar, your own on the map](docs/screenshots/battle-field.png)

## How it plays

You see two sectors. On the left is the enemy's, as a green radar screen
with a sweeping beam: it shows only what your shells, drones and wrecks
have told you. On the right is your own, as a field map with your vehicles
and every crater the enemy has made. A vehicle is destroyed when all its
cells are hit, and stays on the map as a burnt-out wreck.

- **Vehicles:** jeep (2 cells), truck (3), tank (4), command vehicle (5) and
  radar truck (an L of 4). The fleet grows with the board.
- **Terrain matters.** Forest and palm groves hide what a shell hits: the
  answer is UNCERTAIN until a second shell, a drone or a wreck confirms it.
  Hills, dunes and ruins protect: a vehicle cell there needs two hits.
  Ruins also stop the splash of cluster shells. Water holds no vehicles.
  Frozen lakes carry only tracked snow vehicles.
- **Ammunition, limited by board size:** the shell (one cell, never runs
  out), the cluster shell (five cells in a plus), the drone (shows which of
  nine cells hide a vehicle, no damage) and smoke (hides nine cells of your
  own sector for two enemy turns, so shells there come back uncertain).
- **Boards:** 8x8 QUICK (about 5 minutes), 10x10 STANDARD, 12x12 TACTICAL
  and 14x14 LONG.

| | |
|---|---|
| ![Deploying in the forest](docs/screenshots/place-field.png) | ![Aiming a cluster shell in the fjords](docs/screenshots/aim-field.png) |
| ![Desert battle with artillery and anti-air](docs/screenshots/desert-field.png) | ![Winter whiteout, NIRUX theme](docs/screenshots/winter-nirux.png) |

## Campaign

Fifteen missions in five theatres, three each, against an easy, normal or
hard computer. Each theatre has its own maps and opens a new vehicle:

| Theatre | Ground | Unlocks |
|---|---|---|
| Forest | woods, hills and lakes | the base set |
| Fjord | steep hills and long fjords | **Anti-air**: shoots down drones next to it |
| Desert | sand, dunes, oases with palms | **Artillery**: fires two shells in one turn, then reloads for three |
| City | ruins that give cover, rivers | **Armoured carrier**: two hits per cell anywhere |
| Winter | snow, frozen lakes, a drifting snowstorm that hides part of the map | **Snow tracker**: tracked, crosses the ice |

Progress is saved. Unlocked vehicles can be added to skirmish and network
games; in network games the host picks the map and the vehicles, and both
sides get the same set.

![The campaign](docs/screenshots/campaign-field.png)

## The computer

- **Easy** fires mostly at random and sometimes follows up a hit.
- **Normal** hunts in a checkerboard, follows hits, sends drones now and
  then and uses its artillery.
- **Hard** keeps a probability map of every way the remaining vehicles can
  stand, weighed by the terrain, what it has seen and what it has hit, and
  chooses shells, clusters, drones, smoke and barrages from it.

The computer only ever sees what a human would: it plans in a worker thread
from the same public information, never from your hidden board.

## Network games and fair play

One player chooses **Network game, Host a game**, the other **Join a
game**. Games on the LAN appear by themselves, online Tailscale peers are
listed, or a name or address can be typed. A dropped connection is resumed
without losing a shot.

Neither side ever sends its board. Each keeps its own vehicles and answers
every shot itself. Before the first shot each side sends a SHA-256
commitment to its placement; when the battle ends both reveal the placement
and the secret, and each side replays every answer the other gave against
it. A side that lied about a hit is shown as **PLACEMENT DID NOT MATCH**.
Impossible answers (a report for other cells than were shot at, a hit on
water, a wreck where no vehicle can stand) are refused during the battle.

NIRUTANK accepts and connects only to private addresses: the local network
(10/8, 172.16/12, 192.168/16, 169.254/16, fe80::/10, fc00::/7) and Tailscale
(100.64.0.0/10 and fd7a:115c:a1e0::/48). It never uses the internet or a
server. The host listens on TCP port 7466 while hosting and announces the
game over UDP port 7467. The protocol is in [docs/PROTOCOL.md](docs/PROTOCOL.md).

- **Firewall on Linux:** on NIRUX the extra opens the two ports for the local
  network when the firewall (NIRUSEC, ufw) is on; Tailscale traffic is
  always allowed there. Elsewhere allow TCP 7466 (to host) and UDP 7467 (to
  see LAN games) from your local network, or type the host's address.
- **Firewall on Windows:** allow NIRUTANK on private networks when Windows
  asks the first time you host.

## Install

**NIRUX:**

```sh
nirux extras install nirutank
```

**Other Linux (x86_64, glibc 2.34 or newer, X11 or XWayland):** download
`nirutank-VERSION-x86_64-linux.tar.gz` from the
[releases](https://github.com/nirucon/nirutank/releases), unpack it, and run
`./install.sh` (or `./install.sh --uninstall`). It installs to
`~/.local/bin` with a menu entry and icon. The program needs the ALSA
library (`libasound2`), which every desktop has.

**Windows (x86_64):** download `nirutank-VERSION-windows-x86_64.zip`,
unpack it and start `nirutank.exe`. There is nothing to install.

Check downloads against `SHA256SUMS` on the release page;
`SHA256SUMS.minisig` is its [minisign](https://jedisct1.github.io/minisign/)
signature with the NIRUX release key.

**From source:** `cargo build --release` (Rust 1.85 or newer; on Linux the
ALSA and X11 development headers, for example `libasound2-dev libx11-dev
libx11-xcb-dev` on Debian).

## Keys

Everything works with the keyboard and with the mouse.

| Key | Does |
|---|---|
| Arrows, mouse | Aim |
| Enter, Space, left click | Fire; when deploying, place a vehicle (on a placed one: pick it up) |
| 1 2 3 4, Tab, wheel, right click | Shell, cluster, drone, smoke (smoke is aimed at your own sector) |
| 5 or B | Artillery barrage: pick two targets |
| R, right click, wheel | Turn the vehicle when deploying |
| A, X, F | Deploy the rest automatically, clear, ready |
| Esc | Menu: resume, resign, settings, help |
| M, C, P | Sound on or off, CRT effect, next palette |
| F11 | Fullscreen |

## Look and sound

A 480x270 pixel screen scaled in whole steps, so it stays crisp at any
window size and on HiDPI screens, with an optional CRT effect. Palettes:
FIELD MAP (an old military map with a green radar), RADAR, AMBER and NOIR;
on NIRUX the game follows the active desktop theme live and checks the
contrast. Shells fly in an arc, hits burst into sparks and smoke, misses
throw up earth, water splashes, wrecks burn for a while. The animations are
calm and stop when nothing happens: an idle game uses no CPU, and the radar
sweep can be turned off in the settings. Chip sounds
are made at run time: the gun, the incoming whistle, the splash with its
echo, the blast, armour ringing, the drone, a bugle on victory. M mutes.

## Settings and files

| What | Linux | Windows |
|---|---|---|
| Settings | `~/.config/nirutank/config.toml` | `%APPDATA%\nirutank\config.toml` |
| Campaign progress | `~/.local/share/nirutank/campaign.toml` | `%APPDATA%\nirutank\campaign.toml` |
| Battle in progress | `~/.local/share/nirutank/battle.json` | `%APPDATA%\nirutank\battle.json` |

## Adding vehicles, terrain and maps

Vehicles, terrain, ammunition, board sizes, theatres and the campaign are
data, not code: the TOML files in [data/](data/) are built into the program.
A new vehicle is a new `[[vehicle]]` with a shape drawn in `#` and `.`, a
new terrain a new `[[terrain]]` with its armour, whether it hides and who
may stand on it, and a new theatre a list of terrain features to paint.
Both players of a network game must have the same data; the game compares a
fingerprint of it before the battle.

## Development

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked --release          # rules, data, AI, campaign, protocol, network, UI
sh tests/xvfb.sh target/release/nirutank 97 /tmp/xvfb   # real window, private Xvfb
nirutank --screenshots /tmp/shots     # the screens in every palette
nirutank --render-sounds /tmp/sounds  # every sound as WAV
tools/release.sh dist                 # Linux (Debian 12 container) + Windows assets
sh tests/wine.sh dist/nirutank-*-windows-x86_64/nirutank.exe 96 /tmp/wine
```

Dependencies are MIT, Apache-2.0, BSD, ISC or zlib licensed; `cargo deny
check licenses` enforces it (see `deny.toml`).

## Licence

MIT, (c) 2026 Nicklas Rudolfsson. The capitals of the pixel font come from
the NIRUX pixel font in NIRUKIT (MIT, same author).
