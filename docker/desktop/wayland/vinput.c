#define _GNU_SOURCE
/* Keeps a virtual keyboard and virtual pointer attached to the seat so that
 * the compositor advertises wl_keyboard/wl_pointer capabilities. Input devices
 * created through the wlroots virtual protocols live only as long as the client
 * that created them, so this client stays connected until it is killed. */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
#include <sys/mman.h>
#include <fcntl.h>
#include <wayland-client.h>
#include <xkbcommon/xkbcommon.h>
#include "virtual-keyboard-unstable-v1-client-protocol.h"
#include "wlr-virtual-pointer-unstable-v1-client-protocol.h"

static struct wl_seat *seat;
static struct zwp_virtual_keyboard_manager_v1 *kbd_mgr;
static struct zwlr_virtual_pointer_manager_v1 *ptr_mgr;

static void reg_global(void *d, struct wl_registry *r, uint32_t name, const char *iface, uint32_t ver) {
    (void)d;
    if (!strcmp(iface, wl_seat_interface.name)) seat = wl_registry_bind(r, name, &wl_seat_interface, 1);
    else if (!strcmp(iface, zwp_virtual_keyboard_manager_v1_interface.name))
        kbd_mgr = wl_registry_bind(r, name, &zwp_virtual_keyboard_manager_v1_interface, 1);
    else if (!strcmp(iface, zwlr_virtual_pointer_manager_v1_interface.name))
        ptr_mgr = wl_registry_bind(r, name, &zwlr_virtual_pointer_manager_v1_interface, 2);
    (void)ver;
}
static void reg_remove(void *d, struct wl_registry *r, uint32_t name) { (void)d; (void)r; (void)name; }
static const struct wl_registry_listener reg_l = { reg_global, reg_remove };

static char *make_keymap(void) {
    struct xkb_context *ctx = xkb_context_new(XKB_CONTEXT_NO_FLAGS);
    struct xkb_keymap *km = xkb_keymap_new_from_names(ctx, NULL, XKB_KEYMAP_COMPILE_NO_FLAGS);
    if (!km) return NULL;
    return xkb_keymap_get_as_string(km, XKB_KEYMAP_FORMAT_TEXT_V1);
}

int main(void) {
    struct wl_display *dpy = wl_display_connect(NULL);
    if (!dpy) { fprintf(stderr, "vinput: cannot connect to wayland display\n"); return 1; }
    struct wl_registry *reg = wl_display_get_registry(dpy);
    wl_registry_add_listener(reg, &reg_l, NULL);
    wl_display_roundtrip(dpy);
    if (!seat || !kbd_mgr || !ptr_mgr) { fprintf(stderr, "vinput: missing seat or virtual-input manager\n"); return 2; }

    char *keymap = make_keymap();
    if (!keymap) { fprintf(stderr, "vinput: keymap compile failed\n"); return 3; }
    size_t len = strlen(keymap) + 1;
    int fd = memfd_create("keymap", MFD_CLOEXEC);
    if (fd < 0 || ftruncate(fd, len) < 0) { perror("keymap fd"); return 4; }
    char *map = mmap(NULL, len, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
    memcpy(map, keymap, len);
    munmap(map, len);

    struct zwp_virtual_keyboard_v1 *kbd = zwp_virtual_keyboard_manager_v1_create_virtual_keyboard(kbd_mgr, seat);
    zwp_virtual_keyboard_v1_keymap(kbd, WL_KEYBOARD_KEYMAP_FORMAT_XKB_V1, fd, len);
    struct zwlr_virtual_pointer_v1 *ptr = zwlr_virtual_pointer_manager_v1_create_virtual_pointer(ptr_mgr, seat);
    wl_display_roundtrip(dpy);
    printf("vinput: virtual keyboard and pointer attached\n");
    fflush(stdout);

    while (wl_display_dispatch(dpy) != -1) { }
    zwlr_virtual_pointer_v1_destroy(ptr);
    zwp_virtual_keyboard_v1_destroy(kbd);
    return 0;
}
