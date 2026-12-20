NIRUTANK for Windows
====================

A retro hidden-grid artillery game: hide your vehicles on a map of
forests, hills, lakes and ruins, and shell the enemy's sector until nothing
is left. Play a campaign against the computer, a friend at the same
computer, or anyone on your local network or Tailscale.

Start it by double-clicking nirutank.exe. There is nothing to install;
keep the folder wherever you like.

Settings:           %APPDATA%\nirutank\config.toml
Campaign progress:  %APPDATA%\nirutank\campaign.toml
Battle in progress: %APPDATA%\nirutank\battle.json

Keys: aim with the arrows or the mouse, fire with Enter or a click.
1 2 3 4 or Tab choose shell, cluster, drone and smoke, 5 the artillery
barrage. When deploying: R or right click turns a vehicle, A places the
rest, F is ready. Esc opens the menu. M turns the sound on and off, C the
CRT look, P changes the palette, F11 switches fullscreen.

Network games
-------------
The first time you host a game, Windows Defender Firewall asks whether
NIRUTANK may communicate on networks. Allow it on PRIVATE networks only
(home or work). The game then listens on TCP port 7466 while you host, and
the join screen listens for LAN announcements on UDP port 7467.

NIRUTANK only accepts players from private addresses: your local network
(10.x, 172.16-31.x, 192.168.x, link-local, IPv6 unique local) and Tailscale
(100.64.0.0/10 and fd7a:115c:a1e0::/48). Everything else is refused. It
never connects to the internet.

If the firewall question was answered "no" by mistake: Windows Security >
Firewall & network protection > Allow an app through firewall, and tick
NIRUTANK for Private.

Windows may warn that the program is from an unknown publisher (it is not
code-signed). Choose "More info" and "Run anyway" if you trust the file;
check it against SHA256SUMS on the release page first.

Source, licence (MIT) and the Linux version:
https://github.com/nirucon/nirutank
