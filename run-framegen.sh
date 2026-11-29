  # run-fast.sh's speed settings with FSR to 3840x2160 (1920x1080 inside) and FSR frame generation.
  # Needs a diagnostics build (scripts/linux/build-xwin.sh --diag --deploy-dir <dir>) and both FidelityFX
  # DLLs (docs/linux-wine.md). Measured 2026-11-28: 16-18 fps made, twice that shown, ~8,000 draws.
  # Your own paths (TITLE_EXE, WINEPREFIX, PROTON_DIR) go in run-local.env beside this file, which git ignores.
  [ -f "$(dirname "$0")/run-local.env" ] && . "$(dirname "$0")/run-local.env"
  TITLE_EXE="${TITLE_EXE:?set TITLE_EXE to the title executable of your copy, here or in run-local.env}" \
  WINEPREFIX="${WINEPREFIX:-$HOME/Games/victory-prefix}" \
  PROTON_DIR="${PROTON_DIR:-$HOME/.steam/steam/steamapps/common/Proton - Experimental}" \
  VICTORY_FSR_4K=performance \
  VICTORY_FIDELITYFX_FRAMEGEN=1 \
  GAMESCOPE_OUT_W=3840 GAMESCOPE_OUT_H=2160 \
  GAMESCOPE_MODE=fullscreen \
  VICTORY_PORT_GUARD=1 \
  VICTORY_STORE_BESIDE=1 VICTORY_COPY_BESIDE=1 \
  VICTORY_WIDE_WORKERS=2 VICTORY_ROUND_AT_SUBMIT=1 \
  MESA_SHADER_CACHE_MAX_SIZE=10G \
  WINE_CPU_TOPOLOGY=16:0,8,1,9,2,10,3,11,4,12,5,13,6,14,7,15 \
  scripts/linux/run.sh
