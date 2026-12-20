# NIRUTANK network protocol, version 1

NIRUTANK plays over the local network and Tailscale only. One player hosts,
the other joins. This document describes what goes over the wire; the code is
in `src/net/`.

## Ports and addresses

| What | Protocol | Port | Direction |
|---|---|---|---|
| Game | TCP | 7466 | inbound on the host |
| LAN discovery | UDP broadcast | 7467 | inbound on the player who joins |

The host listens only while it is hosting. Both sides talk only to these
addresses and refuse everything else (a refused connection is closed before
anything is read):

- loopback (127.0.0.0/8, ::1)
- private IPv4: 10.0.0.0/8, 172.16.0.0/12, 192.168.0.0/16
- IPv4 link-local 169.254.0.0/16, IPv6 link-local fe80::/10
- IPv6 unique local fc00::/7
- Tailscale: 100.64.0.0/10 and fd7a:115c:a1e0::/48

IPv4-mapped IPv6 addresses (`::ffff:192.168.1.2`) count as the IPv4 address
they carry. Joining a name that resolves only to other addresses is refused
with a message instead of a connection attempt.

## Discovery

While a host waits for an opponent it sends, once a second, one UDP packet

```
NIRUTANK-HOST 1 <tcp-port> <name>
```

to 255.255.255.255:7467, to the directed broadcast address of every IPv4
interface on the local network, and to 127.0.0.1:7467. The join screen
listens on UDP 7467 (shared, so several copies on one computer work), ignores
packets over 512 bytes, malformed packets and packets from refused addresses,
and forgets a host it has not heard for 4 seconds. Tailscale does not carry
broadcasts; Tailscale peers are listed from `tailscale status --json`
instead.
## Lines

Every message is one line of printable ASCII ended by `\n` (a `\r` before it
is ignored), at most 8192 bytes. Keywords are upper case, fields are
separated by spaces, with at most 64 fields. A line that is too long, is not
UTF-8, contains control characters or is not exactly one of the messages
below is a protocol error: the receiver sends `ERROR <reason>` and closes
the connection. More than 64 messages in one second is also an error. Names
are cut to 24 printable ASCII characters (`PLAYER` when empty). Game ids and
seeds are 64-bit numbers in 16 hexadecimal digits. Coordinates are
zero-based columns and rows, 0 to 31.

| Message | Meaning |
|---|---|
| `HELLO 1 <name>` | the guest's first line: protocol version and name |
| `RESUME <game-id>` | right after HELLO when the guest reconnects to an unfinished game |
| `WELCOME 1 <name>` | the host accepts |
| `SETUP <game-id> <seed> <n> <theatre> <h\|g> <extras\|-> <rules>` | the host proposes a battle (see below) |
| `READY <commitment>` | the sender has deployed; 64 hex digits |
| `ACT <turn> <ammo> <x> <y>` | an action: `shell`, `cluster`, `drone` or `smoke` aimed at a cell |
| `ACT <turn> barrage <x> <y> <x> <y>` | an artillery barrage: two shells at once |
| `RES <turn> <x.y.c>... [k.<i>.<x>.<y>.<o>]... [down]` | the defender's answer to ACT |
| `REVEAL <salt> <fleet>` | after the battle: the placement and the secret behind READY |
| `RESIGN` | the sender gives up |
| `REMATCH offer\|accept\|decline` | after a battle; on accept the host sends a new SETUP |
| `SYNC <game-id> <received>` | on resume: how many game messages the sender has received |
| `PING <n>` / `PONG <n>` | keepalive every 5 seconds |
| `BYE` | the sender leaves for good |
| `ERROR <text>` | refusal or protocol error; the connection closes |

A battle holds at most 5000 actions.

## Handshake and setup

```
guest: HELLO 1 Ada
host:  WELCOME 1 Nicklas
host:  SETUP 3f2a9c0d11e4b7a1 00000000075bcd15 10 forest h antiair,artillery 9e1f0c4d2b7a6e38
```

The SETUP fields: the game id; the map seed; the board size (8, 10, 12 or
14); the theatre id (`forest`, `fjord`, `desert`, `city`, `winter`); `h`
when the host fires first, `g` when the guest does; the extra vehicle ids,
comma separated, or `-`; and the rules fingerprint, the first 16 hex digits
of the SHA-256 of the built-in data files. Both sides generate the same map
from the seed. A guest whose fingerprint differs, or that does not know the
theatre, size or a vehicle, answers with ERROR. The host is side 0, the
guest side 1.

A host with another protocol version answers `ERROR version`. A host that
already has an opponent answers `ERROR busy` (after waiting one second for a
possible RESUME line). The guest must say HELLO within 10 seconds.

## Hidden boards and the commitment

Neither side ever sends its placement during the battle. When a side has
deployed it sends

```
READY <hex(sha256("nirutank-1:" + salt + ":" + fleet))>
```

where `salt` is 32 random hex digits kept secret until the end and `fleet`
is the placement as `x.y.o` per vehicle in roster order, comma separated
(`o` is the number of quarter turns clockwise). The battle starts when both
READY lines have arrived.

## Actions and answers

The side to move sends ACT with the number of the turn (counted from 0 over
both sides). The defender checks it (the sender's turn, ammunition left,
the artillery ready, a cell that may be targeted), resolves it against its
own board and answers with RES for the same turn. Both sides then apply the
action and the answer; the next turn belongs to the other side. Smoke is
aimed at the sender's own sector and is answered with an empty RES.

Each `x.y.c` names a cell of the action and what happened there:

| c | Result |
|---|---|
| `m` | miss |
| `h` | hit |
| `a` | armour held: a vehicle is there, the cell needs another hit |
| `u` | uncertain: forest, smoke or the storm hide the result |
| `c` | cover: ruins stopped the splash |
| `w` | water: a splash |
| `s` | drone: a vehicle is here |
| `e` | drone: nothing here |
| `n` | drone: the cell is hidden by smoke or the storm |

`k.i.x.y.o` reports that vehicle number `i` of the roster was destroyed and
stood at `x,y` turned `o` times; it stays on the map as a wreck. `down`
means anti-air shot the drone down (and then the answer has no cells).

The sender checks every answer for structure before applying it: the cells
must be exactly the ones it aimed at, no hits on water, no cover outside
ruins, no wreck where a vehicle cannot stand, no vehicle destroyed twice,
no damage from a drone. Anything else ends the session with an error.

## The end: reveal and verification

When the last vehicle of a side is destroyed, or a side resigns, both sides
send REVEAL. Each recomputes the other's commitment from the salt and the
placement, checks that the placement is legal on the map, and replays every
answer of the battle against it. A mismatch is shown to the player as
PLACEMENT DID NOT MATCH; a match as PLACEMENT VERIFIED.

## Dropped connections

Both sides count the game messages (SETUP, READY, ACT, RES, REVEAL,
RESIGN) they have sent and received. If the connection drops during an
unfinished battle without BYE (or nothing arrives for 15 seconds), the guest
reconnects every 2 seconds for up to 2 minutes and the host keeps listening
for it (150 seconds). On reconnecting:

```
guest: HELLO 1 Ada
guest: RESUME 3f2a9c0d11e4b7a1
host:  WELCOME 1 Nicklas
host:  SYNC 3f2a9c0d11e4b7a1 14
guest: SYNC 3f2a9c0d11e4b7a1 13
```

Each side then sends again the game messages the other has not received,
in order, and the battle continues.

## Firewall

The host needs TCP 7466 inbound and the joining player UDP 7467 inbound
(only for the automatic LAN list; typing the host's address works without
it), from the local network ranges and Tailscale. On Windows, allow
NIRUTANK on private networks when Windows asks the first time you host.
