Project Avalanche @VERSION@, build @BUILD@.

## Downloads

- **Windows (x64):** `ProjectAvalanche-windows-x64-setup.exe` installs it for you alone, without administrator rights.
  Or unpack `ProjectAvalanche-windows-x64.zip` anywhere and start `Project Avalanche.exe`.
- **Linux (x64):** `ProjectAvalanche-linux-x64.tar.gz`. Unpack it into a folder of its own
  (`mkdir ProjectAvalanche && tar -xzf ProjectAvalanche-linux-x64.tar.gz -C ProjectAvalanche`) and start
  `./project-avalanche`. Built on Ubuntu 24.04; it needs a Vulkan driver and that glibc or newer.
- **Dedicated server:** `ProjectAvalanche-server-windows-x64.zip` and `ProjectAvalanche-server-linux-x64.tar.gz`:
  `avalanche-server`, headless (no GPU, sound or display), port 27450 UDP and TCP and 27451 UDP; its README.txt says how
  to run it. The game's downloads carry it too, for the launcher's HOST.

The launcher keeps the game up to date after that. `ProjectAvalanche-windows-x64.tar.gz` is for the launchers of 0.4.
`SHA256SUMS` has every file's checksum, and `gh attestation verify <file> --repo MnkyArts/ProjectAvalanche` says who
built it.

You need your own copy of the game: the launcher sets the game data up from an ISO image of your retail Xbox 360 disc of
SSX (2012), and no game data is included. The port is a work in progress; the README says what runs and how to report
problems.
