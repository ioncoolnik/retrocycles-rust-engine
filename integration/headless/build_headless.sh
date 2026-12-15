#!/bin/bash
# Headless (DEDICATED) Linux build of the authoritative Armagetron Advanced
# sources in ../../upstream/armagetronad. No autotools are used: this host has
# no autoconf/automake and no root to install them, so configuration comes from
# config.h in this directory (derived from src/config_ide.h).
#
#   ./build_headless.sh            # compile + link into build/headless/
#
#   C01_SIM_BRIDGE=1 ./build_headless.sh
#                                  # same engine compiled with the client capture
#                                  # seam, into build/headless-bridge/
#
# Output: build/headless/obj/*.o, build/headless/armagetronad-dedicated and
# build/headless/libc01sim.so (the deterministic step API, c01_sim.h; loaded by
# the learning host through ctypes). See README.md for what is established.
#
# The bridge variant adds -DHAVE_ARENA_ENGINE_BRIDGE, compiles
# integration/bridge/src/observation.cpp and links the Rust bridge staticlib
# (C01_BRIDGE_STATICLIB, default target/release/libretrocycles_arena_bridge.a).
# gGame::s_Timestep then calls arena_capture_step in this build too, so the
# learned seat can be exercised through the engine's own frame loop.
set -u
HERE=$(cd "$(dirname "$0")" && pwd)
ROOT=$(cd "$HERE/../.." && pwd)
SRC="$ROOT/upstream/armagetronad/src"
OUT="$ROOT/build/headless"
BRIDGE=${C01_SIM_BRIDGE:-0}
if [ "$BRIDGE" = 1 ]; then
  OUT="$ROOT/build/headless-bridge"
fi
OBJ="$OUT/obj"
INC="-I$HERE -I$ROOT/integration/include -I/usr/include/libxml2 -I$SRC -iquote $SRC/thirdparty/binreloc -iquote $SRC/tools -iquote $SRC/network -iquote $SRC/engine -iquote $SRC/render -iquote $SRC/ui -iquote $SRC/tron -iquote $SRC/thirdparty/particles"
DATA="$OUT/run/data"
DEFS="-DDEDICATED -DHAVE_CONFIG_H -DDONTUSEMEMMANAGER"
DEFS="$DEFS -DAA_DATADIR=\"$DATA\" -DAA_SYSCONFDIR=\"$OUT/run/etc\""
DEFS="$DEFS -DDATA_DIR=\"$DATA\" -DCONFIG_DIR=\"$DATA/config\" -DVAR_DIR=\"$OUT/run/var\""
DEFS="$DEFS -DUSER_DATA_DIR=\"~/.armagetronad-headless\" -DUSER_CONFIG_DIR=\"~/.armagetronad-headless\""
DEFS="$DEFS -DRESOURCE_DIR=\"$DATA/resource\" -DAUTORESOURCE_DIR=\"$DATA/resource/automatic\""
DEFS="$DEFS -DINCLUDEDRESOURCE_DIR=\"$DATA/resource/included\""
DEFS="$DEFS -DPROGNAME=\"armagetronad-dedicated\" -DBINDIR=\"$OUT/bin\""
BRIDGE_STATICLIB=${C01_BRIDGE_STATICLIB:-$ROOT/target/release/libretrocycles_arena_bridge.a}
BRIDGE_LIBS=""
if [ "$BRIDGE" = 1 ]; then
  DEFS="$DEFS -DHAVE_ARENA_ENGINE_BRIDGE"
  BRIDGE_LIBS="$BRIDGE_STATICLIB -ldl"
fi
CXXFLAGS="-std=c++14 -O2 -g0 -w -fPIC $DEFS $INC"
mkdir -p "$OBJ"

# File lists transcribed from src/Makefile.am (libtools, libnetwork, libengine,
# libtron). Render and ui are compiled because DEDICATED keeps their stubs.
TOOLS="tools/tArray.cpp tools/tCallback.cpp tools/tColor.cpp tools/tConfiguration.cpp tools/tConsole.cpp tools/tCrypt.cpp tools/tDirectories.cpp tools/tError.cpp tools/tEventQueue.cpp tools/tHeap.cpp tools/tLinkedList.cpp tools/tLocale.cpp tools/tMemStack.cpp tools/tRing.cpp tools/tSafePTR.cpp tools/tString.cpp tools/tSysTime.cpp tools/tToDo.cpp tools/tException.cpp tools/tRecorder.cpp tools/tRecorderInternal.cpp tools/tCommandLine.cpp tools/tRandom.cpp tools/tMemManager.cpp tools/tResourceManager.cpp"
NETWORK="network/md5.cpp network/nAuthentication.cpp network/nConfig.cpp network/nKrawall.cpp network/nKrawallPrivate.cpp network/nNetObject.cpp network/nNetwork.cpp network/nObserver.cpp network/nPriorizing.cpp network/nServerInfo.cpp network/nSocket.cpp network/nSpamProtection.cpp"
ENGCORE="engine/eGameObject.cpp engine/eGrid.cpp"
ENGINE="engine/eAdvWall.cpp engine/eAuthentication.cpp engine/eAxis.cpp engine/eCamera.cpp engine/eDebugLine.cpp engine/eDisplay.cpp engine/eFloor.cpp engine/eKrawall.cpp engine/eNetGameObject.cpp engine/ePath.cpp engine/ePlayer.cpp engine/eSensor.cpp engine/eSound.cpp engine/eTeam.cpp engine/eTimer.cpp engine/eVoter.cpp engine/eWall.cpp engine/eRectangle.cpp engine/eLagCompensation.cpp engine/eChat.cpp"
TRON="tron/gAIBase.cpp tron/gAICharacter.cpp tron/gArena.cpp tron/gArmagetron.cpp tron/gCamera.cpp tron/gCycle.cpp tron/gCycleMovement.cpp tron/gExplosion.cpp tron/gGame.cpp tron/gHud.cpp tron/gLanguageMenu.cpp tron/gLogo.cpp tron/gMenus.cpp tron/gParser.cpp tron/gParticles.cpp tron/gSensor.cpp tron/gServerBrowser.cpp tron/gSparks.cpp tron/gSpawn.cpp tron/gStuff.cpp tron/gTeam.cpp tron/gWall.cpp tron/gWinZone.cpp tron/gFriends.cpp tron/gServerFavorites.cpp"
RENDER=$(cd "$SRC" && ls render/*.cpp | grep -v -e testgl.cpp -e rConsoleGraph.cpp)
UI=$(cd "$SRC" && ls ui/*.cpp)

fail=0
: > "$OUT/failures.txt"
# parallel compile; each object writes its own error file so failures stay
# attributable to one source
export CXXFLAGS SRC OBJ
printf '%s\n' $TOOLS $NETWORK $ENGCORE $ENGINE $TRON $RENDER $UI | \
  xargs -P "$(nproc)" -I '{}' bash -c '
    f="{}"; o="$OBJ/$(echo "$f" | tr "/" "_").o"
    g++ $CXXFLAGS -c "$SRC/$f" -o "$o" 2> "$o.err" || echo "$f"
  ' > "$OUT/failed_sources.txt"
while read -r f; do
  [ -z "$f" ] && continue
  echo "FAIL $f" | tee -a "$OUT/failures.txt"
  head -6 "$OBJ/$(echo "$f" | tr '/' '_').o.err"
  fail=$((fail+1))
done < "$OUT/failed_sources.txt"
echo "compile_failures=$fail"
if [ "$fail" -ne 0 ]; then
  exit 1
fi
# The step API and the ABI-v2 observation extractor are built into one shared
# library so a learning host can load it; the extractor is the same translation
# unit the capture pipeline uses, so observations cannot drift.
SIM_OBJ="$OUT/obj-sim"
BRIDGE_OBJ="$OUT/obj-bridge"
mkdir -p "$SIM_OBJ" "$BRIDGE_OBJ"
SIM_SOURCES="$HERE/c01_sim.cpp"
BRIDGE_SOURCES=""
BRIDGE_OBJECTS=""
if [ "$BRIDGE" = 1 ]; then
  BRIDGE_SOURCES="$HERE/../bridge/src/observation.cpp"
  BRIDGE_OBJECTS=$BRIDGE_OBJ'/'*.o
fi
simfail=0
for f in $SIM_SOURCES $BRIDGE_SOURCES; do
  case "$f" in
    */observation.cpp) dir="$BRIDGE_OBJ" ;;
    *) dir="$SIM_OBJ" ;;
  esac
  o="$dir/$(basename "$f").o"
  if ! g++ $CXXFLAGS -c "$f" -o "$o" 2> "$o.err"; then
    echo "FAIL $f" | tee -a "$OUT/failures.txt"
    head -20 "$o.err"
    simfail=$((simfail+1))
  fi
done
echo "sim_compile_failures=$simfail"
if [ "$simfail" -ne 0 ]; then
  exit 1
fi

g++ -o "$OUT/armagetronad-dedicated" "$OBJ"/*.o $BRIDGE_OBJECTS -lxml2 -lm -lpthread $BRIDGE_LIBS 2> "$OUT/link.err"
link=$?
echo "link_exit=$link"
if [ "$link" -ne 0 ]; then
  head -20 "$OUT/link.err"
  exit 1
fi

# -Bsymbolic: the engine's static initialisers rely on their own copies of
# globals; without it a host that dlopens the library interposes and init crashes.
g++ -shared -Wl,-Bsymbolic -o "$OUT/libc01sim.so" "$OBJ"/*.o "$SIM_OBJ"/*.o $BRIDGE_OBJECTS -lxml2 -lm -lpthread $BRIDGE_LIBS 2> "$OUT/sim_link.err"
simlink=$?
echo "sim_link_exit=$simlink"
if [ "$simlink" -ne 0 ]; then
  head -20 "$OUT/sim_link.err"
  exit 1
fi

# Runtime layout: the data tree the binary was compiled to expect.
mkdir -p "$OUT/bin" "$DATA/config" "$OUT/run/var"
cp "$OUT/armagetronad-dedicated" "$OUT/bin/"
cp -r "$ROOT/upstream/runtime/config/." "$DATA/config/"
cp -r "$ROOT/upstream/runtime/language" "$DATA/"
cp -r "$ROOT/upstream/runtime/resource" "$DATA/"
cp -r "$ROOT/upstream/runtime/models" "$DATA/" 2>/dev/null
cp -r "$ROOT/upstream/runtime/textures" "$DATA/" 2>/dev/null
cp -r "$ROOT/upstream/runtime/sound" "$DATA/" 2>/dev/null
echo "built $OUT/bin/armagetronad-dedicated"
echo "built $OUT/libc01sim.so"
