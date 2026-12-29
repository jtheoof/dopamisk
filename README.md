<div align="center">
  <img src="assets/icon.svg" alt="" width="120">
</div>

# Dopamisk

Dopamisk is a free companion for EVE Online on Linux, written in Rust. It shows
a live picture of each of your clients, puts intel on a map, gives all your
characters the same overview, sorts your d-scans, finds your assets, shows your
corporations' projects, and keeps count while you mine.

![A game client that fills the screen, with live pictures of four clients in a row above the ship's controls](site/img/previews.webp)

*Click a picture to go to that client. The game shown here is a drawing, and
the pilots are made up.*

| ![The Mining window: ore left, and who mines how fast](site/img/mining.png) | ![The Intel window: the latest reports](site/img/intel.png) |
| --- | --- |

It's made for Wayland (KDE Plasma, Hyprland, Sway, GNOME). X11 mostly works
too, and Windows isn't supported for now. You can read more in the
[guide](https://jtheoof.github.io/dopamisk/guide.html).

Dopamisk runs on your computer. We don't have a server, so we never get your
data. It does talk to EVE and a few other sites, and
[this page says what each of them gets](https://jtheoof.github.io/dopamisk/data.html).

## Install

```sh
curl -sSL https://raw.githubusercontent.com/jtheoof/dopamisk/master/install-github.sh | bash
```

Then open a new terminal and run:

```sh
dopamisk start
```

To use keyboard shortcuts, your user has to be in the `input` group.
[Here's how to set that up](https://jtheoof.github.io/dopamisk/install.html#input).

## Build

You need the latest stable Rust, and a few
[libraries](https://jtheoof.github.io/dopamisk/install.html#build).

```sh
git clone https://github.com/jtheoof/dopamisk
cd dopamisk
./install-local.sh
```

## Contribute

Bugs and ideas go in the [issues](https://github.com/jtheoof/dopamisk/issues).
If you want to change the code, read [AGENTS.md](AGENTS.md) first, and run
`scripts/check.sh` before you push. The repository is public, so please don't put
real pilots or home systems in tests and screenshots.

## Thanks

Dopamisk started as a fork of [Nicotine](https://github.com/isomerc/nicotine)
by Isomerc. Much of the intel, map and alerts comes from
[RIFT](https://riftforeve.online) by Nohus. EVE's settings pages build on
[EVE Wrench](https://github.com/eve-wrench/eve-wrench-app), and what mining
sites hold comes from the [EVE University Wiki](https://wiki.eveuniversity.org).

## Licence

Dopamisk has the [MIT](LICENSE.md) licence, except for
`assets/eve/contents.json`, which is CC BY-SA 4.0.

Dopamisk is made by players. EVE Online, its ships, items, names and logos
belong to Fenris Creations, not to us.

This material is used with limited permission of CCP Games. No official
affiliation or endorsement by CCP Games is stated or implied. CCP Games is now
called Fenris Creations.
