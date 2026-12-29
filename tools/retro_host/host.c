/* harbour-retro-host: runs one libretro core (an emulator) as the guest of a Harbour window.
 *
 *   harbour-retro-host core.so game
 *
 * Speaks the same protocol as the other guests:
 *   out (stdout): `H` once a second, `F width height` + RGBA when the picture changed, `E message`
 *   in (stdin):   `k sym scancode down mod`
 * Keys: arrows or WASD, X / L = A, Z / K = B, Return = Start, Space = Select.
 * Battery saves go to ~/.local/share/harbour/saves/<game>.srm.
 *
 * Build: cc -O2 -Wall host.c -o harbour-retro-host -ldl -lSDL2
 * The few declarations below are the parts of the libretro API (libretro.h, MIT) used here.
 */
#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <time.h>
#include <unistd.h>
#include <SDL2/SDL.h>

struct game_info { const char *path; const void *data; size_t size; const char *meta; };
struct system_info { const char *name, *version, *extensions; bool need_fullpath, block_extract; };
struct av_info {
    struct { unsigned base_width, base_height, max_width, max_height; float aspect; } geometry;
    struct { double fps, sample_rate; } timing;
};

enum { ENV_CAN_DUPE = 3, ENV_SYSTEM_DIR = 9, ENV_PIXEL_FORMAT = 10, ENV_SAVE_DIR = 31 };
enum { JOY_B, JOY_Y, JOY_SELECT, JOY_START, JOY_UP, JOY_DOWN, JOY_LEFT, JOY_RIGHT, JOY_A, JOY_COUNT };
enum { MAX_SIDE = 1024 };

static int out = 1, format;
static bool held[512];
static char save_dir[1024];
static SDL_AudioDeviceID audio;
static int audio_rate;
static uint8_t picture[MAX_SIDE * MAX_SIDE * 4], sent[MAX_SIDE * MAX_SIDE * 4];
static unsigned width, height, sent_width, sent_height;

static uint64_t now(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return (uint64_t)t.tv_sec * 1000000000u + t.tv_nsec;
}

/* The cartridge's battery-backed memory, kept in a file. */
static uint8_t *ram, *kept;
static size_t ram_size;
static char srm[1400];

static void save(void) {
    if (!ram || !kept || !memcmp(ram, kept, ram_size)) return;
    char temp[1500];
    snprintf(temp, sizeof temp, "%s.new", srm);
    FILE *f = fopen(temp, "wb");
    if (f) {
        bool ok = fwrite(ram, 1, ram_size, f) == ram_size;
        if (fclose(f) == 0 && ok && rename(temp, srm) == 0) memcpy(kept, ram, ram_size);
    }
}

static void say(const void *data, size_t len) {
    const uint8_t *p = data;
    while (len) {
        ssize_t n = write(out, p, len);
        if (n < 0 && errno == EINTR) continue;
        if (n <= 0) { /* Harbour went away */
            save();
            exit(0);
        }
        p += n, len -= n;
    }
}

static void fail(const char *what) {
    char line[256];
    say(line, snprintf(line, sizeof line, "E %s\n", what));
    exit(1);
}

static bool environment(unsigned cmd, void *data) {
    switch (cmd) {
    case ENV_CAN_DUPE: *(bool *)data = true; return true;
    case ENV_PIXEL_FORMAT: format = *(const int *)data; return format >= 0 && format <= 2;
    case ENV_SYSTEM_DIR:
    case ENV_SAVE_DIR: *(const char **)data = save_dir; return true;
    default: return false;
    }
}

static void video(const void *data, unsigned w, unsigned h, size_t pitch) {
    if (!data || !w || !h || w > MAX_SIDE || h > MAX_SIDE) return;
    width = w, height = h;
    for (unsigned y = 0; y < h; y++) {
        const uint8_t *row = (const uint8_t *)data + y * pitch;
        uint8_t *to = picture + (size_t)y * w * 4;
        for (unsigned x = 0; x < w; x++, to += 4) {
            if (format == 1) { /* XRGB8888 */
                uint32_t p;
                memcpy(&p, row + x * 4, 4);
                to[0] = p >> 16, to[1] = p >> 8, to[2] = p;
            } else {
                uint16_t p;
                memcpy(&p, row + x * 2, 2);
                unsigned r = format == 2 ? p >> 11 : (p >> 10) & 31;
                unsigned g = format == 2 ? (p >> 5) & 63 : (p >> 5) & 31;
                to[0] = r << 3 | r >> 2;
                to[1] = format == 2 ? g << 2 | g >> 4 : g << 3 | g >> 2;
                to[2] = (p & 31) << 3 | (p & 31) >> 2;
            }
            to[3] = 255;
        }
    }
}

static size_t audio_batch(const int16_t *frames, size_t count) {
    /* Never let more than a fifth of a second wait: late sound is worse than a gap. */
    if (audio && SDL_GetQueuedAudioSize(audio) < (Uint32)(audio_rate / 5 * 4)) SDL_QueueAudio(audio, frames, count * 4);
    return count;
}

static void audio_sample(int16_t left, int16_t right) {
    int16_t pair[2] = {left, right};
    audio_batch(pair, 1);
}

static void input_poll(void) {}

static int16_t input_state(unsigned port, unsigned device, unsigned index, unsigned id) {
    (void)index;
    if (port || (device & 0xff) != 1 || id >= JOY_COUNT) return 0;
    /* SDL scancodes for each button, two ways in. */
    static const int keys[JOY_COUNT][2] = {
        [JOY_B] = {29, 14}, [JOY_SELECT] = {44, 229}, [JOY_START] = {40, 88},
        [JOY_UP] = {82, 26}, [JOY_DOWN] = {81, 22}, [JOY_LEFT] = {80, 4}, [JOY_RIGHT] = {79, 7},
        [JOY_A] = {27, 15},
    };
    return (keys[id][0] && held[keys[id][0]]) || (keys[id][1] && held[keys[id][1]]);
}

static void take_input(void) {
    static char line[128];
    static size_t used;
    for (;;) {
        char c[256];
        ssize_t n = read(0, c, sizeof c);
        if (n == 0) { held[0] = true; return; } /* closed: leave the loop and save */
        if (n < 0) return;
        for (ssize_t i = 0; i < n; i++) {
            if (c[i] != '\n') {
                if (used < sizeof line - 1) line[used++] = c[i];
                continue;
            }
            line[used] = 0, used = 0;
            int sym, scancode, down, mod;
            if (sscanf(line, "k %d %d %d %d", &sym, &scancode, &down, &mod) == 4 && scancode > 0 && scancode < 512)
                held[scancode] = down != 0;
        }
    }
}

static void *need(void *core, const char *name) {
    void *p = dlsym(core, name);
    if (!p) fail("This is not an emulator core");
    return p;
}

static uint8_t *read_file(const char *path, size_t *size) {
    FILE *f = fopen(path, "rb");
    if (!f) return NULL;
    fseek(f, 0, SEEK_END);
    long n = ftell(f);
    rewind(f);
    uint8_t *data = n > 0 && n <= 64 * 1024 * 1024 ? malloc(n) : NULL;
    if (data && fread(data, 1, n, f) != (size_t)n) free(data), data = NULL;
    fclose(f);
    *size = data ? n : 0;
    return data;
}

int main(int argc, char **argv) {
    if (argc != 3) return 2;
    out = dup(1);
    dup2(2, 1); /* whatever the core prints is not part of the protocol */
    fcntl(0, F_SETFL, fcntl(0, F_GETFL) | O_NONBLOCK);

    const char *home = getenv("HOME");
    if (!home) home = "/tmp";
    static const char *parts[] = {"/.local", "/share", "/harbour", "/saves"};
    size_t at = snprintf(save_dir, sizeof save_dir, "%s", home);
    for (int i = 0; i < 4 && at < sizeof save_dir; i++) {
        at += snprintf(save_dir + at, sizeof save_dir - at, "%s", parts[i]);
        mkdir(save_dir, 0700);
    }

    void *core = dlopen(argv[1], RTLD_NOW | RTLD_LOCAL);
    if (!core) fail("The emulator core could not be loaded");
    void (*set_environment)(void *) = need(core, "retro_set_environment");
    void (*set_video)(void *) = need(core, "retro_set_video_refresh");
    void (*set_audio)(void *) = need(core, "retro_set_audio_sample");
    void (*set_batch)(void *) = need(core, "retro_set_audio_sample_batch");
    void (*set_poll)(void *) = need(core, "retro_set_input_poll");
    void (*set_state)(void *) = need(core, "retro_set_input_state");
    void (*init)(void) = need(core, "retro_init");
    void (*system_info)(struct system_info *) = need(core, "retro_get_system_info");
    void (*av_info)(struct av_info *) = need(core, "retro_get_system_av_info");
    bool (*load)(const struct game_info *) = need(core, "retro_load_game");
    void (*run)(void) = need(core, "retro_run");
    void *(*memory)(unsigned) = need(core, "retro_get_memory_data");
    size_t (*memory_size)(unsigned) = need(core, "retro_get_memory_size");

    set_environment(environment);
    init();
    set_video(video);
    set_audio(audio_sample);
    set_batch(audio_batch);
    set_poll(input_poll);
    set_state(input_state);

    struct system_info about = {0};
    system_info(&about);
    struct game_info game = {argv[2], NULL, 0, NULL};
    if (!about.need_fullpath) {
        game.data = read_file(argv[2], &game.size);
        if (!game.data) fail("The game could not be read");
    }
    if (!load(&game)) fail("The emulator cannot run this file");
    struct av_info av = {0};
    av_info(&av);

    const char *base = strrchr(argv[2], '/');
    snprintf(srm, sizeof srm, "%s/%s.srm", save_dir, base ? base + 1 : argv[2]);
    size_t had = 0;
    ram_size = memory_size(0);
    ram = memory(0), kept = ram_size ? calloc(ram_size, 1) : NULL;
    uint8_t *old = ram_size ? read_file(srm, &had) : NULL;
    if (ram && old) memcpy(ram, old, had < ram_size ? had : ram_size);
    if (ram && kept) memcpy(kept, ram, ram_size);

    if (SDL_Init(SDL_INIT_AUDIO) == 0) {
        SDL_AudioSpec want = {0};
        want.freq = audio_rate = (int)(av.timing.sample_rate + 0.5), want.format = AUDIO_S16SYS;
        want.channels = 2, want.samples = 1024;
        audio = SDL_OpenAudioDevice(NULL, 0, &want, NULL, 0);
        if (audio) SDL_PauseAudioDevice(audio, 0);
    }

    double fps = av.timing.fps > 1 ? av.timing.fps : 60;
    uint64_t step = (uint64_t)(1e9 / fps), next = now(), beat = 0, saved = now();
    for (uint64_t frame = 0; !held[0]; frame++) {
        take_input();
        run();
        uint64_t t = now();
        if (t - beat >= 1000000000u) beat = t, say("H\n", 2);
        /* Every other frame is enough for the window. */
        size_t bytes = (size_t)width * height * 4;
        if (bytes && frame % 2 == 0 && (width != sent_width || height != sent_height || memcmp(picture, sent, bytes))) {
            memcpy(sent, picture, bytes);
            sent_width = width, sent_height = height;
            char head[48];
            say(head, snprintf(head, sizeof head, "F %u %u\n", width, height));
            say(sent, bytes);
        }
        if (held[0] || t - saved >= 5000000000u) saved = t, save();
        next += step;
        t = now();
        if (t < next) {
            struct timespec nap = {(next - t) / 1000000000u, (next - t) % 1000000000u};
            nanosleep(&nap, NULL);
        } else if (t - next > 200000000u) {
            next = t; /* fell far behind: do not race to catch up */
        }
    }
    return 0;
}
