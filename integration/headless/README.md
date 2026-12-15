# Headless (DEDICATED) native build — Linux

Status: **builds, links and runs headless on Linux**. A deterministic
step-level API for RL remains **absent**; this document states exactly what is
proven, how to reproduce it, and the precise call sites a step API must address.

## Reproduce

```bash
cd integration/headless
chmod +x build_headless.sh   # needed only when restored from a patch (mode is not in a plain diff)
./build_headless.sh          # ~90 s on 16 cores, no autotools, no root needed
./../../build/headless/bin/armagetronad-dedicated --record out.aarec
```

`build_headless.sh` compiles the authoritative sources in
`upstream/armagetronad/src` with `-DDEDICATED`, using the file lists from
`src/Makefile.am`, and links `build/headless/armagetronad-dedicated`.
Configuration is `config.h` in this directory: `src/config_ide.h` (the
project's own non-autoconf template) with SDL/GL/PNG/Z removed, since a
dedicated build never uses them. No source file of the authoritative tree is
modified by the build.

Two client-only translation units are excluded: `render/testgl.cpp` (a `main()`
test program) and `render/rConsoleGraph.cpp` (duplicate `sr_Read_stdin`/
`sr_Unblock_stdin` symbols; the dedicated server uses `render/rConsoleCout.cpp`).

`tResourceManager.cpp` needs `libxml2`; its `libxml/nanohttp.h` is present at
`/usr/include/libxml2`, which is why the include path must contain it.

## Verified results (2026-12-13, re-measured 14:46 UTC)

```
clean-room build from an empty build/ directory (rm -rf build/headless):
  compile_failures=0  link_exit=0  build_exit=0
  binary: build/headless/bin/armagetronad-dedicated  2,328,952 bytes
  sha256 609e0d32cbd9b56e124d6b690df9b8f311f711d304663c7878943e41de067014
  (identical to the previous build: the binary is reproducible)

headless run (30 s, no display, no X, no SDL):
  run_exit=124 (killed by timeout: the server idles)
  "Nobody there. Taking a nap..."  "Timestamp:"  "Uptime: 0 seconds."
  fatal/map-load/internal errors: 0
  recording written: build/headless/run/smoke.aarec  53,071 bytes
  header: "VERSION L0.4.1-headless" / "DEDICATED 1"
  sha256 3476d3d83eceb9fa09d7e82a38f2d7663256cf1847d778ab19075c8f5f926ff7
```

The recording is **not** byte-reproducible, and its hash must not be used as a
reproduction check. The engine's `.aarec` stream embeds wall-clock timestamps:
two runs of identical invocation and identical duration (8 s each) produced
51,183 and 51,184 bytes and first differed at byte ~50,416. A recording hash
quoted anywhere in this tree identifies that one run; it does not prove equal
output.

The binary hash is **not** a reproduction check either (corrected 15:05 UTC):
the same sources built under two different roots give two 2,328,952-byte
binaries with different SHA-256 (`609e0d32…` here, `2f9d31ab…` from a fresh
extraction tree) because 53 absolute source paths are embedded. Compare
`compile_failures`/`link_exit` and the sources instead.

The runtime data tree is assembled by the script from `upstream/runtime`
(`config/`, `language/` including `languages.txt`, `resource/`, `models/`,
`textures/`, `sound/`). `language/languages.txt` is required — without it
`tLocale` aborts with "Language British English not found".

## A match cannot be produced on this host (2026-12-13, 15:02-15:04 UTC)

Measured, not inferred, because a startup run is not an episode:

- Three sequential 12 s runs wrote `run/rec1.aarec` 51,521 B, `run/rec2.aarec`
  51,519 B, `run/rec3.aarec` 51,524 B, header `VERSION L0.4.1-headless`. Their
  content is the settings/random preamble: no cycle, no round, no transition.
- `PLAYERS` answers `Listed 0 players` before and after `START_NEW_MATCH`.
  `NUM_AIS 2`, `SP_NUM_AIS 2`, `AI_IQ 60` are accepted and
  `upstream/armagetronad/config/aiplayers.cfg.in` is installed as
  `run/data/config/aiplayers.cfg`, yet no AI player is created: the dedicated
  server has no player source of its own, it waits for a connecting client.
- `--playback run/rec1.aarec` re-enters server mode and idles (exit 124); there
  is no gameplay in the file to replay.

Consequence: **zero completed episodes**. Do not report a multi-episode run, an
episode count or a transition count from this build until a client is present or
the step API below exists.

## What is still missing for a step-level simulator

The native loop is real-time and network-driven:

- `tron/gGame.h:97` — `virtual void Timestep(REAL time, bool cam=false)`
  carries an explicit time, but its body reads the engine clock itself:
  `tron/gGame.cpp:3325` `s_Timestep(grid, se_GameTime(), false)`, and
  `tron/gGame.cpp:4288`, `:4652` also call `se_GameTime()`.
- `tron/gGame.h:100` — `GameLoop()` drives network `Select` and wall-clock
  timing; it is not a fixed-dt stepper.
- `engine/eGameObject.h:217` — `s_Timestep(eGrid*, REAL currentTime,
  REAL minTimestep)` is already time-parameterized, so the physics layer can be
  stepped deterministically **if** the game layer stops sourcing its own clock.
- `engine/eTimer.cpp:248`, `:267`, `:492` — timers read `tSysTimeFloat()`.

Required work, in order:

1. A time-source seam (an injectable clock used by `se_GameTime()` and
   `tSysTimeFloat()`) so a caller can advance simulated time by exactly `dt`.
2. A harness that constructs `gGame`, spawns cycles, applies actions, calls
   `Timestep(simTime)` and reads back positions, trails, deaths.
3. Native-parity fixtures: recorded action/observation sequences replayed
   against the native build and compared bit-for-bit with the Rust bridge
   evaluation of the same sequence.

Until 1–3 exist, the Rust bridge simulator is not a native-equivalent
simulator, and no dataset recorded through it can be accepted as training
evidence.
