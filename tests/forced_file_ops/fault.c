// Inject errors at the libc boundary of the shipping backend. All other calls reach the filesystem.
#define _GNU_SOURCE
#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <limits.h>
#include <signal.h>
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

static atomic_int written;
static atomic_int reported;

static int fd_path(int fd, char out[PATH_MAX]) {
    char link[64];
    snprintf(link, sizeof link, "/proc/self/fd/%d", fd);
    ssize_t len = readlink(link, out, PATH_MAX - 1);
    if (len < 0)
        return 0;
    out[len] = 0;
    return 1;
}

static int matches(const char *call, const char *path) {
    const char *kind = getenv("FLEA_FAULT_CALL");
    const char *target = getenv("FLEA_FAULT_PATH");
    if (!kind || !target || strcmp(call, kind))
        return 0;
    size_t len = strlen(target);
    if (len && target[len - 1] == '/')
        return !strncmp(path, target, len);
    return !strcmp(path, target);
}

static int at_matches(const char *call, int fd, const char *path) {
    if (!strncmp(path, "/proc/self/fd/", 14)) {
        char *tail;
        long held = strtol(path + 14, &tail, 10);
        if (*tail == '/')
            return at_matches(call, (int)held, tail + 1);
    }
    if (path[0] == '/' || fd == AT_FDCWD)
        return matches(call, path);
    char parent[PATH_MAX], full[PATH_MAX];
    return fd_path(fd, parent)
        && snprintf(full, sizeof full, "%s/%s", parent, path) < (int)sizeof full
        && matches(call, full);
}

static int fault(const char *call, int bytes) {
    const char *mode = getenv("FLEA_FAULT_MODE");
    if (!atomic_exchange(&reported, 1)) {
        char message[96];
        int len = snprintf(message, sizeof message, "forced fault: %s %s %d\n", call, mode, bytes);
        ssize_t (*next)(int, const void *, size_t) = dlsym(RTLD_NEXT, "write");
        if (len < 0 || len >= (int)sizeof message || next(STDERR_FILENO, message, len) != len)
            _exit(125);
    }
    if (!strcmp(mode, "kill")) {
        kill(getpid(), SIGKILL);
        _exit(125);
    }
    if (!strcmp(mode, "resume")) {
        raise(SIGSTOP);
        return 0;
    }
    if (!strncmp(mode, "stop-", 5)) {
        raise(SIGSTOP);
        mode += 5;
    }
    errno = atoi(mode);
    return -1;
}

// The test uses distinct devices to rule out clones. Force matching range copies down the real stream path.
ssize_t copy_file_range(int from, off64_t *from_off, int to, off64_t *to_off, size_t len, unsigned flags) {
    char path[PATH_MAX];
    if (fd_path(to, path) && matches("write", path)) {
        errno = EOPNOTSUPP;
        return -1;
    }
    ssize_t (*next)(int, off64_t *, int, off64_t *, size_t, unsigned) = dlsym(RTLD_NEXT, "copy_file_range");
    return next(from, from_off, to, to_off, len, flags);
}

ssize_t write(int fd, const void *buf, size_t len) {
    ssize_t (*next)(int, const void *, size_t) = dlsym(RTLD_NEXT, "write");
    char path[PATH_MAX];
    if (fd <= STDERR_FILENO || !len || !fd_path(fd, path) || !matches("write", path))
        return next(fd, buf, len);
    const char *mode = getenv("FLEA_FAULT_MODE");
    if (!atomic_exchange(&written, 1)) {
        size_t partial = len > 1 ? len / 2 : 1;
        ssize_t done = next(fd, buf, partial);
        if (done <= 0)
            _exit(125);
        if (!strcmp(mode, "kill"))
            return fault("write", (int)done);
        return done;
    }
    return fault("write", 0);
}

int renameat2(int oldfd, const char *old, int newfd, const char *new, unsigned flags) {
    int (*next)(int, const char *, int, const char *, unsigned) = dlsym(RTLD_NEXT, "renameat2");
    if (at_matches("rename", newfd, new))
        return fault("rename", 0);
    if (at_matches("undo-claim", oldfd, old))
        fault("undo-claim", 0);
    int result = next(oldfd, old, newfd, new, flags);
    if (!result && at_matches("renamed", oldfd, old))
        return fault("renamed", 0);
    return result;
}

static int trash_payload(int fd, const char *path) {
    if (!strncmp(path, "/proc/self/fd/", 14)) {
        char *tail;
        long held = strtol(path + 14, &tail, 10);
        if (*tail == '/')
            return trash_payload((int)held, tail + 1);
    }
    char parent[PATH_MAX];
    // A reviewed regular file is in the quarantine as entry-0 when its last name is removed.
    return !strcmp(path, "entry-0") && fd_path(fd, parent) && matches("trash-unlink", parent);
}

int unlink(const char *path) {
    if (at_matches("undo-claim", AT_FDCWD, path))
        fault("undo-claim", 0);
    if (at_matches("unlink", AT_FDCWD, path))
        return fault("unlink", 0);
    if (trash_payload(AT_FDCWD, path))
        return fault("trash-unlink", 0);
    int (*next)(const char *) = dlsym(RTLD_NEXT, "unlink");
    return next(path);
}

int unlinkat(int fd, const char *path, int flags) {
    if (at_matches("unlink", fd, path))
        return fault("unlink", 0);
    if (trash_payload(fd, path))
        return fault("trash-unlink", 0);
    int (*next)(int, const char *, int) = dlsym(RTLD_NEXT, "unlinkat");
    return next(fd, path, flags);
}
