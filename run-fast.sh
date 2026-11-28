  # The lighter setup: Series S profile, 1920x1080 out (the title's own upscaler, no FSR to 4K),
  # scaled to the screen by gamescope; the guards' lock shared (port 6); the title's stores and
  # copies into guarded memory put beside the guards; two refresh helpers (8 cores); the heaps'
  # rounds asked for at the title's submit. Measured with a release build (build-xwin.sh --release).
  # If clothes look plastic or skin waxy, take out VICTORY_PORT_GUARD or VICTORY_ROUND_AT_SUBMIT.
  # Your own paths (TITLE_EXE, WINEPREFIX, PROTON_DIR) go in run-local.env beside this file, which git ignores.
  [ -f "$(dirname "$0")/run-local.env" ] && . "$(dirname "$0")/run-local.env"
  TITLE_EXE="${TITLE_EXE:?set TITLE_EXE to the title executable of your copy, here or in run-local.env}" \
  WINEPREFIX="${WINEPREFIX:-$HOME/Games/victory-prefix}" \
  PROTON_DIR="${PROTON_DIR:-$HOME/.steam/steam/steamapps/common/Proton - Experimental}" \
  VICTORY_CONSOLE=series-s \
  VICTORY_OUTPUT=1920x1080 \
  GAMESCOPE_W=1920 GAMESCOPE_H=1080 \
  GAMESCOPE_OUT_W=3840 GAMESCOPE_OUT_H=2160 \
  GAMESCOPE_MODE=fullscreen \
  VICTORY_PORT_GUARD=1 \
  VICTORY_STORE_BESIDE=1 VICTORY_COPY_BESIDE=1 \
  VICTORY_WIDE_WORKERS=2 VICTORY_ROUND_AT_SUBMIT=1 \
  MESA_SHADER_CACHE_MAX_SIZE=10G \
  WINE_CPU_TOPOLOGY=16:0,8,1,9,2,10,3,11,4,12,5,13,6,14,7,15 \
  scripts/linux/run.sh
