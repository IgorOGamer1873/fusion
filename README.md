# Fusion

Minecraft: Java Edition 26.4.1 in Rust, tuned and ready to play. Fusion is a fork of
[Horizon](https://github.com/horizon-rust/horizon), made for
[Igor's Box](https://github.com/IgorOGamer1873/igorsbox).

**Experimental.** Back up a world before you open it here.

## What Fusion changes

- **Mods built in:** Zoom (hold Z) and inventory tweaks (drag, wheel and one-click sorting) are on.
  An FPS counter, coordinates and keystrokes are one click away in Options > Mods.
- **Optimizations on from the first start:** asynchronous entity and particle culling, block entity
  caches and automatic GPU culling. Horizon has them, off by default.
- **Better first start:** it picks your computer's language and turns on dynamic lights, automatic
  reconnection and smooth chat. A weaker computer gets a lighter preset. Every one has a switch.
- **A profile-guided build:** the compiler optimizes the code the game really runs
  (`tools/fusion-build.sh`).
- **None of Horizon's online services:** no "I'm playing" ping, cosmetics, official server entry,
  Discord application or shared performance reports.
- The Portuguese (Brazil) texts Horizon had not translated yet.

## What you need

Your own copy of Minecraft: Java Edition. Fusion ships no Minecraft files: it prepares them from the
game you bought. Mods made for Fabric, Forge or NeoForge do not run on it.

Microsoft sign-in needs an app registration of its own, which Fusion does not have yet. Horizon's
registration is for Horizon only and is not used here.

## Build

You need Rust and JDK 25.

```sh
tools/fusion-build.sh          # the final build, guided by a profile
cargo build --profile fast -p fusion -p horizon-prepare   # a quick one to develop
```

## Credits and licence

Fusion exists because of the [Horizon team and its contributors](https://github.com/horizon-rust/horizon/graphs/contributors),
who wrote nearly all of this code. Their README is in [docs/HORIZON-README.md](docs/HORIZON-README.md).

Fusion is released under the [GNU GPL, version 3 or later](LICENSE). Horizon's code comes under the
[GNU LGPL, version 3 or later](LICENSES/LGPL-3.0-or-later.txt), and its older code under
[MIT](LICENSES/MIT.txt). The built-in mods come from
[horizon-mods](https://github.com/horizon-rust/horizon-mods) under MIT. Dependencies keep their own
licences: see the [notices](THIRD_PARTY_NOTICES.md).

Fusion is not part of Horizon, and the Horizon team does not support it: report its problems here.

NOT AN OFFICIAL MINECRAFT PRODUCT. NOT APPROVED BY OR ASSOCIATED WITH MOJANG OR MICROSOFT.
