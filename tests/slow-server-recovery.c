#define _GNU_SOURCE
#include <dlfcn.h>
#include <errno.h>
#include <pthread.h>
#include <fcntl.h>
#include <stdarg.h>
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <unistd.h>

int open64(const char *path, int flags, ...) {
    int mode = 0;
    if ((flags & O_CREAT) || (flags & O_TMPFILE) == O_TMPFILE) {
        va_list args;
        va_start(args, flags);
        mode = va_arg(args, int);
        va_end(args);
    }
    const char *fixture = getenv("FLEA_TEST_MOUNTINFO");
    if (fixture && path && strcmp(path, "/proc/self/mountinfo") == 0)
        path = fixture;
    return syscall(SYS_openat, AT_FDCWD, path, flags, mode);
}

static void mark(const char *name) {
    int fd = open64(name, O_CREAT | O_WRONLY, 0600);
    if (fd >= 0)
        close(fd);
}

static void held_until(const char *name) {
    for (int n = 0; n < 5000 && access(name, F_OK) != 0; ++n)
        usleep(2000);
}

static void stall(const char *leaf, int flags) {
    if ((flags & AT_STATX_DONT_SYNC) || (flags & AT_STATX_FORCE_SYNC))
        return;
    const char *root = getenv("FLEA_TEST_HOLD");
    if (root && (strcmp(leaf, "link") == 0 ? !(flags & AT_SYMLINK_NOFOLLOW) : (flags & AT_SYMLINK_NOFOLLOW))) {
        char hold[4096], signal[4096], name[128] = {0};
        snprintf(hold, sizeof hold, "%s/hold", root);
        int fd = open64(hold, O_RDONLY);
        if (fd >= 0) {
            ssize_t n = read(fd, name, sizeof name - 1);
            close(fd);
            if (n > 0 && strcmp(name, leaf) == 0) {
                snprintf(signal, sizeof signal, "%s/blocked", root);
                mark(signal);
                for (int i = 0; i < 6000 && access(hold, F_OK) == 0; ++i)
                    usleep(2000);
                snprintf(signal, sizeof signal, "%s/released", root);
                mark(signal);
            }
        }
    }
    if (strcmp(leaf, "z-bound") == 0) {
        usleep(700000);
        return;
    }
    if (strcmp(leaf, "z-outline") == 0) {
        mark(leaf);
        held_until("release-outline");
        return;
    }
    if (flags & AT_SYMLINK_NOFOLLOW)
        return;
    if (strcmp(leaf, "hold-a") == 0 || strcmp(leaf, "hold-b") == 0) {
        mark(leaf);
        held_until("release-busy");
    } else if (strncmp(leaf, "slide-", 6) == 0) {
        int fd = open64("slide-calls", O_CREAT | O_WRONLY | O_APPEND, 0600);
        if (fd >= 0) {
            dprintf(fd, "%s\n", leaf);
            close(fd);
        }
        if (strcmp(leaf, "slide-699") == 0 && access("hold-newest", F_OK) == 0)
            held_until("release-newest");
    } else if (strncmp(leaf, "third-", 6) == 0) {
        mark(leaf);
    } else if (strcmp(leaf, "to-dir") == 0 || strcmp(leaf, "to-file") == 0) {
        usleep(700000);
    } else if (strcmp(leaf, "covered-dir") == 0) {
        static atomic_int calls;
        if (atomic_fetch_add(&calls, 1) == 0)
            held_until("release-covered");
    } else if (strcmp(leaf, "stall-dir") == 0) {
        static atomic_int calls;
        int call = atomic_fetch_add(&calls, 1) + 1;
        char marker[32];
        snprintf(marker, sizeof marker, "stall-%d", call);
        mark(marker);
        if (call == 1)
            held_until("stall-2");
        if (call == 2 || call == 4)
            held_until("release-second");
    }
}

int statx(int dir, const char *path, int flags, unsigned int mask, struct statx *out) {
    if (path) {
        const char *leaf = strrchr(path, '/');
        leaf = leaf ? leaf + 1 : path;
        // Let the no-clobber check proceed after the first target lookup has
        // stalled. The lookup after the rename must still wait for the server.
        const char *hold = getenv("FLEA_TEST_HOLD");
        if (hold && strcmp(leaf, "renamed") == 0) {
            static atomic_int targets;
            if (atomic_fetch_add(&targets, 1) > 0 && access(path, F_OK) != 0)
                return syscall(SYS_statx, dir, path, flags, mask, out);
        }
        stall(leaf, flags);
        const char *root = getenv("FLEA_TEST_HOLD");
        if (root && strcmp(leaf, "item-2") == 0) {
            char refuse[4096];
            snprintf(refuse, sizeof refuse, "%s/refuse", root);
            if (access(refuse, F_OK) == 0) {
                errno = ETIMEDOUT;
                return -1;
            }
        }
    }
    return syscall(SYS_statx, dir, path, flags, mask, out);
}

int pthread_create(pthread_t *thread, const pthread_attr_t *attrs, void *(*start)(void *), void *arg) {
    const char *root = getenv("FLEA_TEST_HOLD");
    if (root && gettid() == getpid()) {
        char path[4096], failed[4096];
        snprintf(path, sizeof path, "%s/fail-spawn", root);
        snprintf(failed, sizeof failed, "%s/spawn-failed", root);
        if (rename(path, failed) == 0)
            return EAGAIN;
    }
    int (*real)(pthread_t *, const pthread_attr_t *, void *(*)(void *), void *) = dlsym(RTLD_NEXT, "pthread_create");
    return real(thread, attrs, start, arg);
}
