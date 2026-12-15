/* Configuration for the headless (DEDICATED) Linux build of the authoritative
   Armagetron Advanced sources. Derived from src/config_ide.h, the project's own
   non-autoconf template, with the SDL/GL/PNG/Z entries removed because a
   dedicated build never uses them. Paths are supplied as -D defines by
   build_headless.sh; only feature macros live here. */
#ifndef ARENA_HEADLESS_CONFIG_H
#define ARENA_HEADLESS_CONFIG_H

#define STDC_HEADERS 1
#ifndef DEDICATED
#define DEDICATED 1
#endif

#define HAVE_SELECT 1
#define HAVE_UNISTD_H 1
#define HAVE_SOCKLEN_T 1
#define HAVE_LIBM 1

#define HAVE_SINF 1
#define HAVE_COSF 1
#define HAVE_TANF 1
#define HAVE_ATAN2F 1
#define HAVE_SQRTF 1
#define HAVE_LOGF 1
#define HAVE_EXPF 1
#define HAVE_FABSF 1
#define HAVE_FLOORF 1
#define HAVE_WMEMSET 1

#define HAVE_LIBXML2 1
#define HAVE_LIBXML2_WO_PIBCREATE 1

#define VERSION "0.4.1-headless"

#endif
