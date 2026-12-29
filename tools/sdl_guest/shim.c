/* harbour-sdl-shim: makes an unchanged SDL2 + OpenGL program (LÖVE) a guest of a Harbour window.
 *
 * Preloaded with HG_HOST=1 and SDL_VIDEODRIVER=offscreen. Speaks the same protocol as
 * harbour-classic-host:
 *   out (the program's stdout): `H` once a second, `F width height` + RGBA when the picture changed
 *   in (stdin): `k sym scancode down mod`, `m v h` move, `d v h` button down, `u v h` up
 * The program's own output goes to stderr.
 *
 * Build: cc -shared -fPIC -O2 shim.c -o harbour-sdl-shim.so -ldl -l:libSDL2-2.0.so.0
 */
#define _GNU_SOURCE
#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>

typedef struct SDL_Window SDL_Window;
extern void SDL_GL_GetDrawableSize(SDL_Window *, int *, int *);
extern void *SDL_GL_GetProcAddress(const char *);
extern int SDL_PushEvent(void *);

/* SDL2's events, as far as they are filled in here (the union is 56 bytes). */
typedef union {
    struct {
        uint32_t type, timestamp, window;
        uint8_t state, repeat, pad2, pad3;
        int32_t scancode, sym;
        uint16_t mod;
        uint32_t unused;
    } key;
    struct { uint32_t type, timestamp, window; char text[32]; } text;
    struct { uint32_t type, timestamp, window, which, state; int32_t x, y, xrel, yrel; } motion;
    struct { uint32_t type, timestamp, window, which; uint8_t button, state, clicks, pad; int32_t x, y; } button;
    uint8_t pad[56];
} Event;

enum { PICTURE_HZ = 30, LOOP_HZ = 60, SCANCODES = 512, MAX_SIDE = 2048 };

static int out = -1; /* -1: not a guest, everything passes through */
static uint8_t keys[SCANCODES];
static int mouse_x, mouse_y;
static uint32_t buttons;

static uint64_t now(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return (uint64_t)t.tv_sec * 1000000000u + t.tv_nsec;
}

__attribute__((constructor)) static void setup(void) {
    const char *host = getenv("HG_HOST");
    if (!host) return;
    out = dup(1);
    if (out < 0) return;
    fcntl(out, F_SETFD, FD_CLOEXEC);
    dup2(2, 1);
    fcntl(0, F_SETFL, fcntl(0, F_GETFL) | O_NONBLOCK);
    /* Programs the guest starts are not guests. */
    unsetenv("HG_HOST");
    unsetenv("LD_PRELOAD");
}

static void say(const void *data, size_t len) {
    const uint8_t *p = data;
    while (len) {
        ssize_t n = write(out, p, len);
        if (n < 0 && errno == EINTR) continue;
        if (n <= 0) _exit(0); /* Harbour went away */
        p += n, len -= n;
    }
}

static void push_key(int sym, int scancode, int down, int mod) {
    Event e;
    memset(&e, 0, sizeof e);
    if (scancode >= 0 && scancode < SCANCODES) keys[scancode] = down != 0;
    e.key.type = down ? 0x300 : 0x301, e.key.state = down != 0;
    e.key.scancode = scancode, e.key.sym = sym, e.key.mod = mod;
    SDL_PushEvent(&e);
    /* The text a US keyboard would type; not with Ctrl, Alt or GUI held. */
    if (down && sym >= 32 && sym < 127 && !(mod & 0x0fc0)) {
        char c = sym;
        if (mod & 0x0003) {
            const char *plain = "`1234567890-=[]\\;',./", *shifted = "~!@#$%^&*()_+{}|:\"<>?";
            const char *at = strchr(plain, c);
            if (c >= 'a' && c <= 'z') c -= 32;
            else if (at) c = shifted[at - plain];
        }
        memset(&e, 0, sizeof e);
        e.text.type = 0x303, e.text.text[0] = c;
        SDL_PushEvent(&e);
    }
}

static void push_mouse(char kind, int y, int x) {
    Event e;
    memset(&e, 0, sizeof e);
    int dx = x - mouse_x, dy = y - mouse_y;
    mouse_x = x, mouse_y = y;
    if (kind == 'm' || dx || dy) {
        e.motion.type = 0x400, e.motion.state = buttons;
        e.motion.x = x, e.motion.y = y, e.motion.xrel = dx, e.motion.yrel = dy;
        SDL_PushEvent(&e);
    }
    if (kind == 'm') return;
    buttons = kind == 'd';
    memset(&e, 0, sizeof e);
    e.button.type = kind == 'd' ? 0x401 : 0x402, e.button.button = 1;
    e.button.state = kind == 'd', e.button.clicks = 1, e.button.x = x, e.button.y = y;
    SDL_PushEvent(&e);
}

static void take_input(void) {
    static char line[256];
    static size_t used;
    for (;;) {
        char c[512];
        ssize_t n = read(0, c, sizeof c);
        if (n == 0) {
            /* The window closed: ask the program to quit, so that it can save. */
            static int asked;
            if (!asked++) {
                Event e;
                memset(&e, 0, sizeof e);
                e.key.type = 0x100; /* SDL_QUIT */
                SDL_PushEvent(&e);
            }
            return;
        }
        if (n < 0) return;
        for (ssize_t i = 0; i < n; i++) {
            if (c[i] != '\n') {
                if (used < sizeof line - 1) line[used++] = c[i];
                continue;
            }
            line[used] = 0, used = 0;
            int a, b, d, m;
            if (sscanf(line, "k %d %d %d %d", &a, &b, &d, &m) == 4) push_key(a, b, d, m);
            else if ((line[0] == 'm' || line[0] == 'd' || line[0] == 'u') && sscanf(line + 1, " %d %d", &a, &b) == 2)
                push_mouse(line[0], a, b);
        }
    }
}

/* Programs that ask which keys are held, or where the mouse is, hear what Harbour said. */
const uint8_t *SDL_GetKeyboardState(int *count) {
    if (out < 0) {
        const uint8_t *(*real)(int *) = (const uint8_t *(*)(int *))dlsym(RTLD_NEXT, "SDL_GetKeyboardState");
        return real(count);
    }
    if (count) *count = SCANCODES;
    return keys;
}

uint32_t SDL_GetMouseState(int *x, int *y) {
    if (out < 0) {
        uint32_t (*real)(int *, int *) = (uint32_t (*)(int *, int *))dlsym(RTLD_NEXT, "SDL_GetMouseState");
        return real(x, y);
    }
    if (x) *x = mouse_x;
    if (y) *y = mouse_y;
    return buttons;
}

static void send_picture(SDL_Window *window) {
    static void (*read_pixels)(int, int, int, int, unsigned, unsigned, void *);
    static uint8_t *picture, *last;
    static size_t size;
    static int width, height;
    if (!read_pixels) read_pixels = SDL_GL_GetProcAddress("glReadPixels");
    int w = 0, h = 0;
    SDL_GL_GetDrawableSize(window, &w, &h);
    if (w <= 0 || h <= 0 || w > MAX_SIDE || h > MAX_SIDE) return;
    size_t need = (size_t)w * h * 4;
    if (need != size) {
        free(picture), free(last);
        picture = malloc(need), last = calloc(need, 1);
        if (!picture || !last) _exit(1);
        size = need, width = 0;
    }
    /* GL_RGBA, GL_UNSIGNED_BYTE; rows come bottom first. */
    read_pixels(0, 0, w, h, 0x1908, 0x1401, picture);
    size_t row = (size_t)w * 4;
    static uint8_t swap[MAX_SIDE * 4];
    for (int y = 0; y < h / 2; y++) {
        uint8_t *a = picture + y * row, *b = picture + (h - 1 - y) * row;
        memcpy(swap, a, row), memcpy(a, b, row), memcpy(b, swap, row);
    }
    /* Harbour leaves out transparent pixels; a window has none. */
    for (size_t i = 3; i < need; i += 4) picture[i] = 255;
    if (w == width && h == height && !memcmp(picture, last, need)) return;
    memcpy(last, picture, need);
    width = w, height = h;
    char head[48];
    say(head, snprintf(head, sizeof head, "F %d %d\n", w, h));
    say(picture, need);
}

void SDL_GL_SwapWindow(SDL_Window *window) {
    static void (*real)(SDL_Window *);
    if (!real) real = (void (*)(SDL_Window *))dlsym(RTLD_NEXT, "SDL_GL_SwapWindow");
    if (out < 0) {
        real(window);
        return;
    }
    static uint64_t sent, beat, frame;
    uint64_t t = now();
    take_input();
    if (t - beat >= 1000000000u) beat = t, say("H\n", 2);
    if (t - sent >= 1000000000u / PICTURE_HZ) sent = t, send_picture(window);
    real(window);
    /* Nothing waits for a screen here: hold the program to a screen's pace. */
    uint64_t next = frame + 1000000000u / LOOP_HZ;
    t = now();
    if (t < next) {
        struct timespec nap = {0, next - t};
        nanosleep(&nap, NULL);
        frame = next;
    } else {
        frame = t;
    }
}
