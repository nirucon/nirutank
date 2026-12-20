# Changelog

## 1.0.0 (2026-12-20)

The first release.

- Hidden-grid artillery on land: hide jeeps, trucks, tanks, a command
  vehicle and a radar truck, then shell the enemy's sector in turns.
- Terrain that matters: forest and palm groves hide hits (UNCERTAIN until
  confirmed), hills, dunes and ruins need two hits, ruins stop cluster
  splash, water holds nothing, frozen lakes carry only tracked vehicles, and
  a winter snowstorm drifts across the map.
- Limited ammunition per board: shells, cluster shells, drones and smoke.
- Four boards from 8x8 QUICK to 14x14 LONG; the fleet and the ammunition
  grow with the board.
- A campaign of fifteen missions in five theatres (forest, fjord, desert,
  city, winter) that unlocks anti-air, artillery, the armoured carrier and
  the snow tracker for skirmish and network games. Progress is saved.
- The computer on three levels; HARD plans from a probability map over the
  terrain and the remaining vehicles, and never sees your board.
- Two players at one computer, with a hand-over screen between turns.
- Network games over the LAN and Tailscale with a versioned line protocol,
  automatic LAN discovery, Tailscale peers listed, resume after a dropped
  connection, and cheat resistance: each side keeps its own board, answers
  every shot, commits to its placement with SHA-256 and reveals it at the
  end, where every answer is checked.
- Vehicles, terrain, ammunition, boards, theatres and the campaign are
  TOML data built into the program.
- Retro pixel look: a radar screen with a sweeping beam, a field map,
  shells in flight, sparks, smoke, splashes and burning wrecks, palettes
  FIELD MAP, RADAR, AMBER and NOIR, and the NIRUX theme on NIRUX, with an
  optional CRT effect. Crisp at any size and on HiDPI screens.
- Chip sounds made at run time and a title march; M mutes.
- Keyboard and mouse throughout. An idle game uses no CPU.
- Linux (x86_64) and Windows (x86_64) builds.
