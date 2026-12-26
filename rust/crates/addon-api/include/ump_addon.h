/*
 * ump_addon.h - the interface of Universal Music Player's add-ons (2.7, API version 1).
 *
 * An add-on is a native library (.dll on Windows, .dylib on macOS, .so on Linux) that runs
 * inside the player, as foobar2000's components do.  It exports one function,
 * ump_addon_main, which the player calls once with its UmpHost and which returns the
 * add-on's UmpAddon (or NULL to refuse to start).  Everything else is JSON text: the player's
 * messages to the add-on (handle) and the add-on's requests to the player (call).
 * docs/components.md ("Add-ons") lists the messages, the requests and the "info" fields;
 * rust/crates/addon-api is the same interface for Rust, with a kit for writing add-ons.
 *
 * Rules:
 *  - Text is UTF-8 and ends with a NUL byte.  A string returned by handle belongs to the
 *    add-on and is given back through its free_string; a string returned by the host's call
 *    belongs to the player and is given back through the host's free_string.
 *  - info is the add-on's description as JSON and stays valid until close.
 *  - handle is called from one thread at a time, never the user interface's thread.
 *  - process is for audio (add-ons whose info says "dsp": true): the player calls it with
 *    every block of decoded samples (interleaved 32-bit floats, frames x channels, after the
 *    VST plugins) from its decoding thread, which works about two seconds ahead of what is
 *    heard, possibly while handle runs on another thread.  It changes the samples in place,
 *    must be quick and must not wait for long.  Add-ons that do not process the sound set
 *    it to NULL.
 *  - close is the last call; the player never calls the add-on after it.  The library
 *    stays loaded until the player quits, so threads the add-on started may still end.
 *  - The host's functions may be called from any thread until close.
 *  - Some requests (2.56: the library, Up Next, playlists and so on) wait for the player's
 *    window, for a moment as a rule; they are refused within process.
 *  - The request "pixels" (2.56) hands over a picture by the address of its bytes, as a number:
 *    red, green, blue and opacity of each pixel, width x height x 4 bytes, which the player
 *    copies before the call returns.  All other requests carry text only.
 */
#ifndef UMP_ADDON_H
#define UMP_ADDON_H

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define UMP_ADDON_API_VERSION 1u

#define UMP_LOG_INFO 0
#define UMP_LOG_WARNING 1
#define UMP_LOG_ERROR 2

#if defined(_WIN32)
#define UMP_ADDON_EXPORT __declspec(dllexport)
#else
#define UMP_ADDON_EXPORT __attribute__((visibility("default")))
#endif

typedef struct UmpHost {
    uint32_t api_version;
    void *ctx;
    /* a request to the player ({"call": "now_playing"} ...); the answer is JSON or NULL */
    char *(*call)(void *ctx, const char *request);
    void (*free_string)(void *ctx, char *text);
    /* a line for the player's log */
    void (*log)(void *ctx, int32_t level, const char *message);
} UmpHost;

typedef struct UmpAddon {
    uint32_t api_version; /* UMP_ADDON_API_VERSION */
    void *state;          /* the add-on's own data, passed back on every call */
    const char *info;     /* the add-on's description as JSON */
    /* a message from the player ({"type": "command", ...}); the answer is JSON or NULL */
    char *(*handle)(void *state, const char *message);
    void (*free_string)(void *state, char *text);
    /* audio: frames x channels interleaved floats at rate Hz, changed in place (may be NULL) */
    void (*process)(void *state, float *samples, uint32_t frames, uint32_t channels, uint32_t rate);
    void (*close)(void *state);
} UmpAddon;

/* the one function every add-on exports */
UMP_ADDON_EXPORT const UmpAddon *ump_addon_main(const UmpHost *host);

#ifdef __cplusplus
}
#endif

#endif /* UMP_ADDON_H */
