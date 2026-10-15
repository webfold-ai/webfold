#define _GNU_SOURCE
/* Types an ASCII string into the focused Wayland surface through the wlroots
 * virtual-keyboard protocol. Usage: vtype "text" [--enter]
 * Only characters on the US layout that have an evdev key are supported. */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
#include <sys/mman.h>
#include <time.h>
#include <wayland-client.h>
#include <xkbcommon/xkbcommon.h>
#include "virtual-keyboard-unstable-v1-client-protocol.h"

#define KEY_SHIFT_MASK 1u

static struct wl_seat *seat;
static struct zwp_virtual_keyboard_manager_v1 *kbd_mgr;

static void reg_global(void *d, struct wl_registry *r, uint32_t name, const char *iface, uint32_t ver) {
    (void)d; (void)ver;
    if (!strcmp(iface, wl_seat_interface.name)) seat = wl_registry_bind(r, name, &wl_seat_interface, 1);
    else if (!strcmp(iface, zwp_virtual_keyboard_manager_v1_interface.name))
        kbd_mgr = wl_registry_bind(r, name, &zwp_virtual_keyboard_manager_v1_interface, 1);
}
static void reg_remove(void *d, struct wl_registry *r, uint32_t name) { (void)d; (void)r; (void)name; }
static const struct wl_registry_listener reg_l = { reg_global, reg_remove };

/* Returns the evdev code for c, sets *shift when the key needs shift. */
static int evdev_for(char c, int *shift) {
    static const char *rows[] = { "1234567890", "qwertyuiop", "asdfghjkl", "zxcvbnm" };
    static const int base[] = { 2, 16, 30, 44 };
    *shift = 0;
    if (c == ' ') return 57;
    if (c == '-') return 12;
    if (c == '.') return 52;
    if (c == '/') return 53;
    if (c >= 'A' && c <= 'Z') { *shift = 1; c = c - 'A' + 'a'; }
    for (int r = 0; r < 4; r++) {
        const char *p = strchr(rows[r], c);
        if (p && c) return base[r] + (int)(p - rows[r]);
    }
    return -1;
}

static void tap(struct zwp_virtual_keyboard_v1 *kbd, uint32_t code, int shift) {
    uint32_t t = (uint32_t)time(NULL) * 1000;
    if (shift) zwp_virtual_keyboard_v1_modifiers(kbd, KEY_SHIFT_MASK, 0, 0, 0);
    zwp_virtual_keyboard_v1_key(kbd, t, code, WL_KEYBOARD_KEY_STATE_PRESSED);
    zwp_virtual_keyboard_v1_key(kbd, t, code, WL_KEYBOARD_KEY_STATE_RELEASED);
    if (shift) zwp_virtual_keyboard_v1_modifiers(kbd, 0, 0, 0, 0);
}

int main(int argc, char **argv) {
    if (argc < 2) { fprintf(stderr, "usage: vtype \"text\" [--enter]\n"); return 64; }
    int enter = argc > 2 && !strcmp(argv[2], "--enter");
    struct wl_display *dpy = wl_display_connect(NULL);
    if (!dpy) { fprintf(stderr, "vtype: cannot connect\n"); return 1; }
    struct wl_registry *reg = wl_display_get_registry(dpy);
    wl_registry_add_listener(reg, &reg_l, NULL);
    wl_display_roundtrip(dpy);
    if (!seat || !kbd_mgr) { fprintf(stderr, "vtype: missing seat or virtual keyboard manager\n"); return 2; }

    struct xkb_context *ctx = xkb_context_new(XKB_CONTEXT_NO_FLAGS);
    struct xkb_keymap *km = xkb_keymap_new_from_names(ctx, NULL, XKB_KEYMAP_COMPILE_NO_FLAGS);
    char *keymap = xkb_keymap_get_as_string(km, XKB_KEYMAP_FORMAT_TEXT_V1);
    size_t len = strlen(keymap) + 1;
    int fd = memfd_create("keymap", MFD_CLOEXEC);
    ftruncate(fd, len);
    char *map = mmap(NULL, len, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
    memcpy(map, keymap, len);
    munmap(map, len);

    struct zwp_virtual_keyboard_v1 *kbd = zwp_virtual_keyboard_manager_v1_create_virtual_keyboard(kbd_mgr, seat);
    zwp_virtual_keyboard_v1_keymap(kbd, WL_KEYBOARD_KEYMAP_FORMAT_XKB_V1, fd, len);
    wl_display_roundtrip(dpy);
    usleep(300000);
    for (const char *p = argv[1]; *p; p++) {
        int shift = 0;
        int code = evdev_for(*p, &shift);
        if (code < 0) { fprintf(stderr, "vtype: unsupported character '%c'\n", *p); continue; }
        tap(kbd, code, shift);
        wl_display_roundtrip(dpy);
        usleep(20000);
    }
    if (enter) { tap(kbd, 28, 0); wl_display_roundtrip(dpy); }
    usleep(200000);
    wl_display_roundtrip(dpy);
    zwp_virtual_keyboard_v1_destroy(kbd);
    wl_display_roundtrip(dpy);
    printf("vtype: sent %zu characters%s\n", strlen(argv[1]), enter ? " + Return" : "");
    return 0;
}
