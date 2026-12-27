/*
 * Small add-ons for the tests of Universal Music Player's add-ons (2.7, issue #13 item 6),
 * written in C against rust/crates/addon-api/include/ump_addon.h.
 *
 * One file builds every test add-on; the define KIND chooses which:
 *   0  "Test Echo" (id "test.echo"): two commands and three settings.
 *        "count"   answers {"notice": "<n> songs: <titles joined by ", ">"} for the songs given;
 *        "copy"    answers {"clipboard": "<prefix><title>" per song, one per line};
 *        "status"  asks the player now_playing and settings, and answers
 *                  {"notice": "<state> <title>, prefix <prefix>, plays <n>"};
 *        "next"    asks the player to play the next song ({"call": "next"}) and answers nothing;
 *      it counts the "playback" messages whose state is "playing", logs each one, and on a
 *      "settings" message keeps the new prefix.  Its process() does nothing.
 *   1  crashes in its entry point;
 *   2  hangs in its entry point;
 *   3  has no entry point at all (a library, not an add-on);
 *   4  gives a structure of API version 99;
 *   5  gives a description that is not valid (no id);
 *   6  gives NULL (refuses to start);
 *   7  "Test Gain" (id "test.gain", "dsp": true, 2.7 second batch): its process() multiplies
 *      every sample by its setting "level" (0 to 1, 0.5 at first), read from the "start"
 *      and "settings" messages, and counts its calls; its command "calls" answers
 *      {"notice": "<n> calls, <channels> channels at <rate> Hz"};
 *   8  "Test Scene" (id "test.scene", "scene": true, 2026-12-22): answers the "album" message
 *      with a small scene that writes the album's title and starts the album after 0.2 seconds;
 *      for an album titled "Broken" with a scene that is not valid.
 *   9  "Test Decks" (id "test.decks", "window": true, 2.42): its window shows the song playing
 *      with a waveform ("out"), the song chosen ("next"), a number ("fade"), what happened last,
 *      and the buttons Go (asks for the transition), Drop (cancels it) and Shut (closes it).
 *  10  "Test Stage" (id "test.stage", "stage": true, "dsp": true, 2.44): its command "open"
 *      opens its stage and plays the songs given; the stage holds the music at a song's end and
 *      shows what it was told last, a line of lyrics, a choice ("mic"), a file ("back"), a number
 *      ("level") and the buttons Again (plays the song from its 5th second) and Leave (closes it);
 *      its process(), which runs only while the stage is open, multiplies by 0.25 and keeps the
 *      song and second it was given; "level" is saved as its setting. Its button Whole (2.47)
 *      makes the stage the whole screen: a field ("words"), the songs that match it in a part
 *      that scrolls (a button "pick" on the first), a slider ("seek") and the buttons "full",
 *      "bar" (the first picture again) and "leave".
 *  11  "Test Idle" (id "test.idle", "stage": true, 2.52): asks to be told when nobody has used
 *      the player for a second (its command "never" ends that) and opens its stage then: a
 *      picture without a bar, wanted anew only every 20 seconds, that keeps the display on and
 *      hides the pointer, and says how it came, how many pictures were asked for and whether the
 *      window is full screen; its command "open" opens it by hand.
 *  12  "Test Relay" (id "test.relay", with everything of 2.56): does what the tests tell it with
 *      messages of their own. "relay" passes the request in "relay" on to the player and answers
 *      {"said": <the player's answer>}; "say" answers with what "say" holds; "paint" hands over a
 *      picture "dot" of 2 x 2 pixels, red or ("blue": true) blue; "heard" answers {"heard": [...]}
 *      with the messages of the player since it was asked last, all but these four.
 *  13  "Test Remote" (id "test.remote", "stage": true, "remote": true, 2.60): its remote on a paired
 *      device says which device it is on, what plays there, what the device did last and how far
 *      its list was moved; it has a field ("words"), the first song that matches it in a part that
 *      scrolls ("found", with the button "pick", which plays it), a slider ("level"), a cover, a
 *      picture's file (which no device may get) and the buttons "open" (opens the stage on the
 *      computer), "shut" (closes it) and "tell" (a notice on the device).  Its stage, and its
 *      command "did", say what a device did last.
 *  14  "Test Pocket" (id "test.pocket", "stage": true, "phone": true, Android 1.17): its command
 *      "sing" opens its stage and plays the song given. The stage says how large it is, the
 *      lyrics the player gives for the song and whether the microphone may be heard (asked for
 *      once), draws a colour far beyond its edges, and has the buttons "sheet" (opens a sheet,
 *      which the back gesture closes with "away" and which keeps the display on), "allow" (asks
 *      for the microphone again) and "leave".
 *
 * Built by the tests with cc/gcc/clang (or cl), e.g.
 *   cc -shared -fPIC -O2 -DKIND=0 -I rust/crates/addon-api/include -o good.so test_addon.c
 */
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "ump_addon.h"

#ifdef _WIN32
#include <windows.h>
#define SLEEP_FOREVER() for (;;) Sleep(1000)
#else
#include <unistd.h>
#define SLEEP_FOREVER() for (;;) sleep(1)
#endif

#ifndef KIND
#define KIND 0
#endif

#if KIND != 3

static const UmpHost *host;
static int plays;
static char prefix[256] = "> ";

#if KIND == 7
static const char *INFO =
    "{\"id\": \"test.gain\", \"name\": \"Test Gain\", \"version\": \"1.0\", \"dsp\": true,"
    " \"description\": \"Changes the volume, for the tests.\","
    " \"commands\": [{\"id\": \"calls\", \"title\": \"Count the calls\"}],"
    " \"settings\": [{\"key\": \"level\", \"label\": \"Level\", \"kind\": \"number\", \"default\": 0.5, \"min\": 0, \"max\": 1}]}";
#elif KIND == 9
static const char *INFO =
    "{\"id\": \"test.decks\", \"name\": \"Test Decks\", \"version\": \"1.0\", \"window\": true,"
    " \"description\": \"Has a window, for the tests.\","
    " \"commands\": [{\"id\": \"open\", \"title\": \"Open the decks\"}]}";
#elif KIND == 11
static const char *INFO =
    "{\"id\": \"test.idle\", \"name\": \"Test Idle\", \"version\": \"1.0\", \"stage\": true, \"icon\": \"flame\","
    " \"commands\": [{\"id\": \"open\", \"title\": \"Open by hand\"}, {\"id\": \"never\", \"title\": \"Stay away\"}]}";
#elif KIND == 10
static const char *INFO =
    "{\"id\": \"test.stage\", \"name\": \"Test Stage\", \"version\": \"1.0\", \"stage\": true, \"dsp\": true,"
    " \"commands\": [{\"id\": \"open\", \"title\": \"Open the stage\"}, {\"id\": \"heard\", \"title\": \"Tell the sound\"}],"
    " \"settings\": [{\"key\": \"level\", \"label\": \"Level\", \"kind\": \"number\", \"default\": 1, \"min\": 0, \"max\": 10}]}";
#elif KIND == 12
static const char *INFO =
    "{\"id\": \"test.relay\", \"name\": \"Test Relay\", \"version\": \"1.0\", \"window\": true, \"stage\": true, \"page\": true,"
    " \"side\": true, \"follows\": [\"library\", \"queue\", \"likes\", \"playlists\", \"player\", \"theme\", \"page\", \"seek\"],"
    " \"commands\": [{\"id\": \"look\", \"title\": \"Look at it\", \"for\": [\"albums\", \"playlists\", \"moods\", \"artists\"]},"
    " {\"id\": \"keyed\", \"title\": \"With a key\", \"key\": \"k\"},"
    " {\"id\": \"whole\", \"title\": \"Ask the player\", \"for\": \"player\"}],"
    " \"settings\": [{\"key\": \"about\", \"label\": \"A note of the add-on.\", \"kind\": \"note\"},"
    " {\"key\": \"try\", \"label\": \"Try it\", \"kind\": \"button\"},"
    " {\"key\": \"tint\", \"label\": \"Tint\", \"kind\": \"colour\", \"default\": \"#102030\"},"
    " {\"key\": \"password\", \"label\": \"Password\", \"kind\": \"secret\"},"
    " {\"key\": \"music\", \"label\": \"Music\", \"kind\": \"file\"},"
    " {\"key\": \"where\", \"label\": \"Where\", \"kind\": \"folder\"}]}";
#elif KIND == 13
static const char *INFO =
    "{\"id\": \"test.remote\", \"name\": \"Test Remote\", \"version\": \"1.0\", \"stage\": true, \"remote\": true, \"icon\": \"microphone\","
    " \"commands\": [{\"id\": \"open\", \"title\": \"Open the screen\"}, {\"id\": \"did\", \"title\": \"What was done\"}]}";
#elif KIND == 14
static const char *INFO =
    "{\"id\": \"test.pocket\", \"name\": \"Test Pocket\", \"version\": \"1.0\", \"stage\": true, \"phone\": true, \"remote\": true, \"icon\": \"microphone\","
    " \"commands\": [{\"id\": \"sing\", \"title\": \"Sing this\"}]}";
#elif KIND == 8
static const char *INFO = "{\"id\": \"test.scene\", \"name\": \"Test Scene\", \"version\": \"1.0\", \"scene\": true}";
#else
static const char *INFO =
    "{\"id\": \"test.echo\", \"name\": \"Test Echo\", \"version\": \"1.2\", \"author\": \"The tests\","
    " \"description\": \"Answers the player's messages, for the tests.\","
    " \"homepage\": \"https://example.invalid/echo\","
    " \"commands\": [{\"id\": \"count\", \"title\": \"Count the songs\"}, {\"id\": \"copy\", \"title\": \"Copy with prefix\"},"
    " {\"id\": \"status\", \"title\": \"Tell the status\"}, {\"id\": \"next\", \"title\": \"Play the next song\"}],"
    " \"settings\": [{\"key\": \"prefix\", \"label\": \"Prefix\", \"kind\": \"text\", \"default\": \"> \"},"
    " {\"key\": \"loud\", \"label\": \"Loud\", \"kind\": \"toggle\", \"default\": false},"
    " {\"key\": \"level\", \"label\": \"Level\", \"kind\": \"number\", \"default\": 3, \"min\": 0, \"max\": 10}]}";
#endif

/* KIND 7: the gain, the calls of process() and the last channels and rate */
static volatile float level = 0.5f;
static volatile long calls;
static volatile unsigned last_channels, last_rate;

/* The number after "key": in a JSON text (0 when there is none). */
static int number_after(const char *json, const char *key, double *out) {
    char pattern[64];
    snprintf(pattern, sizeof pattern, "\"%s\":", key);
    const char *at = strstr(json, pattern);
    if (!at) return 0;
    at += strlen(pattern);
    while (*at == ' ') at++;
    char *end;
    double v = strtod(at, &end);
    if (end == at) return 0;
    *out = v;
    return 1;
}

/* The text after "key": "…" in a JSON text (no escapes but \" and \\), into out. */
static int text_after(const char *json, const char *key, char *out, size_t size) {
    char pattern[64];
    snprintf(pattern, sizeof pattern, "\"%s\": \"", key);
    const char *at = strstr(json, pattern);
    if (!at) {
        snprintf(pattern, sizeof pattern, "\"%s\":\"", key);
        at = strstr(json, pattern);
    }
    if (!at) return 0;
    at += strlen(pattern);
    size_t n = 0;
    while (*at && *at != '"' && n + 1 < size) {
        if (*at == '\\' && at[1]) at++;
        out[n++] = *at++;
    }
    out[n] = 0;
    return 1;
}

/* Every "title" value of a JSON text, one after the other. */
static const char *next_title(const char *json, char *out, size_t size) {
    const char *at = strstr(json, "\"title\":");
    if (!at) return NULL;
    if (!text_after(at, "title", out, size)) return NULL;
    return at + 8;
}

static char *copy_text(const char *s) {
    size_t n = strlen(s);
    char *t = (char *)malloc(n + 1);
    memcpy(t, s, n + 1);
    return t;
}

/* KIND 9: the song playing and the one chosen (paths as JSON text), the seconds, what happened */
static char playing_path[4096], next_path[4096], happened[600] = "nothing yet";
static double out_at = 2.0, fade = 1.0;

/* A path as JSON text (Windows paths have backslashes). */
static void path_of(const char *json, char *out, size_t size) {
    char raw[4096] = "";
    size_t n = 0;
    text_after(json, "path", raw, sizeof raw);
    for (const char *c = raw; *c && n + 2 < size; c++) {
        if (*c == '\\' || *c == '"') out[n++] = '\\';
        out[n++] = *c;
    }
    out[n] = 0;
}

static void ask(const char *request, char *answer, size_t size) {
    char *said = host && host->call ? host->call(host->ctx, request) : NULL;
    if (answer) snprintf(answer, size, "%s", said ? said : "");
    if (said) host->free_string(host->ctx, said);
}

static char *decks(const char *type, const char *message) {
    static char out[20000], now[9000];
    char key[64] = "";
    if (strcmp(type, "playback") == 0) return NULL;
    text_after(message, "key", key, sizeof key);
    if (strcmp(type, "input") == 0) {
        snprintf(happened, sizeof happened, "changed %s", key);
        if (strcmp(key, "next") == 0) path_of(message, next_path, sizeof next_path);
        if (strcmp(key, "out") == 0) number_after(message, "value", &out_at);
        if (strcmp(key, "fade") == 0) number_after(message, "value", &fade);
        if (strcmp(key, "shut") == 0) return copy_text("{\"window\": false}");
        if (strcmp(key, "drop") == 0) ask("{\"call\": \"cancel_transition\"}", NULL, 0);
        if (strcmp(key, "go") == 0) {
            snprintf(out, sizeof out,
                     "{\"call\": \"transition\", \"path\": \"%s\", \"at\": %.2f, \"from\": 3, \"fade\": %.2f, \"leaving\": \"%s\"}",
                     next_path, out_at, fade, playing_path);
            ask(out, NULL, 0);
        }
    } else if (strcmp(type, "transition") == 0) {
        char st[32] = "", why[400] = "";
        text_after(message, "state", st, sizeof st);
        text_after(message, "error", why, sizeof why);
        snprintf(happened, sizeof happened, "it is %s %s", st, why);
    } else {
        char event[32] = "";
        text_after(message, "event", event, sizeof event);
        if (strcmp(event, "closed") == 0) return NULL;
        ask("{\"call\": \"now_playing\"}", now, sizeof now);
        path_of(now, playing_path, sizeof playing_path);
    }
    snprintf(out, sizeof out,
             "{\"window\": {\"title\": \"The decks\", \"controls\": ["
             "{\"kind\": \"song\", \"key\": \"now\", \"song\": \"%s\", \"empty\": \"Silence\"},"
             "{\"kind\": \"waveform\", \"key\": \"out\", \"song\": \"%s\", \"label\": \"Out\", \"value\": %.2f, \"length\": %.2f},"
             "{\"kind\": \"hologram\", \"key\": \"from a newer player\"},"
             "{\"kind\": \"song\", \"key\": \"next\", \"song\": \"%s\", \"empty\": \"No song\", \"choose\": \"Pick\"},"
             "{\"kind\": \"number\", \"key\": \"fade\", \"label\": \"Fade\", \"value\": %.2f, \"min\": 0, \"max\": 10, \"unit\": \"s\"},"
             "{\"kind\": \"text\", \"text\": \"%s\"},"
             "{\"kind\": \"buttons\", \"buttons\": [{\"key\": \"go\", \"title\": \"Go\"}, {\"key\": \"drop\", \"title\": \"Drop\"},"
             " {\"key\": \"shut\", \"title\": \"Shut\"}]}]}}",
             playing_path, playing_path, out_at, fade, next_path, fade, happened);
    return copy_text(out);
}

/* KIND 10: the song on the stage, what the user did last, the sound's song and second */
static char on_stage[4096], mic[64] = "Left", heard_path[4096];
static double heard_at = -1, stage_level = 1;
static int stage_open;

static void sound_on(int on) {
    if (stage_open == on) return;
    stage_open = on;
    ask(on ? "{\"call\": \"sound_active\", \"active\": true}" : "{\"call\": \"sound_active\", \"active\": false}", NULL, 0);
}

static int choosing = 0;

/* 2.47: the stage as the whole screen; the words typed, and the second the slider is at */
static int whole = 0, full = 0;
static char words[256] = "";
static double seek_at = 0;

static char *whole_stage(const char *message) {
    static char out[20000];
    char first[4096] = "", title[256] = "none", state[32] = "";
    double total = 0, scrolled = 0, duration = 1, position = 0;
    const char *songs = strstr(message, "\"songs\":"), *scroll = strstr(message, "\"scroll\":");
    text_after(message, "state", state, sizeof state);
    number_after(message, "duration", &duration);
    number_after(message, "position", &position);
    full = strstr(message, "\"full_screen\":true") != NULL;
    if (scroll) number_after(scroll, "found", &scrolled);
    if (songs) {
        number_after(songs, "total", &total);
        if (total > 0) {
            path_of(songs, first, sizeof first);
            text_after(songs, "title", title, sizeof title);
        }
    }
    snprintf(out, sizeof out,
             "{\"stage\": {\"bar\": false, \"find\": {\"query\": \"%s\", \"from\": 0, \"count\": 1}, \"shapes\": ["
             "{\"kind\": \"text\", \"x\": 20, \"y\": 30, \"w\": 900, \"size\": 20, \"text\": \"whole, %s, %s, %.0f found, moved %.0f%s\"},"
             "{\"kind\": \"field\", \"key\": \"words\", \"x\": 20, \"y\": 60, \"w\": 300, \"h\": 30, \"size\": 16, \"hint\": \"Type here\", \"focus\": true},"
             "{\"kind\": \"scroll\", \"key\": \"found\", \"x\": 20, \"y\": 100, \"w\": 400, \"h\": 200, \"long\": 1000, \"shapes\": ["
             "{\"kind\": \"button\", \"key\": \"pick\", \"x\": 0, \"y\": 100, \"w\": 300, \"h\": 40, \"round\": 6, \"fill\": \"#ffffff30\"},"
             "{\"kind\": \"cover\", \"x\": 4, \"y\": 104, \"w\": 32, \"h\": 32, \"song\": \"%s\"},"
             "{\"kind\": \"text\", \"x\": 50, \"y\": 120, \"w\": 200, \"size\": 14, \"cut\": true, \"text\": \"Take %s\"}]},"
             "{\"kind\": \"slider\", \"key\": \"seek\", \"x\": 100, \"y\": 500, \"w\": 400, \"h\": 6, \"value\": %.4f},"
             "{\"kind\": \"button\", \"key\": \"full\", \"x\": 100, \"y\": 540, \"w\": 80, \"h\": 40, \"tip\": \"Fill the screen\"},"
             "{\"kind\": \"button\", \"key\": \"bar\", \"x\": 200, \"y\": 540, \"w\": 80, \"h\": 40},"
             "{\"kind\": \"button\", \"key\": \"leave\", \"x\": 300, \"y\": 540, \"w\": 80, \"h\": 40},"
             "{\"kind\": \"path\", \"points\": [310, 550, 330, 560, 310, 570], \"fill\": \"#ffffff\"}]}}",
             words, happened, state, total, scrolled, full ? ", full" : "", first, title, position / (duration > 0 ? duration : 1));
    snprintf(on_stage, sizeof on_stage, "%s", first);
    seek_at = duration;
    return copy_text(out);
}

static char *stage(const char *type, const char *message) {
    static char out[20000];
    char key[64] = "", state[32] = "", title[256] = "", video[32] = "";
    if (strcmp(type, "command") == 0) {
        text_after(message, "id", key, sizeof key);
        if (strcmp(key, "heard") == 0) {
            snprintf(out, sizeof out, "{\"notice\": \"%.3f of %s\"}", heard_at, heard_path);
            return copy_text(out);
        }
        path_of(message, on_stage, sizeof on_stage);
        snprintf(out, sizeof out, "{\"stage\": true, \"play\": [\"%s\"]}", on_stage);
        return copy_text(out);
    }
    if (strcmp(type, "input") == 0) {
        text_after(message, "key", key, sizeof key);
        snprintf(happened, sizeof happened, "changed %s", key);
        if (strcmp(key, "mic") == 0) text_after(message, "value", mic, sizeof mic);
        if (strcmp(key, "level") == 0 && number_after(message, "value", &stage_level)) {
            snprintf(out, sizeof out, "{\"call\": \"save_settings\", \"settings\": {\"level\": %.2f}}", stage_level);
            ask(out, NULL, 0);
        }
        if (strcmp(key, "again") == 0) {
            snprintf(out, sizeof out, "{\"call\": \"play_song\", \"path\": \"%s\", \"position\": 5}", on_stage);
            ask(out, NULL, 0);
        }
        choosing = strcmp(key, "other") == 0;
        if (strcmp(key, "whole") == 0 || strcmp(key, "bar") == 0) whole = strcmp(key, "whole") == 0;
        if (strcmp(key, "words") == 0) text_after(message, "value", words, sizeof words);
        if (strcmp(key, "full") == 0)
            ask(full ? "{\"call\": \"full_screen\", \"on\": false}" : "{\"call\": \"full_screen\", \"on\": true}", NULL, 0);
        if (strcmp(key, "seek") == 0) {
            double to = 0;
            number_after(message, "value", &to);
            if (strstr(message, "\"moving\":true")) return NULL;
            snprintf(out, sizeof out, "{\"call\": \"seek\", \"position\": %.3f}", to * seek_at);
            ask(out, NULL, 0);
        }
        if (strcmp(key, "pick") == 0) {
            snprintf(out, sizeof out, "{\"call\": \"play_song\", \"path\": \"%s\"}", on_stage);
            ask(out, NULL, 0);
        }
        if (strcmp(key, "song") == 0) {
            path_of(message, on_stage, sizeof on_stage);
            snprintf(out, sizeof out, "{\"call\": \"play_song\", \"path\": \"%s\"}", on_stage);
            ask(out, NULL, 0);
        }
        return strcmp(key, "leave") == 0 ? copy_text("{\"stage\": false}") : NULL;
    }
    if (strcmp(type, "stage") != 0) return NULL;
    text_after(message, "event", key, sizeof key);
    sound_on(strcmp(key, "closed") != 0);
    if (!stage_open) {
        whole = 0;
        words[0] = 0;
        return NULL;
    }
    if (whole) return whole_stage(message);
    text_after(message, "state", state, sizeof state);
    text_after(message, "title", title, sizeof title);
    path_of(message, on_stage, sizeof on_stage);
    /* 2.57: the song's own music video, where it has one */
    text_after(message, "video", video, sizeof video);
    if (strcmp(video, "none") == 0) video[0] = 0;
    if (choosing || !on_stage[0])
        return copy_text("{\"stage\": {\"songs\": {\"key\": \"song\", \"title\": \"Pick one\"}}}");
    snprintf(out, sizeof out,
             "{\"stage\": {\"hold\": true, \"background\": {\"dim\": 0.3}, \"shapes\": ["
             "{\"kind\": \"rect\", \"x\": 20, \"y\": 20, \"w\": 300, \"h\": 60, \"round\": 8, \"fill\": \"#10203080\"},"
             "{\"kind\": \"circle\", \"x\": 40, \"y\": 40, \"r\": 8, \"line\": \"#ffffff\", \"thick\": 2},"
             "{\"kind\": \"path\", \"points\": [0, 0, 50, 50, 90, 20], \"line\": \"#00ffff\", \"thick\": 3},"
             "{\"kind\": \"text\", \"x\": 500, \"y\": 120, \"w\": 900, \"size\": 24, \"align\": \"center\", \"fill\": \"#ffffff\","
             " \"text\": \"%s is %s, %s, mic %s%s%s%s\"},%s"
             "{\"kind\": \"lyric\", \"x\": 980, \"y\": 400, \"w\": 900, \"size\": 50, \"align\": \"right\", \"from\": \"#ffffff\","
             " \"to\": \"#3090ff\", \"edge\": \"#101010\", \"runs\": [{\"text\": \"sing\", \"ruby\": \"voice\", \"fill\": 1},"
             " {\"text\": \" along\", \"fill\": 0.5}]}],"
             "\"controls\": [{\"kind\": \"choice\", \"key\": \"mic\", \"label\": \"Mic\", \"value\": \"%s\", \"choices\": [\"Left\", \"Right\"]},"
             "{\"kind\": \"file\", \"key\": \"back\", \"label\": \"Back\", \"value\": \"\", \"choose\": \"Find\", \"none\": \"The cover\", \"types\": [\"png\"]},"
             "{\"kind\": \"number\", \"key\": \"level\", \"label\": \"Level\", \"value\": %.2f, \"min\": 0, \"max\": 10, \"unit\": \"%%\"},"
             "{\"kind\": \"buttons\", \"buttons\": [{\"key\": \"again\", \"title\": \"Again\"}, {\"key\": \"other\", \"title\": \"Another\"}, {\"key\": \"whole\", \"title\": \"Whole\"}, {\"key\": \"leave\", \"title\": \"Leave\"}]}]}}",
             title, state, happened, mic, strstr(message, "\"ended\":true") ? ", over" : "", video[0] ? ", video " : "", video,
             video[0] ? "{\"kind\": \"video\", \"x\": 300, \"y\": 160, \"w\": 400, \"h\": 225}," : "", mic, stage_level);
    return copy_text(out);
}

/* KIND 11: the pictures asked for since its stage came */
static int pictures;

static char *at_rest(const char *type, const char *message) {
    static char out[1024];
    char id[64] = "";
    if (strcmp(type, "idle") == 0) return copy_text("{\"stage\": true}");
    if (strcmp(type, "command") == 0) {
        text_after(message, "id", id, sizeof id);
        if (strcmp(id, "open") == 0) return copy_text("{\"stage\": true}");
        ask("{\"call\": \"idle_after\", \"seconds\": 0}", NULL, 0);
        return NULL;
    }
    if (strcmp(type, "stage") != 0) return NULL;
    if (strstr(message, "\"closed\"")) {
        pictures = 0;
        return NULL;
    }
    pictures++;
    snprintf(out, sizeof out,
             "{\"stage\": {\"bar\": false, \"every\": 20, \"awake\": true, \"pointer\": false, \"shapes\": ["
             "{\"kind\": \"text\", \"x\": 500, \"y\": 200, \"w\": 900, \"size\": 30, \"align\": \"center\", \"fill\": \"#ffffff\","
             " \"text\": \"At rest, %s, picture %d%s\"}]}}",
             strstr(message, "\"by_idle\":true") ? "by itself" : "by hand", pictures,
             strstr(message, "\"full_screen\":true") ? ", full" : "");
    return copy_text(out);
}

/* KIND 12: the player's messages since they were asked for last, with commas between them */
#define HEARD_SIZE (1 << 20)
static char *said_to_me;

/* The object after "key": in a JSON text, as a text of its own (NULL when there is none). */
static char *object_after(const char *json, const char *key) {
    char pattern[64];
    snprintf(pattern, sizeof pattern, "\"%s\":", key);
    const char *at = strstr(json, pattern);
    if (!at) return NULL;
    at += strlen(pattern);
    while (*at == ' ') at++;
    int deep = 0, in_text = 0;
    const char *end = at;
    for (; *end; end++) {
        if (in_text) {
            if (*end == '\\' && end[1]) end++;
            else if (*end == '"') in_text = 0;
        } else if (*end == '"') in_text = 1;
        else if (*end == '{') deep++;
        else if (*end == '}' && --deep == 0) break;
    }
    if (*at != '{' || !*end) return NULL;
    size_t n = (size_t)(end - at) + 1;
    char *t = (char *)malloc(n + 1);
    memcpy(t, at, n);
    t[n] = 0;
    return t;
}

/* {"key": <json>} */
static char *wrapped(const char *key, const char *json) {
    size_t n = strlen(json) + strlen(key) + 16;
    char *t = (char *)malloc(n);
    snprintf(t, n, "{\"%s\": %s}", key, json);
    return t;
}

static char *relay(const char *type, const char *message) {
    if (!said_to_me) said_to_me = (char *)calloc(1, HEARD_SIZE);
    if (strcmp(type, "say") == 0) return object_after(message, "say");
    if (strcmp(type, "relay") == 0) {
        char *request = object_after(message, "relay");
        char *said = request ? host->call(host->ctx, request) : NULL;
        char *out = wrapped("said", said ? said : "null");
        if (said) host->free_string(host->ctx, said);
        free(request);
        return out;
    }
    if (strcmp(type, "paint") == 0) {
        static unsigned char dot[16];
        int blue = strstr(message, "\"blue\"") != NULL;
        char request[200];
        for (int i = 0; i < 4; i++) {
            dot[i * 4] = blue ? 0 : 255;
            dot[i * 4 + 2] = blue ? 255 : 0;
            dot[i * 4 + 3] = 255;
        }
        snprintf(request, sizeof request, "{\"call\": \"pixels\", \"name\": \"dot\", \"width\": 2, \"height\": 2, \"address\": %lld}",
                 (long long)(intptr_t)dot);
        char *said = host->call(host->ctx, request);
        char *out = wrapped("said", said ? said : "null");
        if (said) host->free_string(host->ctx, said);
        return out;
    }
    if (strcmp(type, "heard") == 0) {
        size_t n = strlen(said_to_me) + 3;
        char *list = (char *)malloc(n);
        snprintf(list, n, "[%s]", said_to_me);
        char *out = wrapped("heard", list);
        free(list);
        said_to_me[0] = 0;
        return out;
    }
    size_t used = strlen(said_to_me), more = strlen(message);
    if (used + more + 2 < HEARD_SIZE) {
        if (used) said_to_me[used++] = ',';
        memcpy(said_to_me + used, message, more + 1);
    }
    return NULL;
}

/* KIND 13: what a device did last on the remote, the words typed there and the song found */
static char did[400] = "nothing", typed[256] = "", found_song[4096] = "";
static double slid = 0.5;

static char *remote(const char *type, const char *message) {
    static char out[20000];
    char id[64] = "", device[256] = "", language[16] = "", state[32] = "", title[256] = "silence", found[256] = "none", told[64] = "";
    double total = 0, moved = 0, at_second = 0;
    const char *does = "";
    if (strcmp(type, "command") == 0) {
        text_after(message, "id", id, sizeof id);
        if (strcmp(id, "open") == 0) return copy_text("{\"stage\": true}");
        snprintf(out, sizeof out, "{\"notice\": \"%s\"}", did);
        return copy_text(out);
    }
    if (strcmp(type, "stage") == 0) {
        if (strstr(message, "\"closed\"")) return NULL;
        snprintf(out, sizeof out,
                 "{\"stage\": {\"bar\": false, \"shapes\": [{\"kind\": \"text\", \"x\": 40, \"y\": 60, \"w\": 900, \"size\": 24, \"text\": \"A device did: %s\"}]}}", did);
        return copy_text(out);
    }
    if (strcmp(type, "remote") != 0) return NULL;
    text_after(message, "name", device, sizeof device);
    text_after(message, "language", language, sizeof language);
    text_after(message, "state", state, sizeof state);
    number_after(message, "position", &at_second);
    if (!strstr(message, "\"song\":null")) text_after(strstr(message, "\"song\":"), "title", title, sizeof title);
    const char *scroll = strstr(message, "\"scroll\":"), *songs = strstr(message, "\"songs\":");
    if (scroll) number_after(scroll, "found", &moved);
    if (songs) number_after(songs, "total", &total);
    if (songs) found_song[0] = 0;
    if (total > 0) {
        path_of(songs, found_song, sizeof found_song);
        text_after(songs, "title", found, sizeof found);
    }
    for (const char *at = strstr(message, "{\"key\":"); at; at = strstr(at + 1, "{\"key\":")) {
        char key[64] = "", value[256] = "";
        const char *end = strchr(at, '}');
        double v = 0;
        text_after(at, "key", key, sizeof key);
        const char *its = strstr(at, "\"value\":");
        if (its && (!end || its < end)) {
            if (its[8] == '"' || its[9] == '"') text_after(at, "value", value, sizeof value);
            else if (number_after(at, "value", &v)) snprintf(value, sizeof value, "%.2f", v);
        }
        snprintf(did, sizeof did, "%s%s%s", key, value[0] ? " " : "", value);
        if (strcmp(key, "words") == 0) snprintf(typed, sizeof typed, "%s", value);
        if (strcmp(key, "level") == 0) slid = v;
        if (strcmp(key, "open") == 0) does = ", \"stage\": true";
        if (strcmp(key, "shut") == 0) does = ", \"stage\": false";
        if (strcmp(key, "tell") == 0) snprintf(told, sizeof told, ", \"notice\": \"Told on the device\"");
        if (strcmp(key, "pick") == 0 && found_song[0]) {
            char request[5000];
            snprintf(request, sizeof request, "{\"call\": \"play_song\", \"path\": \"%s\"}", found_song);
            ask(request, NULL, 0);
        }
    }
    snprintf(out, sizeof out,
             "{\"remote\": {\"background\": \"#101828\", \"every\": 5%s, \"find\": {\"query\": \"%s\", \"from\": 0, \"count\": 1}, \"shapes\": ["
             "{\"kind\": \"text\", \"x\": 16, \"y\": 30, \"w\": 380, \"size\": 16, \"cut\": true, \"text\": \"%s in %s, %s, %s %s\"},"
             "{\"kind\": \"text\", \"x\": 16, \"y\": 56, \"w\": 380, \"size\": 16, \"text\": \"did %s, moved %.0f\"},"
             "{\"kind\": \"text\", \"x\": 16, \"y\": 500, \"size\": 16, \"text\": \"at %.0f\"},"
             "{\"kind\": \"field\", \"key\": \"words\", \"x\": 16, \"y\": 80, \"w\": 380, \"h\": 40, \"size\": 16, \"hint\": \"Type here\"},"
             "{\"kind\": \"scroll\", \"key\": \"found\", \"x\": 16, \"y\": 140, \"w\": 380, \"h\": 200, \"long\": 900, \"shapes\": ["
             "{\"kind\": \"button\", \"key\": \"pick\", \"x\": 0, \"y\": 10, \"w\": 380, \"h\": 56, \"round\": 10, \"fill\": \"#ffffff30\"},"
             "{\"kind\": \"cover\", \"x\": 8, \"y\": 14, \"w\": 48, \"h\": 48, \"round\": 6, \"song\": \"%s\"},"
             "{\"kind\": \"text\", \"x\": 70, \"y\": 38, \"w\": 300, \"size\": 16, \"cut\": true, \"text\": \"Play %s of %.0f\"}]},"
             "{\"kind\": \"slider\", \"key\": \"level\", \"x\": 30, \"y\": 380, \"w\": 340, \"h\": 8, \"value\": %.4f},"
             "{\"kind\": \"image\", \"x\": 0, \"y\": 0, \"w\": 20, \"h\": 20, \"file\": \"/secret/picture.png\"},"
             "{\"kind\": \"button\", \"key\": \"open\", \"x\": 16, \"y\": 420, \"w\": 110, \"h\": 48, \"round\": 24, \"fill\": \"#3b82f6\"},"
             "{\"kind\": \"text\", \"x\": 71, \"y\": 444, \"size\": 16, \"align\": \"center\", \"text\": \"Open\"},"
             "{\"kind\": \"button\", \"key\": \"shut\", \"x\": 140, \"y\": 420, \"w\": 110, \"h\": 48, \"round\": 24, \"fill\": \"#3b82f6\"},"
             "{\"kind\": \"text\", \"x\": 195, \"y\": 444, \"size\": 16, \"align\": \"center\", \"text\": \"Shut\"},"
             "{\"kind\": \"button\", \"key\": \"tell\", \"x\": 264, \"y\": 420, \"w\": 110, \"h\": 48, \"round\": 24, \"fill\": \"#3b82f6\"},"
             "{\"kind\": \"text\", \"x\": 319, \"y\": 444, \"size\": 16, \"align\": \"center\", \"text\": \"Tell\"}]}%s}",
             told, typed, device, language, strstr(message, "\"open\":true") ? "open" : "closed", state, title, did, moved, at_second, found_song, found, total, slid, does);
    return copy_text(out);
}

/* KIND 14: whether the sheet is open, and how often the back gesture closed it */
static int sheet = 0, backs = 0;

static char *pocket(const char *type, const char *message) {
    static char out[20000], request[5000], answer[9000];
    char key[64] = "", lyrics[2000] = "", why[600] = "", more[600] = "";
    double w = 0, h = 0;
    if (strcmp(type, "command") == 0) {
        path_of(message, on_stage, sizeof on_stage);
        snprintf(out, sizeof out, "{\"stage\": true, \"play\": [\"%s\"]}", on_stage);
        return copy_text(out);
    }
    if (strcmp(type, "input") == 0) {
        text_after(message, "key", key, sizeof key);
        if (strcmp(key, "away") == 0) backs++;
        if (strcmp(key, "allow") == 0) ask("{\"call\": \"microphone\", \"ask\": true}", NULL, 0);
        sheet = strcmp(key, "sheet") == 0;
        return strcmp(key, "leave") == 0 ? copy_text("{\"stage\": false}") : NULL;
    }
    if (strcmp(type, "stage") != 0) return NULL;
    if (strstr(message, "\"closed\"")) {
        sheet = 0;
        return NULL;
    }
    number_after(message, "width", &w);
    number_after(message, "height", &h);
    on_stage[0] = 0;
    path_of(message, on_stage, sizeof on_stage);
    if (on_stage[0]) {
        snprintf(request, sizeof request, "{\"call\": \"song_data\", \"path\": \"%s\"}", on_stage);
        ask(request, answer, sizeof answer);
        text_after(answer, "lyrics", lyrics, sizeof lyrics);
        text_after(answer, "lyrics_error", why, sizeof why);
    }
    ask("{\"call\": \"microphone\", \"ask\": \"once\"}", answer, sizeof answer);
    if (sheet)
        snprintf(more, sizeof more, ",{\"kind\": \"text\", \"x\": 20, \"y\": %.0f, \"size\": 16, \"text\": \"The sheet\"}", h - 40);
    snprintf(out, sizeof out,
             "{\"stage\": {\"bar\": false%s, \"shapes\": ["
             "{\"kind\": \"rect\", \"x\": -300, \"y\": -300, \"w\": %.0f, \"h\": %.0f, \"fill\": \"#203040\"},"
             "{\"kind\": \"text\", \"x\": 20, \"y\": 20, \"size\": 16, \"text\": \"%.0f by %.0f, back %d\"},"
             "{\"kind\": \"text\", \"x\": 20, \"y\": 50, \"size\": 16, \"text\": \"words: %s%s\"},"
             "{\"kind\": \"text\", \"x\": 20, \"y\": 80, \"size\": 16, \"text\": \"microphone %s\"},"
             "{\"kind\": \"button\", \"key\": \"sheet\", \"x\": 20, \"y\": 120, \"w\": 100, \"h\": 48},"
             "{\"kind\": \"button\", \"key\": \"allow\", \"x\": 140, \"y\": 120, \"w\": 100, \"h\": 48},"
             "{\"kind\": \"button\", \"key\": \"leave\", \"x\": 260, \"y\": 120, \"w\": 100, \"h\": 48}%s]}}",
             sheet ? ", \"back\": \"away\", \"awake\": true" : "", w + 600, h + 600, w, h, backs, lyrics, why, strstr(answer, "true") ? "allowed" : "refused", more);
    return copy_text(out);
}

static char *handle(void *state, const char *message) {
    (void)state;
    char type[64] = "", id[64] = "", title[256];
    static char out[8192];
    text_after(message, "type", type, sizeof type);
    if (KIND == 12) return relay(type, message);
    if (strcmp(type, "start") == 0 || strcmp(type, "settings") == 0) {
        char p[256];
        double v;
        if (text_after(message, "prefix", p, sizeof p)) strcpy(prefix, p);
        if (KIND == 7 && number_after(message, "level", &v)) level = (float)v;
        if (KIND == 10 && number_after(message, "level", &v)) stage_level = v;
        if (KIND == 10 && strcmp(type, "start") == 0) ask("{\"call\": \"sound_active\", \"active\": false}", NULL, 0);
        if (KIND == 11 && strcmp(type, "start") == 0) ask("{\"call\": \"idle_after\", \"seconds\": 1}", NULL, 0);
        return NULL;
    }
    if (KIND == 9) return decks(type, message);
    if (KIND == 11) return at_rest(type, message);
    if (KIND == 10) return stage(type, message);
    if (KIND == 13) return remote(type, message);
    if (KIND == 14) return pocket(type, message);
    if (strcmp(type, "playback") == 0) {
        char st[32] = "";
        text_after(message, "state", st, sizeof st);
        if (strcmp(st, "playing") == 0) {
            plays++;
            if (host && host->log) host->log(host->ctx, UMP_LOG_INFO, "a song started");
        }
        return NULL;
    }
    if (KIND == 8 && strcmp(type, "album") == 0) {
        text_after(message, "title", title, sizeof title);
        if (strcmp(title, "Broken") == 0) return copy_text("{\"scene\": {\"width\": 10}}");
        snprintf(out, sizeof out,
                 "{\"scene\": {\"width\": 400, \"height\": 200, \"play_at\": 0.2, \"groups\": [{\"x\": 200, \"y\": 100, \"items\": ["
                 "{\"shape\": \"cover\", \"size\": 90}, {\"shape\": \"text\", \"text\": \"Scene of %s\", \"y\": 70}]}]}}",
                 title);
        return copy_text(out);
    }
    if (strcmp(type, "command") != 0) return NULL;
    text_after(message, "id", id, sizeof id);
    if (strcmp(id, "calls") == 0) {
        snprintf(out, sizeof out, "{\"notice\": \"%ld calls, %u channels at %u Hz\"}", (long)calls, last_channels, last_rate);
        return copy_text(out);
    }
    if (strcmp(id, "count") == 0) {
        int n = 0;
        char names[4096] = "";
        const char *at = message;
        while ((at = next_title(at, title, sizeof title)) != NULL) {
            if (n) strncat(names, ", ", sizeof names - strlen(names) - 1);
            strncat(names, title, sizeof names - strlen(names) - 1);
            n++;
        }
        snprintf(out, sizeof out, "{\"notice\": \"%d songs: %s\"}", n, names);
        return copy_text(out);
    }
    if (strcmp(id, "copy") == 0) {
        char lines[4096] = "";
        const char *at = message;
        while ((at = next_title(at, title, sizeof title)) != NULL) {
            if (lines[0]) strncat(lines, "\\n", sizeof lines - strlen(lines) - 1);
            strncat(lines, prefix, sizeof lines - strlen(lines) - 1);
            strncat(lines, title, sizeof lines - strlen(lines) - 1);
        }
        snprintf(out, sizeof out, "{\"clipboard\": \"%s\"}", lines);
        return copy_text(out);
    }
    if (strcmp(id, "status") == 0) {
        char st[32] = "?", now_title[256] = "", p[256] = "";
        if (host && host->call) {
            char *now = host->call(host->ctx, "{\"call\": \"now_playing\"}");
            if (now) {
                text_after(now, "state", st, sizeof st);
                text_after(now, "title", now_title, sizeof now_title);
                host->free_string(host->ctx, now);
            }
            char *set = host->call(host->ctx, "{\"call\": \"settings\"}");
            if (set) {
                text_after(set, "prefix", p, sizeof p);
                host->free_string(host->ctx, set);
            }
        }
        snprintf(out, sizeof out, "{\"notice\": \"%s %s, prefix %s, plays %d\"}", st, now_title, p, plays);
        return copy_text(out);
    }
    if (strcmp(id, "next") == 0) {
        if (host && host->call) {
            char *ok = host->call(host->ctx, "{\"call\": \"next\"}");
            if (ok) host->free_string(host->ctx, ok);
        }
        return NULL;
    }
    return NULL;
}

static void free_string(void *state, char *text) {
    (void)state;
    free(text);
}

static void process(void *state, float *samples, uint32_t frames, uint32_t channels, uint32_t rate) {
    (void)state;
    if (KIND == 10) {
        static char at[9000];
        ask("{\"call\": \"sound_position\"}", at, sizeof at);
        path_of(at, heard_path, sizeof heard_path);
        number_after(at, "position", &heard_at);
        for (uint32_t i = 0; i < frames * channels; i++) samples[i] *= 0.25f;
    }
    if (KIND != 7) return;
    calls++;
    last_channels = channels;
    last_rate = rate;
    for (uint32_t i = 0; i < frames * channels; i++) samples[i] *= level;
}

static void close_addon(void *state) { (void)state; }

static UmpAddon addon;

UMP_ADDON_EXPORT const UmpAddon *ump_addon_main(const UmpHost *h) {
#if KIND == 1
    volatile int *nowhere = NULL;
    *nowhere = 1;
#elif KIND == 2
    SLEEP_FOREVER();
#elif KIND == 6
    return NULL;
#endif
    host = h;
    addon.api_version = KIND == 4 ? 99u : UMP_ADDON_API_VERSION;
    addon.state = NULL;
    addon.info = KIND == 5 ? "{\"name\": \"No id\"}" : INFO;
    addon.handle = handle;
    addon.free_string = free_string;
    addon.process = process;
    addon.close = close_addon;
    return &addon;
}

#else

/* KIND 3: a library without the entry point */
#ifdef _WIN32
__declspec(dllexport)
#else
__attribute__((visibility("default")))
#endif
int not_an_addon(void) { return 3; }

#endif
