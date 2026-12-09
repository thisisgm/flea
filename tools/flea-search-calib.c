#define _GNU_SOURCE
#include <errno.h>
#include <inttypes.h>
#include <linux/input-event-codes.h>
#include <poll.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <time.h>
#include <unistd.h>
#include <wayland-client.h>
#include "presentation-time-client-protocol.h"
#include "xdg-shell-client-protocol.h"

enum { WIDTH = 640, HEIGHT = 480, HEADER = 48, STRIDE = WIDTH * 4 };
static struct wl_compositor *compositor;
static struct wl_shm *shm;
static struct wl_seat *seat;
static struct wl_keyboard *keyboard;
static struct wl_surface *surface;
static struct xdg_wm_base *wm;
static struct wp_presentation *presentation;
static struct wl_buffer *frames[3];
static bool running = true, configured, changed;
static clockid_t presentation_clock;
static int64_t key_ns, deadline_ns;
static long delay_ms;

static int64_t timestamp(clockid_t clock)
{
    struct timespec time;
    if (clock_gettime(clock, &time) < 0)
        exit(EXIT_FAILURE);
    return (int64_t)time.tv_sec * 1000000000 + time.tv_nsec;
}

static void present(void *data, struct wp_presentation_feedback *feedback, uint32_t hi, uint32_t lo,
                    uint32_t ns, uint32_t refresh, uint32_t seq_hi, uint32_t seq_lo, uint32_t flags)
{
    (void)data; (void)refresh; (void)seq_hi; (void)seq_lo; (void)flags;
    double shown_ms = (((uint64_t)hi << 32) | lo) * 1000.0 + ns / 1000000.0;
    printf("CALIB swap key=%.6f swapped=%.6f\n", key_ns / 1000000.0, shown_ms);
    fflush(stdout);
    wp_presentation_feedback_destroy(feedback);
}

static void discard(void *data, struct wp_presentation_feedback *feedback)
{
    (void)data;
    fputs("calibration result frame was discarded\n", stderr);
    wp_presentation_feedback_destroy(feedback);
    exit(EXIT_FAILURE);
}

static void sync_output(void *data, struct wp_presentation_feedback *feedback, struct wl_output *output)
{
    (void)data; (void)feedback; (void)output;
}

static const struct wp_presentation_feedback_listener feedback_listener = {
    .sync_output = sync_output, .presented = present, .discarded = discard,
};

static void draw(int frame)
{
    wl_surface_attach(surface, frames[frame], 0, 0);
    wl_surface_damage(surface, 0, 0, WIDTH, HEIGHT);
    if (frame == 2) {
        struct wp_presentation_feedback *feedback = wp_presentation_feedback(presentation, surface);
        wp_presentation_feedback_add_listener(feedback, &feedback_listener, NULL);
    }
    wl_surface_commit(surface);
}

static void key(void *data, struct wl_keyboard *input, uint32_t serial, uint32_t time,
                uint32_t code, uint32_t state)
{
    (void)data; (void)input; (void)serial; (void)time;
    if (code != KEY_A || state != WL_KEYBOARD_KEY_STATE_PRESSED || key_ns || !configured)
        return;
    key_ns = timestamp(presentation_clock);
    deadline_ns = timestamp(CLOCK_MONOTONIC) + delay_ms * 1000000;
    draw(1);
}

static void keymap(void *data, struct wl_keyboard *input, uint32_t format, int fd, uint32_t size)
{
    (void)data; (void)input; (void)format; (void)size;
    close(fd);
}

static void enter(void *data, struct wl_keyboard *input, uint32_t serial, struct wl_surface *win,
                  struct wl_array *keys)
{
    (void)data; (void)input; (void)serial; (void)win; (void)keys;
}

static void leave(void *data, struct wl_keyboard *input, uint32_t serial, struct wl_surface *win)
{
    (void)data; (void)input; (void)serial; (void)win;
}

static void modifiers(void *data, struct wl_keyboard *input, uint32_t serial, uint32_t depressed,
                      uint32_t latched, uint32_t locked, uint32_t group)
{
    (void)data; (void)input; (void)serial; (void)depressed; (void)latched; (void)locked; (void)group;
}

static const struct wl_keyboard_listener keyboard_listener = {
    .keymap = keymap, .enter = enter, .leave = leave, .key = key, .modifiers = modifiers,
};

static void capabilities(void *data, struct wl_seat *input, uint32_t caps)
{
    (void)data;
    if (caps & WL_SEAT_CAPABILITY_KEYBOARD && !keyboard) {
        keyboard = wl_seat_get_keyboard(input);
        wl_keyboard_add_listener(keyboard, &keyboard_listener, NULL);
    }
}

static const struct wl_seat_listener seat_listener = { .capabilities = capabilities };

static void clock_id(void *data, struct wp_presentation *protocol, uint32_t id)
{
    (void)data; (void)protocol;
    presentation_clock = (clockid_t)id;
}

static const struct wp_presentation_listener presentation_listener = { .clock_id = clock_id };

static void global(void *data, struct wl_registry *registry, uint32_t id, const char *name,
                   uint32_t version)
{
    (void)data; (void)version;
    if (!strcmp(name, wl_compositor_interface.name))
        compositor = wl_registry_bind(registry, id, &wl_compositor_interface, 1);
    else if (!strcmp(name, wl_shm_interface.name))
        shm = wl_registry_bind(registry, id, &wl_shm_interface, 1);
    else if (!strcmp(name, wl_seat_interface.name) && !seat) {
        seat = wl_registry_bind(registry, id, &wl_seat_interface, 1);
        wl_seat_add_listener(seat, &seat_listener, NULL);
    } else if (!strcmp(name, xdg_wm_base_interface.name))
        wm = wl_registry_bind(registry, id, &xdg_wm_base_interface, 1);
    else if (!strcmp(name, wp_presentation_interface.name)) {
        presentation = wl_registry_bind(registry, id, &wp_presentation_interface, 1);
        wp_presentation_add_listener(presentation, &presentation_listener, NULL);
    }
}

static void remove_global(void *data, struct wl_registry *registry, uint32_t id)
{
    (void)data; (void)registry; (void)id;
}

static const struct wl_registry_listener registry_listener = { .global = global, .global_remove = remove_global };

static void ping(void *data, struct xdg_wm_base *base, uint32_t serial)
{
    (void)data;
    xdg_wm_base_pong(base, serial);
}

static const struct xdg_wm_base_listener wm_listener = { .ping = ping };

static void configure(void *data, struct xdg_surface *window, uint32_t serial)
{
    (void)data;
    xdg_surface_ack_configure(window, serial);
    if (!configured) {
        configured = true;
        draw(0);
    }
}

static const struct xdg_surface_listener surface_listener = { .configure = configure };

static void resize(void *data, struct xdg_toplevel *window, int32_t w, int32_t h, struct wl_array *states)
{
    (void)data; (void)window; (void)w; (void)h; (void)states;
}

static void quit(void *data, struct xdg_toplevel *window)
{
    (void)data; (void)window;
    running = false;
}

static const struct xdg_toplevel_listener window_listener = { .configure = resize, .close = quit };

static bool make_frames(void)
{
    const int bytes = STRIDE * HEIGHT;
    int fd = memfd_create("flea-search-calib", MFD_CLOEXEC);
    if (fd < 0)
        return false;
    if (ftruncate(fd, 3 * bytes) < 0) {
        close(fd);
        return false;
    }
    uint32_t *pixels = mmap(NULL, 3 * bytes, PROT_WRITE, MAP_SHARED, fd, 0);
    if (pixels == MAP_FAILED) {
        close(fd);
        return false;
    }
    struct wl_shm_pool *pool = wl_shm_create_pool(shm, fd, 3 * bytes);
    close(fd);
    for (int frame = 0; frame < 3; frame++) {
        frames[frame] = wl_shm_pool_create_buffer(pool, frame * bytes, WIDTH, HEIGHT, STRIDE, WL_SHM_FORMAT_XRGB8888);
        for (int y = 0; y < HEIGHT; y++) {
            for (int x = 0; x < WIDTH; x++) {
                uint32_t color = 0x101010;
                if (y < HEADER) {
                    color = 0x202020;
                    if (frame > 0 && x >= 12 && x < 34 && y >= 12 && y < 36)
                        color = 0xffffff;
                } else if ((y - HEADER) % 36 < 32) {
                    color = frame == 2 ? 0x2b6a3a : 0x303030;
                    if (x >= 12 && x < 200 && (y - HEADER) % 36 >= 13 && (y - HEADER) % 36 < 19)
                        color = frame == 2 ? 0xe0fbea : 0xa6a6a6;
                }
                pixels[frame * WIDTH * HEIGHT + y * WIDTH + x] = color;
            }
        }
    }
    wl_shm_pool_destroy(pool);
    munmap(pixels, 3 * bytes);
    return true;
}

int main(int argc, char **argv)
{
    char *end;
    if (argc != 2 || (delay_ms = strtol(argv[1], &end, 10)) < 0 || delay_ms > 4000 || end == argv[1] || *end) {
        fputs("expected one delay in milliseconds (0 to 4000)\n", stderr);
        return 2;
    }
    struct wl_display *display = wl_display_connect(NULL);
    if (!display) {
        fputs("could not connect to Wayland\n", stderr);
        return 1;
    }
    struct wl_registry *registry = wl_display_get_registry(display);
    wl_registry_add_listener(registry, &registry_listener, NULL);
    if (wl_display_roundtrip(display) < 0 || !compositor || !shm || !wm || !presentation || !seat) {
        fputs("Wayland lacks xdg-shell, shared memory, keyboard seat or presentation feedback\n", stderr);
        return 1;
    }
    xdg_wm_base_add_listener(wm, &wm_listener, NULL);
    if (!make_frames())
        return 1;
    surface = wl_compositor_create_surface(compositor);
    struct xdg_surface *xdg_surface = xdg_wm_base_get_xdg_surface(wm, surface);
    xdg_surface_add_listener(xdg_surface, &surface_listener, NULL);
    struct xdg_toplevel *window = xdg_surface_get_toplevel(xdg_surface);
    xdg_toplevel_add_listener(window, &window_listener, NULL);
    xdg_toplevel_set_title(window, "Flea search calibration");
    xdg_toplevel_set_app_id(window, "flea-search-calib");
    xdg_toplevel_set_min_size(window, WIDTH, HEIGHT);
    xdg_toplevel_set_max_size(window, WIDTH, HEIGHT);
    wl_surface_commit(surface);

    struct pollfd fd = { .fd = wl_display_get_fd(display), .events = POLLIN };
    while (running && wl_display_dispatch_pending(display) >= 0) {
        int timeout = -1;
        if (key_ns && !changed) {
            int64_t remaining = deadline_ns - timestamp(CLOCK_MONOTONIC);
            if (remaining <= 0) {
                draw(2);
                changed = true;
            } else {
                timeout = (int)((remaining + 999999) / 1000000);
            }
        }
        if (wl_display_flush(display) < 0 && errno != EAGAIN)
            break;
        int ready = poll(&fd, 1, timeout);
        if (ready < 0 && errno == EINTR)
            continue;
        if (ready < 0 || (ready && wl_display_dispatch(display) < 0))
            break;
    }
    wl_display_disconnect(display);
    return running ? 1 : 0;
}
