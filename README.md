# VIctory for the RX 9070 XT and Ryzen 7 5800X3D under Linux

A fork of [VIctory](https://github.com/Marvisak/VIctory), a compatibility layer that runs an Xbox
Series title on a PC from files the user supplies. This fork runs it **on Linux under Wine/Proton** and
is **tuned for one machine: an AMD Radeon RX 9070 XT with a Ryzen 7 5800X3D** (8 cores). Thread
counts, launch settings and the work taken from other forks were chosen and measured on that pair;
on other hardware it should run, but the numbers and the defaults are not for it. It is "playable",
check the frame time table for more information.

**Upstream is [Marvisak/VIctory](https://github.com/Marvisak/VIctory)**. This tree continues
[anoyarou/VIctory-RDNA4-linux](https://github.com/anoyarou/VIctory-RDNA4-linux), which started from
Belobug/VIctory-Belobug-AMD with avatarmanz/VIctory-7900XTX's fixes.

**This repository contains no game files, code or assets.** You need your own copy of the game. It is
not affiliated with or endorsed by the game's developer or publisher.

## Where it stands (2026-11-28)

Tested on one machine:

| Part | Setup |
|---|---|
| CPU | AMD Ryzen 7 5800X3D (8 cores, 16 threads) |
| GPU | AMD Radeon RX 9070 XT, 16 GB (GFX1201) |
| RAM | 32 GB, plus 16 GB swap |
| OS | Bazzite (Fedora 44), kernel 7.2.7, KDE Plasma on Wayland |
| Driver | Mesa 26.2.2 RADV |
| Wine | Proton Experimental `experimental-11.0-20261112` with the view-tree wineserver and [`patches/wine`](patches/README.md), in gamescope |
| Direct3D 12 | vkd3d-proton's `d3d12core.dll` with dxil-spirv `b540c8a2` and [`patches/vkd3d-proton`](patches/README.md) |
| Picture | Series X profile, 3840x2160 out, rendered at 2560x1440 by the title's own upscaler (`run-fast.sh`) |

The Series X row and the two rows of ~9,300 draws were measured on this machine (the Series X one later, at a
spot with fewer draws: both rows after the ports come to about 6 ms for every 1,000 draws, the row before them
to about 7.5); the other rows are from the
machine used before (Ryzen 9 5950X, 16 cores) and are due to be measured again here. On 8 cores the
CPU sets the frame: the layer's own threads and the title's fill every core.

| Scene | Frame time |
|---|---|
| The same scene (~9,300 draws) before the ports of 2026-11-28 | 68-72 ms (14 fps) |
| **Series X profile, 3840x2160 out rendered at 2560x1440, release build, `run-fast.sh`** (where the save loads now, ~7,500-8,200 draws) | **46-49 ms (20-22 fps)** |
| The same scene after them: release build, the settings of `run-fast.sh`, Series S profile at 1920x1080 out | 55-58 ms (17-18 fps) |
| Standing in the house (~7,100 draws) | 52-54 ms (19 fps) |
| Walking in the house, camera turning (3,000-8,500 draws) | 48-66 ms (15-21 fps) |
| Driving (~4,600-6,800 draws) | 63-79 ms (13-16 fps) |
| Standing outdoors (~6,500-8,700 draws) | 56-60 ms (17-18 fps) |
| Busy outdoor scenes (~7,500-9,500 draws) | 80-86 ms (12 fps) |
| Memory | game process 14-16 GB resident |

Frame generation (`VICTORY_FIDELITYFX_FRAMEGEN=1`) works and roughly doubles the shown frames, but at
this frame rate it flickers while moving, so it is off for now.

Known to be wrong: ~330 draws a frame are dropped (the ray-tracing builder is off), so indoor light is
an approximation; loading the world takes over 40 s, and memory grows with play time.

## How to run it on Linux

Built on Linux with [cargo-xwin](https://github.com/rust-cross/cargo-xwin); no Windows machine needed.

```bash
git clone https://github.com/itsachudknocklife/VIctory-9070xt-5800x3d-linux
cd VIctory-9070xt-5800x3d-linux
cp victory.example.toml victory.toml      # then set your paths, outside this folder
scripts/linux/build-xwin.sh --diag
```

The setup measured here is a release build started with `run-fast.sh`:

```bash
scripts/linux/build-xwin.sh --release --deploy-dir ~/Games/victory
printf 'TITLE_EXE=/path/to/your/title.exe\nWINEPREFIX=/path/to/prefix\nPROTON_DIR=/path/to/proton\n' > run-local.env
bash run-fast.sh
```

What you need (Proton, the patches, the DLLs), the launch command and the settings that matter:
**[docs/linux-wine.md](docs/linux-wine.md)**. Scripts: [scripts/linux/](scripts/linux/README.md).
Optional PlayStation button prompts: [docs/playstation-prompts.md](docs/playstation-prompts.md).
Finding a picture fault by capturing and replaying a frame: [docs/replay.md](docs/replay.md).
What was taken from other forks, what it did here and what did not help: [docs/ports-2026-11-28.md](docs/ports-2026-11-28.md).

## Credits

This is a tree of other people's work with a little on top. The history is kept, and commits taken
from elsewhere name the commit and its author.

- **[VIctory](https://github.com/Marvisak/VIctory)** by Marvisak and its contributors: the loader, the
  runtime services, the Direct3D 12 back end and the shader recompiler.
- **avatarmanz/VIctory-7900XTX**: the base of this branch (how it differs, measured on Windows:
  [docs/findings.md](docs/findings.md)), and the Linux testers' pull requests and reports
  (#13, #59, #111, #148, #166, #200 and others); the face fix of #114 with Beqren's raw typed loads.
- **beloooo (Belobug/VIctory-Belobug-AMD)**: the RX 9070 XT fixes and HUD (`81ebb7b`, `e942896`),
  prelude texture uploads (`5d6bd84`), the FSR 4.1.2 bridge (`cd8dfc0`), the ambient light idea and
  pipeline workers, and work by romainhedouin.
- **tippythetaidum** (fxceless/victory-fork#927): the half views that make faces right on Radeon;
  **bordersky/victory-linux** and **Fedalv** for testing the face pieces together under Linux.
- **borntofrag34**: the Wine branch of avatarmanz/VIctory-7900XTX#440; **LloydNicholson**: the plant fix
  (#437); **icecreammule277-dot**: `VICTORY_WC_NO_BACK` (Belobug/VIctory-Belobug-AMD#477); the authors of
  avatarmanz/VIctory-7900XTX#423, #429, #443, #446, #447, #448 and Belobug/VIctory-Belobug-AMD#512, #518.
- **[Slaktarn700/SlaktarnVI](https://github.com/Slaktarn700/SlaktarnVI)**: FSR frame generation and its
  UI-layer split (`e5b0dc81`); **[MTrv0/VIctory-AMD-UM](https://github.com/MTrv0/VIctory-AMD-UM)**: stale
  texture slots brought up to date (`0074263a`); **[crossducking/RAZDA4A-XEN](https://github.com/crossducking/RAZDA4A-XEN)**:
  the lighting settings.
- **[maren-halv/VIctory-Fast](https://github.com/maren-halv/VIctory-Fast)**: watch-journal and heap-pass
  changes (`79a92c7`, `7da8eb5`).
- **[ReTerryDavis/ReVIctory](https://github.com/ReTerryDavis/ReVIctory)** (zeex64): most of the list
  threads' speed-ups of 2026-11-28 (views kept per thread, per-draw memo, lists that hold what their
  tables show, lock-free slot keeps, buffer lookups remembered, tables that keep the title's slots, the
  mirror cache) and the loader's constant ring.
- **[privacydied/VIPRY](https://github.com/privacydied/VIPRY)**, **[NullRoz007/NiV1ctory](https://github.com/NullRoz007/NiV1ctory)**,
  **[DarxKey/quadra](https://github.com/DarxKey/quadra)**, **[ProjectLeonida/mandy](https://github.com/ProjectLeonida/mandy)**:
  shared locks for placed textures and single views, targets not asked their state at every draw, a
  scratch chunk's address asked once.
- **[kroeeee-eeee](https://github.com/kroeeee-eeee/VIctory-Linux-Proton-Wine-7900XT-XTX)**: the clock
  from the TSC under Proton and mimalloc; **[zocram4cc/victory-linux-perf](https://github.com/zocram4cc/victory-linux-perf)**:
  refresh helper count, the sweep aside, faster hashing of byte keys, the Linux launch settings;
  **[dankxylese/leotux](https://github.com/dankxylese/leotux)**: the idea of asking the kernel's page map
  directly; **[insenzaboor/victory-rtx3060](https://github.com/insenzaboor/victory-rtx3060)** (after
  ToLIManl/VIctory-Hydra): the LOD and cull switches.
- **[fxceless/victory-fork](https://github.com/fxceless/victory-fork)**, **[DexNom/VIctory](https://github.com/DexNom/VIctory)**,
  **[FQY55kai/ZJOU-VICTORY](https://github.com/FQY55kai/ZJOU-VICTORY)**,
  **[myokex/victory-amd](https://github.com/myokex/victory-amd)** (with Spexivus, joroyt, tightfall and
  Joshua Odom), **Geckomacabre** and **cxy0072019-sketch**: fixes carried through the base.
- **[HansKristian-Work/dxil-spirv](https://github.com/HansKristian-Work/dxil-spirv)** and
  **vkd3d-proton**: the shadow-pipeline fix (`694cc674`) and FSR 4 under Vulkan.
- **Kenney** and **Xelu** (both CC0): the PlayStation prompt art `victory glyphs` builds; not stored here.
- **[XCL](https://github.com/ivall/xcl)** (GPL-2.0-only) was read for how the title behaves under another
  layer; none of its code is here.
- This fork's changes were made with [Claude Code](https://claude.com/claude-code).

## License

GPL-3.0-or-later, as VIctory. See [LICENSE](LICENSE); the one file not covered is named in
[docs/asset-policy.md](docs/asset-policy.md).
