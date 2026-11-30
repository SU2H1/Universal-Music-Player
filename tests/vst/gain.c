/*
 * Small VST 2.4 effect plugins for the tests of Universal Music Player's VST host
 * (docs/player-spec.md, 2.5 item 11c).
 *
 * Written for this project against the VST 2.4 plugin ABI as hosts and plugins use it
 * (the layout of the plugin structure, the entry point VSTPluginMain, the dispatcher
 * opcodes and processReplacing), without Steinberg's SDK: no SDK header is included or
 * copied, and every name below is our own.  VST is a trademark of Steinberg Media
 * Technologies GmbH.
 *
 * One file builds every test plugin; the define KIND chooses which:
 *   0  "Test Gain": a stereo effect with two parameters (Gain, -24..+12 dB; Polarity) and a
 *      chunk holding both, out = in * gain * polarity;
 *   1  an instrument (synth flag, category synth, no inputs);
 *   2  a mono effect (1 input, 1 output);
 *   3  crashes in its entry point;
 *   4  hangs in its entry point;
 *   5  cannot process replacing (no flag, no function);
 *   6  has no entry point at all (a library, not a plugin);
 *   7  returns a structure without the 'VstP' mark;
 *   8  gives not-a-number samples.
 *
 * Built by the tests with cc/gcc/clang (or cl), e.g.
 *   cc -shared -fPIC -O2 -DKIND=0 -o gain.so gain.c -lm
 */
#include <math.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#ifdef _WIN32
#include <windows.h>
#define EXPORT __declspec(dllexport)
#else
#include <unistd.h>
#define EXPORT __attribute__((visibility("default")))
#endif

#ifndef KIND
#define KIND 0
#endif

typedef struct Plug Plug;
typedef intptr_t (*HostFn)(Plug *, int32_t op, int32_t index, intptr_t value, void *ptr, float opt);
typedef intptr_t (*DispatchFn)(Plug *, int32_t op, int32_t index, intptr_t value, void *ptr, float opt);
typedef void (*ProcessFn)(Plug *, float **in, float **out, int32_t frames);
typedef void (*SetParamFn)(Plug *, int32_t index, float value);
typedef float (*GetParamFn)(Plug *, int32_t index);

/* The plugin structure as the 64-bit ABI lays it out (natural alignment). */
struct Plug {
    int32_t mark;            /* 'VstP' */
    DispatchFn dispatch;
    ProcessFn process_adding; /* the old accumulating process (unused) */
    SetParamFn set_param;
    GetParamFn get_param;
    int32_t programs;
    int32_t params;
    int32_t inputs;
    int32_t outputs;
    int32_t flags;
    intptr_t host_a;         /* reserved for the host */
    intptr_t host_b;
    int32_t delay;
    int32_t old_a;
    int32_t old_b;
    float old_ratio;
    void *object;
    void *user;
    int32_t unique_id;
    int32_t version;
    ProcessFn process;       /* processReplacing */
    void *process_double;
    char future[56];
};

#define MARK 0x56737450      /* 'VstP' */
#define F_EDITOR (1 << 0)
#define F_REPLACING (1 << 4)
#define F_CHUNKS (1 << 5)
#define F_SYNTH (1 << 8)

/* host opcodes */
#define H_VERSION 1
#define H_SAMPLE_RATE 16
#define H_BLOCK_SIZE 17
#define H_PROCESS_LEVEL 23
#define H_VENDOR 32
#define H_PRODUCT 33
#define H_VENDOR_VERSION 34
#define H_LANGUAGE 38

/* plugin opcodes */
#define P_OPEN 0
#define P_CLOSE 1
#define P_PROGRAM_NAME 5
#define P_PARAM_LABEL 6
#define P_PARAM_DISPLAY 7
#define P_PARAM_NAME 8
#define P_SAMPLE_RATE 10
#define P_BLOCK_SIZE 11
#define P_MAINS 12
#define P_GET_CHUNK 23
#define P_SET_CHUNK 24
#define P_CATEGORY 35
#define P_EFFECT_NAME 45
#define P_VENDOR 47
#define P_PRODUCT 48
#define P_VENDOR_VERSION 49
#define P_VST_VERSION 58

typedef struct {
    Plug plug;
    HostFn host;
    float gain_param;      /* 0..1 */
    float polarity_param;  /* 0..1 */
    float gain;            /* the factor */
    double rate;
    intptr_t block;
    int mains;
    intptr_t level_in_process;
    unsigned char chunk[12];
    char host_info[512];
} State;

static double gain_db(float v) { return -24.0 + 36.0 * (double)v; }

static void update(State *s) {
    float g = (float)pow(10.0, gain_db(s->gain_param) / 20.0);
    s->gain = s->polarity_param >= 0.5f ? -g : g;
}

static void copy_text(void *ptr, const char *text, size_t room) {
    if (ptr) {
        strncpy((char *)ptr, text, room - 1);
        ((char *)ptr)[room - 1] = 0;
    }
}

static intptr_t dispatch(Plug *p, int32_t op, int32_t index, intptr_t value, void *ptr, float opt) {
    State *s = (State *)p;
    char text[64];
    (void)opt;
    switch (op) {
    case P_OPEN:
        return 0;
    case P_CLOSE:
        free(s);
        return 0;
    case P_PROGRAM_NAME: { /* the tests read what the host answered */
        char vendor[80] = {0}, product[80] = {0};
        intptr_t version = s->host(p, H_VERSION, 0, 0, 0, 0);
        intptr_t rate = s->host(p, H_SAMPLE_RATE, 0, 0, 0, 0);
        intptr_t block = s->host(p, H_BLOCK_SIZE, 0, 0, 0, 0);
        intptr_t level = s->host(p, H_PROCESS_LEVEL, 0, 0, 0, 0);
        intptr_t vv = s->host(p, H_VENDOR_VERSION, 0, 0, 0, 0);
        intptr_t lang = s->host(p, H_LANGUAGE, 0, 0, 0, 0);
        s->host(p, H_VENDOR, 0, 0, vendor, 0);
        s->host(p, H_PRODUCT, 0, 0, product, 0);
        snprintf(s->host_info, sizeof s->host_info,
                 "version=%ld rate=%ld block=%ld level=%ld process_level=%ld vendor=%s product=%s "
                 "vendor_version=%ld language=%ld set_rate=%.0f set_block=%ld mains=%d",
                 (long)version, (long)rate, (long)block, (long)level, (long)s->level_in_process, vendor,
                 product, (long)vv, (long)lang, s->rate, (long)s->block, s->mains);
        copy_text(ptr, s->host_info, sizeof s->host_info);
        return 0;
    }
    case P_PARAM_LABEL:
        copy_text(ptr, index == 0 ? "dB" : "", 24);
        return 0;
    case P_PARAM_DISPLAY:
        if (index == 0)
            snprintf(text, sizeof text, "%.1f", gain_db(s->gain_param));
        else
            snprintf(text, sizeof text, "%s", s->polarity_param >= 0.5f ? "Inverted" : "Normal");
        copy_text(ptr, text, 24);
        return 0;
    case P_PARAM_NAME:
        copy_text(ptr, index == 0 ? "Gain" : "Polarity", 24);
        return 0;
    case P_SAMPLE_RATE:
        s->rate = opt;
        return 0;
    case P_BLOCK_SIZE:
        s->block = value;
        return 0;
    case P_MAINS:
        s->mains = (int)value;
        return 0;
    case P_GET_CHUNK:
        memcpy(s->chunk, "GNC1", 4);
        memcpy(s->chunk + 4, &s->gain_param, 4);
        memcpy(s->chunk + 8, &s->polarity_param, 4);
        *(void **)ptr = s->chunk;
        return (intptr_t)sizeof s->chunk;
    case P_SET_CHUNK:
        if (value == 12 && ptr && memcmp(ptr, "GNC1", 4) == 0) {
            memcpy(&s->gain_param, (char *)ptr + 4, 4);
            memcpy(&s->polarity_param, (char *)ptr + 8, 4);
            update(s);
            return 1;
        }
        return 0;
    case P_CATEGORY:
        return KIND == 1 ? 2 : 1;
    case P_EFFECT_NAME:
        copy_text(ptr, KIND == 1 ? "Test Synth" : KIND == 2 ? "Test Mono" : "Test Gain", 32);
        return 1;
    case P_VENDOR:
        copy_text(ptr, "Universal Music Player tests", 64);
        return 1;
    case P_PRODUCT:
        copy_text(ptr, "Test Gain", 64);
        return 1;
    case P_VENDOR_VERSION:
        return 1000;
    case P_VST_VERSION:
        return 2400;
    }
    return 0;
}

static void set_param(Plug *p, int32_t index, float value) {
    State *s = (State *)p;
    if (index == 0)
        s->gain_param = value;
    else if (index == 1)
        s->polarity_param = value;
    update(s);
}

static float get_param(Plug *p, int32_t index) {
    State *s = (State *)p;
    return index == 0 ? s->gain_param : index == 1 ? s->polarity_param : 0.0f;
}

static void process(Plug *p, float **in, float **out, int32_t frames) {
    State *s = (State *)p;
    int c;
    int32_t i;
    s->level_in_process = s->host(p, H_PROCESS_LEVEL, 0, 0, 0, 0);
    for (c = 0; c < p->outputs; c++)
        for (i = 0; i < frames; i++)
            out[c][i] = KIND == 8 ? NAN : in[c < p->inputs ? c : 0][i] * s->gain;
}

static Plug *make(HostFn host) {
    State *s = (State *)calloc(1, sizeof(State));
    if (host(0, H_VERSION, 0, 0, 0, 0) < 2400)
        return 0;
    s->host = host;
    s->plug.mark = KIND == 7 ? 0 : MARK;
    s->plug.dispatch = dispatch;
    s->plug.set_param = set_param;
    s->plug.get_param = get_param;
    s->plug.programs = 1;
    s->plug.params = KIND == 0 || KIND == 8 ? 2 : 1;
    s->plug.inputs = KIND == 1 ? 0 : KIND == 2 ? 1 : 2;
    s->plug.outputs = KIND == 2 ? 1 : 2;
    s->plug.flags = KIND == 5 ? 0 : F_REPLACING;
    if (KIND == 0)
        s->plug.flags |= F_CHUNKS;
    if (KIND == 1)
        s->plug.flags |= F_SYNTH;
    s->plug.object = s;
    s->plug.unique_id = 0x556D7047; /* 'UmpG' */
    s->plug.version = 1000;
    s->plug.process = KIND == 5 ? 0 : process;
    s->gain_param = 2.0f / 3.0f; /* 0 dB */
    s->polarity_param = 0.0f;
    s->rate = 44100.0;
    update(s);
    return &s->plug;
}

#if KIND != 6
EXPORT Plug *VSTPluginMain(HostFn host) {
#if KIND == 3
    volatile int *nowhere = 0;
    *nowhere = 1;
#elif KIND == 4
    for (;;) {
#ifdef _WIN32
        Sleep(1000);
#else
        sleep(1);
#endif
    }
#endif
    return make(host);
}
#else
EXPORT void *not_a_plugin(void) { return (void *)make; }
#endif
