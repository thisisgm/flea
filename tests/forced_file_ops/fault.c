// Inject errors at the libc boundary of the shipping backend. All other calls reach the filesystem.
#define _GNU_SOURCE
#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <limits.h>
#include <linux/filter.h>
#include <linux/seccomp.h>
#include <signal.h>
#include <stdarg.h>
#include <stdatomic.h>
#include <stddef.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>
#include <sys/file.h>
#include <sys/inotify.h>
#include <sys/prctl.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/statfs.h>
#include <sys/syscall.h>
#include <sys/xattr.h>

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

static int private_path(int fd, const char *path) {
    char parent[PATH_MAX];
    if (!strncmp(path, "/proc/self/fd/", 14)) {
        char *tail;
        long held = strtol(path + 14, &tail, 10);
        if (*tail == '/')
            return private_path((int)held, tail + 1);
    }
    return strstr(path, ".flea-private-")
        || (fd != AT_FDCWD && fd_path(fd, parent) && strstr(parent, "/.flea-private-"));
}

static int injected_errno(const char *key) {
    const char *value = getenv(key);
    if (!value)
        return 0;
    dprintf(STDERR_FILENO, "injected cleanup: %s=%s\n", key, value);
    errno = atoi(value);
    return 1;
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
    // FLEA_FAULT_SKIP is how many matches go through before the first fault.
    static atomic_int skipped;
    const char *skip = getenv("FLEA_FAULT_SKIP");
    if (skip && atomic_fetch_add(&skipped, 1) < atoi(skip))
        return 0;
    int again = atomic_exchange(&reported, 1);
    // FLEA_FAULT_ONCE lets every later match through.
    if (again && getenv("FLEA_FAULT_ONCE"))
        return 0;
    if (!again) {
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
        if (getenv("FLEA_FAULT_CANCEL_AFTER_STOP"))
            usleep(100000);
        return 0;
    }
    // "slow1000" answers after 1000 milliseconds, every time.
    if (!strncmp(mode, "slow", 4)) {
        usleep((useconds_t)atoi(mode + 4) * 1000);
        return 0;
    }
    if (!strncmp(mode, "stop-", 5)) {
        raise(SIGSTOP);
        mode += 5;
    }
    errno = atoi(mode);
    return -1;
}

// Waits until the test makes the file FLEA_FAULT_RELEASE names.
static void hold(void) {
    const char *release = getenv("FLEA_FAULT_RELEASE");
    for (int attempt = 0; release && access(release, F_OK) && attempt < 3000; ++attempt)
        usleep(10000);
}

// Holds the call the way a drive that stopped answering does, until the test lets it go.
static void stall(const char *call) {
    fault(call, 0);
    hold();
}

// FLEA_FAULT_LOOK is one call and an errno, as in "statfs 5". That call fails once, at the first look into a held folder
// after the fault that stopped the backend. Every other one reaches the drive. "statfs hold" answers late instead.
static int look_fails(const char *call, const char *path) {
    static atomic_int told;
    const char *look = getenv("FLEA_FAULT_LOOK");
    size_t name = strlen(call), len = strlen(path);
    if (!look || !atomic_load(&reported) || strncmp(look, call, name) || look[name] != ' '
            || strncmp(path, "/proc/self/fd/", 14) || strcmp(path + len - 2, "/.") || atomic_exchange(&told, 1))
        return 0;
    dprintf(STDERR_FILENO, "failed look: %s\n", look);
    if (!strcmp(look + name, " hold")) {
        hold();
        return 0;
    }
    errno = atoi(look + name);
    return 1;
}

// The test uses distinct devices to rule out clones. Force matching range copies down the real stream path.
ssize_t copy_file_range(int from, off64_t *from_off, int to, off64_t *to_off, size_t len, unsigned flags) {
    char path[PATH_MAX];
    if (fd_path(to, path) && (matches("write", path) || (strstr(path, "/.flea-part-") && getenv("FLEA_FAULT_STAGE_WRITE")))) {
        errno = EOPNOTSUPP;
        return -1;
    }
    ssize_t (*next)(int, off64_t *, int, off64_t *, size_t, unsigned) = dlsym(RTLD_NEXT, "copy_file_range");
    return next(from, from_off, to, to_off, len, flags);
}

// Replace one regular name at the filesystem boundary, keeping the original at the fixture's aside path.
static atomic_int swapped;
static void swap_file(int fd, const char *path, const char *leaf) {
    const char *aside = getenv("FLEA_FAULT_SWAP_ASIDE");
    const char *name = strrchr(path, '/');
    struct stat st;
    name = name ? name + 1 : path;
    if (!aside || !leaf || (strcmp(leaf, ".flea-part-") ? strcmp(leaf, name) : strncmp(leaf, name, 11))
            || fstatat(fd, path, &st, AT_SYMLINK_NOFOLLOW) || !S_ISREG(st.st_mode) || atomic_exchange(&swapped, 1))
        return;
    if (renameat(fd, path, AT_FDCWD, aside))
        _exit(125);
    int replacement = openat(fd, path, O_WRONLY | O_EXCL | O_CREAT, 0600);
    ssize_t (*next)(int, const void *, size_t) = dlsym(RTLD_NEXT, "write");
    if (replacement < 0 || next(replacement, "theirs", 6) != 6 || close(replacement))
        _exit(125);
}

ssize_t write(int fd, const void *buf, size_t len) {
    ssize_t (*next)(int, const void *, size_t) = dlsym(RTLD_NEXT, "write");
    char path[PATH_MAX];
    if (fd <= STDERR_FILENO || !len || !fd_path(fd, path))
        return next(fd, buf, len);
    if (strstr(path, "/.flea-part-") && injected_errno("FLEA_FAULT_STAGE_WRITE"))
        return -1;
    if (!matches("write", path))
        return next(fd, buf, len);
    const char *mode = getenv("FLEA_FAULT_MODE");
    if (getenv("FLEA_FAULT_ABANDON")) {
        ssize_t done = next(fd, buf, len > 1 ? len / 2 : 1);
        if (done <= 0)
            _exit(125);
        swap_file(AT_FDCWD, path, ".flea-part-");
        return fault("write", (int)done);
    }
    if (!atomic_exchange(&written, 1)) {
        size_t partial = len > 1 ? len / 2 : 1;
        ssize_t done = next(fd, buf, partial);
        if (done <= 0)
            _exit(125);
        if (!strcmp(mode, "kill"))
            return fault("write", (int)done);
        return done;
    }
    int failed = fault("write", 0);
    if (!failed && getenv("FLEA_FAULT_CANCEL_AFTER_STOP"))
        return next(fd, buf, len);
    return failed;
}

// A failed list hold must prevent the file claims and their checkpoint from running at all.
static atomic_int hold_followup;
static int after_failed_hold(const char *path) {
    const char *claim = getenv("FLEA_FAULT_HOLD_FOLLOWUP");
    if (!claim || !atomic_load(&reported))
        return 0;
    char parent[PATH_MAX], full[PATH_MAX];
    if (!strncmp(path, "/proc/self/fd/", 14)) {
        char *tail;
        long fd = strtol(path + 14, &tail, 10);
        if (*tail != '/' || !fd_path((int)fd, parent)
                || snprintf(full, sizeof full, "%s%s", parent, tail) >= (int)sizeof full)
            return 0;
        path = full;
    }
    if (strncmp(path, claim, strlen(claim)) || !atomic_fetch_add(&hold_followup, 1))
        return 0;
    errno = ENOSPC;
    return 1;
}

// A second storage error, after Undo has already hit the failed claim.
static int checkpoint(const char *step, const char *path) {
    static atomic_int used;
    const char *mode = getenv("FLEA_FAULT_LIST");
    if (!mode || strcmp(step, mode) || !atomic_load(&reported)
            || (getenv("FLEA_FAULT_HOLD_FOLLOWUP") && atomic_load(&hold_followup) < 2))
        return 0;
    const char *leaf = strrchr(path, '/');
    if (!leaf || (!strcmp(step, "save") ? strcmp(leaf, "/undo-journal") : !strstr(path, "/undo-lists/")))
        return 0;
    int repeat = getenv("FLEA_FAULT_HOLD_FOLLOWUP") != NULL;
    if (atomic_exchange(&used, 1)) {
        if (!repeat)
            return 0;
    } else {
        dprintf(STDERR_FILENO, "failed checkpoint: %s\n", step);
    }
    errno = EIO;
    return 1;
}

int ftruncate64(int fd, off64_t size) {
    int (*next)(int, off64_t) = dlsym(RTLD_NEXT, "ftruncate64");
    char path[PATH_MAX];
    return fd_path(fd, path) && checkpoint("truncate", path) ? -1 : next(fd, size);
}

int rename(const char *from, const char *to) {
    int (*next)(const char *, const char *) = dlsym(RTLD_NEXT, "rename");
    return checkpoint("save", to) ? -1 : next(from, to);
}

// FLEA_FAULT_STORE is the errno every write to an unnamed file answers. A copy keeps its records in one.
ssize_t pwrite64(int fd, const void *buf, size_t len, off64_t offset) {
    ssize_t (*next)(int, const void *, size_t, off64_t) = dlsym(RTLD_NEXT, "pwrite64");
    static atomic_int told;
    char path[PATH_MAX];
    const char *store = getenv("FLEA_FAULT_STORE");
    int named = fd_path(fd, path);
    if (named && checkpoint("write", path))
        return -1;
    if (!store || !named || !strstr(path, " (deleted)"))
        return next(fd, buf, len, offset);
    if (!atomic_exchange(&told, 1))
        dprintf(STDERR_FILENO, "forced fault: record-store %s 0\n", store);
    errno = atoi(store);
    return -1;
}

static int below_env(const char *key, const char *path) {
    const char *prefix = getenv(key);
    return prefix && !strncmp(path, prefix, strlen(prefix));
}

// Deliver a progressing readback whose last chunk reaches the caller after its deadline.
static void proof_delay(int fd, const char *path, off64_t offset, ssize_t len) {
    const char *delay = getenv("FLEA_FAULT_PROOF_DELAY_MS");
    if (!delay || len <= 0 || !matches("write", path))
        return;
    static struct timespec start;
    if (!offset && clock_gettime(CLOCK_MONOTONIC, &start))
        _exit(125);
    struct stat out;
    if (fstat(fd, &out))
        _exit(125);
    if (offset + len < out.st_size) {
        usleep(30000);
        dprintf(STDERR_FILENO, "cutoff-progress %zd\n", len);
        return;
    }
    long nanos = atol(delay) * 1000000;
    struct timespec limit = {start.tv_sec + nanos / 1000000000,
                             start.tv_nsec + nanos % 1000000000};
    if (limit.tv_nsec >= 1000000000) {
        ++limit.tv_sec;
        limit.tv_nsec -= 1000000000;
    }
    while (clock_nanosleep(CLOCK_MONOTONIC, TIMER_ABSTIME, &limit, NULL) == EINTR) {}
    dprintf(STDERR_FILENO, "cutoff-complete %zd\n", len);
}

static int extent_fault(int fd, int whence) {
    char path[PATH_MAX];
    if ((whence != SEEK_DATA && whence != SEEK_HOLE) || !getenv("FLEA_FAULT_PROOF_READS")
            || !fd_path(fd, path) || !below_env("FLEA_FAULT_PROOF_READS", path))
        return 0;
    dprintf(STDERR_FILENO, "proof-seek %d\n", whence);
    if (!getenv("FLEA_FAULT_NO_EXTENTS"))
        return 0;
    errno = EINVAL;
    return 1;
}

off_t lseek(int fd, off_t offset, int whence) {
    off_t (*next)(int, off_t, int) = dlsym(RTLD_NEXT, "lseek");
    return extent_fault(fd, whence) ? -1 : next(fd, offset, whence);
}

off64_t lseek64(int fd, off64_t offset, int whence) {
    off64_t (*next)(int, off64_t, int) = dlsym(RTLD_NEXT, "lseek64");
    return extent_fault(fd, whence) ? -1 : next(fd, offset, whence);
}

// Each proof opens with offset zero. Select a pass without stopping the backend's cancel reader.
static int proof_pass_fault(const char *path, off64_t offset) {
    static atomic_int passes;
    if (offset || !matches("proof-pass", path))
        return 0;
    const char *skip = getenv("FLEA_FAULT_READBACK_SKIP");
    if (atomic_fetch_add(&passes, 1) != (skip ? atoi(skip) : 0))
        return 0;
    const char *ready = getenv("FLEA_FAULT_VERIFY_READY");
    if (ready) {
        int mark = open(ready, O_WRONLY | O_CREAT | O_EXCL, 0600);
        if (mark < 0 || close(mark))
            _exit(125);
        stall("proof-pass");
        return 0;
    }
    return fault("proof-pass", 0);
}

// Let the test cancel while rollback is waiting for a recorded child's bytes.
static void hold_cleanup_read(void) {
    const char *ready = getenv("FLEA_FAULT_CLEANUP_READY");
    if (!ready)
        return;
    int mark = open(ready, O_WRONLY | O_CREAT | O_EXCL, 0600);
    if (mark >= 0) {
        close(mark);
        hold();
    } else if (errno != EEXIST) {
        _exit(125);
    }
}

ssize_t pread64(int fd, void *buf, size_t len, off64_t offset) {
    ssize_t (*next)(int, void *, size_t, off64_t) = dlsym(RTLD_NEXT, "pread64");
    char path[PATH_MAX];
    if (fd_path(fd, path)) {
        if (proof_pass_fault(path, offset))
            return -1;
        if (below_env("FLEA_FAULT_PROOF_READS", path) && strstr(path, "/.flea-private-")) {
            hold_cleanup_read();
            const char *delay = getenv("FLEA_FAULT_CLEANUP_DELAY_US");
            if (delay)
                usleep((useconds_t)atoi(delay));
            if (injected_errno("FLEA_FAULT_CLEANUP_READ"))
                return -1;
        }
        if (matches("pread", path) && fault("pread", 0))
            return -1;
        if (matches("verify-read", path) && getenv("FLEA_FAULT_FORBID_READ"))
            _exit(125);
        const char *renaming = getenv("FLEA_FAULT_RENAME_READY");
        if (renaming && below_env("FLEA_FAULT_RENAME_PATH", path) && !access(renaming, F_OK))
            _exit(125);
        if (matches("verify-read", path) && strstr(path, "/.flea-part-")) {
            const char *ready = getenv("FLEA_FAULT_VERIFY_READY");
            int mark = open(ready, O_WRONLY | O_CREAT | O_EXCL, 0600);
            if (mark >= 0) {
                close(mark);
                stall("verify-read");
            }
        }
    }
    ssize_t result = next(fd, buf, len, offset);
    if (result > 0 && (getenv("FLEA_FAULT_PROOF_READS") || getenv("FLEA_FAULT_PROOF_DELAY_MS"))
            && fd_path(fd, path)) {
        if (below_env("FLEA_FAULT_PROOF_READS", path))
            dprintf(STDERR_FILENO, "proof-read %zd\n", result);
        if (getenv("FLEA_FAULT_CLEANUP_DELAY_US") && below_env("FLEA_FAULT_PROOF_READS", path)
                && strstr(path, "/.flea-private-"))
            dprintf(STDERR_FILENO, "cleanup-read %zd\n", result);
        proof_delay(fd, path, offset, result);
    }
    return result;
}

ssize_t read(int fd, void *buf, size_t len) {
    ssize_t (*next)(int, void *, size_t) = dlsym(RTLD_NEXT, "read");
    char path[PATH_MAX];
    const char *kind = getenv("FLEA_FAULT_CALL");
    if (kind && !strcmp(kind, "record-read") && fd_path(fd, path) && matches("record-read", path))
        return fault("record-read", 0);
    if (kind && !strcmp(kind, "records-read") && fd_path(fd, path) && matches("records-read", path))
        stall("records-read");
    if (getenv("FLEA_FAULT_GIO_REMOTE_EVENTS") && fd_path(fd, path) && !strcmp(path, "anon_inode:inotify")) {
        // A remote mutation does not reach the local watch. Deliver only its first part creation.
        static atomic_int created;
        ssize_t size = next(fd, buf, len);
        for (ssize_t at = 0; at + (ssize_t)sizeof(struct inotify_event) <= size;) {
            struct inotify_event *event = (struct inotify_event *)((char *)buf + at);
            size_t width = sizeof *event + event->len;
            if (event->len && !strcmp(event->name, "part") && event->mask & IN_CREATE
                    && !atomic_exchange(&created, 1)) {
                memmove(buf, event, width);
                dprintf(STDERR_FILENO, "simulated remote watch: only creation delivered\n");
                return (ssize_t)width;
            }
            at += (ssize_t)width;
        }
        if (size > 0) {
            errno = EAGAIN;
            return -1;
        }
        return size;
    }
    return next(fd, buf, len);
}

ssize_t recv(int fd, void *buf, size_t len, int flags) {
    ssize_t (*next)(int, void *, size_t, int) = dlsym(RTLD_NEXT, "recv");
    const char *kind = getenv("FLEA_FAULT_CALL");
    if (!kind || strcmp(kind, "gio-flood"))
        return next(fd, buf, len, flags);
    static atomic_int flood_fd = -1;
    const char banner[] = "FLEA_R17_STDERR";
    // Keep the helper's stderr readable regardless of how the producer is scheduled.
    if (fd == atomic_load(&flood_fd) && access(getenv("FLEA_FAULT_RELEASE"), F_OK)) {
        memset(buf, 'x', len);
        return (ssize_t)len;
    }
    ssize_t size = next(fd, buf, len, flags);
    if (size >= (ssize_t)(sizeof banner - 1) && !memcmp(buf, banner, sizeof banner - 1)
            && atomic_exchange(&flood_fd, fd) == -1) {
        fault("gio-flood", 0);
        int mark = open(getenv("FLEA_FAULT_VERIFY_READY"), O_WRONLY | O_CREAT | O_EXCL, 0600);
        if (mark < 0 || close(mark))
            _exit(125);
    }
    return size;
}

int flock(int fd, int op) {
    int (*next)(int, int) = dlsym(RTLD_NEXT, "flock");
    char path[PATH_MAX];
    if (op == LOCK_SH && fd_path(fd, path) && matches("hold-lists", path) && fault("hold-lists", 0))
        return -1;
    return next(fd, op);
}

// "records-open" and "records-read" stall the drive that holds the recovery records. "open" fails or slows any open, and
// FLEA_FAULT_MOUNTS is a file read as the mount table.
int open64(const char *path, int flags, ...) {
    int (*next)(const char *, int, ...) = dlsym(RTLD_NEXT, "open64");
    mode_t mode = 0;
    if (flags & (O_CREAT | __O_TMPFILE)) {
        va_list rest;
        va_start(rest, flags);
        mode = va_arg(rest, mode_t);
        va_end(rest);
    }
    if (matches("records-open", path))
        stall("records-open");
    if ((flags & O_DIRECTORY) && strstr(path, ".flea-part-")
            && at_matches("gio-stage-open", AT_FDCWD, path) && fault("gio-stage-open", 0))
        return -1;
    const char *tree_ready = getenv("FLEA_FAULT_TREE_READY");
    if (tree_ready && atomic_load(&reported) && strstr(path, "/undo-lists/tree-")) {
        int ready = next(tree_ready, O_CREAT | O_EXCL | O_WRONLY, 0600);
        if (ready >= 0) {
            close(ready);
            hold();
        }
    }
    if (look_fails("open64", path) || (at_matches("open", AT_FDCWD, path) && fault("open", 0)))
        return -1;
    if (checkpoint("reopen", path) || after_failed_hold(path))
        return -1;
    if (getenv("FLEA_FAULT_MOUNTINFO") && atomic_load(&reported) && !strcmp(path, "/proc/self/mountinfo")) {
        errno = EIO;
        return -1;
    }
    if ((flags & O_TMPFILE) == O_TMPFILE && getenv("FLEA_FAULT_NO_TMPFILE")) {
        errno = EOPNOTSUPP;
        return -1;
    }
    const char *mounts = getenv("FLEA_FAULT_MOUNTS");
    return next(mounts && !strcmp(path, "/proc/self/mountinfo") ? mounts : path, flags, mode);
}

// What a drive does when `path` is asked for its type: it can fail, or answer late or never. "statfs hold" stalls and
// "statfs 5" fails every time.
static int type_fails(const char *path) {
    if (matches("statfs", path)) {
        int failed = fault("statfs", 0), code = errno;
        hold();
        errno = code;
        if (failed && code)
            return 1;
    }
    // FLEA_FAULT_SILENT names one folder whose drive never tells its type, by whatever path it is asked.
    const char *silent = getenv("FLEA_FAULT_SILENT");
    char *asked = silent ? realpath(path, NULL) : NULL;
    if (asked && !strcmp(asked, silent)) {
        dprintf(STDERR_FILENO, "silent drive asked\n");
        hold();
    }
    free(asked);
    return 0;
}

// FLEA_FAULT_FUSE names one folder that answers with the FUSE magic, so its files settle after their close. FLEA_FAULT_SMB
// does the same for the kernel's SMB client, which stages a folder and renames it.
static void name_type(const char *path, struct statfs *out) {
    const char *smb = getenv("FLEA_FAULT_SMB");
    const char *fat = getenv("FLEA_FAULT_FAT");
    const char *folder = smb ? smb : fat ? fat : getenv("FLEA_FAULT_FUSE");
    char *real = folder ? realpath(path, NULL) : NULL;
    if (real && !strncmp(real, folder, strlen(folder)))
        out->f_type = smb ? 0xFF534D42 : fat ? 0x4D44 : 0x65735546;
    free(real);
}

int statfs(const char *path, struct statfs *out) {
    int (*next)(const char *, struct statfs *) = dlsym(RTLD_NEXT, "statfs");
    if (look_fails("statfs", path) || type_fails(path))
        return -1;
    int result = next(path, out);
    if (!result)
        name_type(path, out);
    return result;
}

int fstatfs(int fd, struct statfs *out) {
    int (*next)(int, struct statfs *) = dlsym(RTLD_NEXT, "fstatfs");
    char path[PATH_MAX];
    int named = fd_path(fd, path);
    if (named && type_fails(path))
        return -1;
    int result = next(fd, out);
    if (named && !result)
        name_type(path, out);
    return result;
}

// FLEA_FAULT_SHOWN is what an sshfs drive answers when it is asked for a link's target, one "stored=answer" to a line. An
// answer of "!13" is that errno. Every other link shows the target it was made with.
ssize_t readlink(const char *path, char *out, size_t len) {
    ssize_t (*next)(const char *, char *, size_t) = dlsym(RTLD_NEXT, "readlink");
    ssize_t stored = next(path, out, len);
    const char *drive = getenv("FLEA_FAULT_SHOWN_ON"), *line = getenv("FLEA_FAULT_SHOWN");
    if (!drive || !line || stored <= 0)
        return stored;
    char folder[PATH_MAX];
    const char *leaf = strrchr(path, '/');
    if (!leaf || leaf - path >= PATH_MAX)
        return stored;
    memcpy(folder, path, (size_t)(leaf - path));
    folder[leaf - path] = 0;
    char *real = realpath(folder, NULL);
    int here = real && !strncmp(real, drive, strlen(drive));
    free(real);
    for (; here && *line; line += strcspn(line, "\n"), line += *line == '\n') {
        size_t whole = strcspn(line, "\n");
        if (whole <= (size_t)stored || line[stored] != '=' || strncmp(line, out, (size_t)stored))
            continue;
        const char *answer = line + stored + 1;
        size_t shown = whole - (size_t)stored - 1;
        if (*answer == '!') {
            errno = atoi(answer + 1);
            return -1;
        }
        memcpy(out, answer, shown);
        return (ssize_t)shown;
    }
    return stored;
}

// The simulated sshfs server refuses hard links to the links it rewrites. This keeps a local kernel's
// link/unlink ctime updates from standing in for the server's own readback.
static int deny_link(const char *path) {
    const char *drive = getenv("FLEA_FAULT_SHOWN_ON");
    struct stat st;
    if (!drive || lstat(path, &st) || !S_ISLNK(st.st_mode))
        return 0;
    const char *leaf = strrchr(path, '/');
    if (!leaf)
        return 0;
    char *parent = strndup(path, (size_t)(leaf - path));
    char *real = parent ? realpath(parent, NULL) : NULL;
    size_t len = strlen(drive);
    int refuse = real && !strncmp(real, drive, len) && (real[len] == 0 || real[len] == '/');
    free(real);
    free(parent);
    if (refuse)
        errno = EPERM;
    return refuse;
}

int link(const char *from, const char *to) {
    int (*next)(const char *, const char *) = dlsym(RTLD_NEXT, "link");
    return deny_link(from) ? -1 : next(from, to);
}

int linkat(int from_fd, const char *from, int to_fd, const char *to, int flags) {
    int (*next)(int, const char *, int, const char *, int) = dlsym(RTLD_NEXT, "linkat");
    if ((from[0] == '/' || from_fd == AT_FDCWD) && deny_link(from))
        return -1;
    return next(from_fd, from, to_fd, to, flags);
}

// FLEA_FAULT_NOXATTR names a folder on a drive that keeps no attributes. The backend sets its own with direct system calls,
// which no library call here can stand in for, so a filter answers for the drive.
__attribute__((constructor)) static void refuse_attributes(void) {
    const char *folder = getenv("FLEA_FAULT_NOXATTR");
    if (!folder)
        return;
    struct sock_filter rules[] = {
        BPF_STMT(BPF_LD | BPF_W | BPF_ABS, offsetof(struct seccomp_data, nr)),
        BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, SYS_setxattr, 2, 0),
        BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, SYS_lsetxattr, 1, 0),
        BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, SYS_fsetxattr, 0, 1),
        BPF_STMT(BPF_RET | BPF_K, SECCOMP_RET_ERRNO | EOPNOTSUPP),
        BPF_STMT(BPF_RET | BPF_K, SECCOMP_RET_ALLOW),
    };
    struct sock_fprog program = {.len = sizeof rules / sizeof rules[0], .filter = rules};
    // The filter has to be in force before the backend starts, or the test would prove nothing.
    if (prctl(PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) || prctl(PR_SET_SECCOMP, SECCOMP_MODE_FILTER, &program)
            || !setxattr(folder, "user.flea.test", "", 0, 0) || errno != EOPNOTSUPP)
        _exit(125);
}

int close(int fd) {
    int (*next)(int) = dlsym(RTLD_NEXT, "close");
    char path[PATH_MAX];
    const char *kind = getenv("FLEA_FAULT_CALL");
    int found = kind && !strcmp(kind, "closed") && fd_path(fd, path) && matches("closed", path)
        && (fcntl(fd, F_GETFL) & O_ACCMODE) != O_RDONLY;
    const char *leaf = getenv("FLEA_FAULT_CLOSE_LEAF");
    if (found && leaf) {
        const char *base = strrchr(path, '/');
        found = base && !strcmp(base + 1, leaf);
    }
    int result = next(fd);
    return found ? fault("closed", 0) : result;
}

// One look at a path on a drive that stopped answering.
int statx(int fd, const char *restrict path, int flags, unsigned mask, struct statx *restrict out) {
    int (*next)(int, const char *, int, unsigned, struct statx *) = dlsym(RTLD_NEXT, "statx");
    // Rust probes for statx with a null path. glibc 2.34 declares it nonnull, so the check reads it through a volatile.
    const char *volatile name = path;
    if (name && *name) {
        if (at_matches("silent-mount", fd, path))
            stall("silent-mount");
        const char *ready = getenv("GIO_R17_REPORT");
        static atomic_int final_look;
        if (getenv("FLEA_FAULT_FINAL_LOOK") && ready && !access(ready, F_OK)
                && at_matches("verify-read", fd, path) && !atomic_exchange(&final_look, 1)
                && injected_errno("FLEA_FAULT_FINAL_LOOK"))
            return -1;
    }
    return next(fd, path, flags, mask, out);
}

int chmod(const char *path, mode_t mode) {
    int (*next)(const char *, mode_t) = dlsym(RTLD_NEXT, "chmod");
    const char *folder = getenv("FLEA_FAULT_FOLDER");
    const char *bits = getenv("FLEA_FAULT_FOLDER_MODE");
    char named[PATH_MAX];
    if (folder && bits && !strncmp(path, "/proc/self/fd/", 14)
            && fd_path(atoi(path + 14), named)) {
        size_t len = strlen(folder);
        if (!strncmp(named, folder, len) && !strncmp(named + len, ".flea-part-", 11)
                && !strchr(named + len, '/'))
            mode = (mode_t)strtol(bits, NULL, 8);
    }
    return next(path, mode);
}

int fchmod(int fd, mode_t mode) {
    int (*next)(int, mode_t) = dlsym(RTLD_NEXT, "fchmod");
    char path[PATH_MAX];
    if (getenv("FLEA_FAULT_CALL") && fd_path(fd, path) && matches("download-mode", path)
            && strstr(path, "/.flea-part-") && fault("download-mode", 0))
        return -1;
    return next(fd, mode);
}

int fsync(int fd) {
    int (*next)(int) = dlsym(RTLD_NEXT, "fsync");
    char path[PATH_MAX];
    if (fd_path(fd, path)) {
        if (below_env("FLEA_FAULT_BATCH_LOG", path)) {
            struct stat out;
            if (!fstat(fd, &out) && S_ISREG(out.st_mode))
                dprintf(STDERR_FILENO, "batch-fsync\n");
        }
        if (matches("file-sync", path) && fault("file-sync", 0))
            return -1;
    }
    if (getenv("FLEA_FAULT_DOWNLOAD_SYNC") && fd_path(fd, path) && strstr(path, "/.flea-part-")
            && injected_errno("FLEA_FAULT_DOWNLOAD_SYNC"))
        return -1;
    return next(fd);
}

int syncfs(int fd) {
    int (*next)(int) = dlsym(RTLD_NEXT, "syncfs");
    char path[PATH_MAX];
    if (getenv("FLEA_FAULT_BATCH_LOG") && fd_path(fd, path) && below_env("FLEA_FAULT_BATCH_LOG", path))
        dprintf(STDERR_FILENO, "batch-syncfs\n");
    return next(fd);
}

int mkdir(const char *path, mode_t mode) {
    int (*next)(const char *, mode_t) = dlsym(RTLD_NEXT, "mkdir");
    if (strstr(path, ".flea-part-") && at_matches("download-public", AT_FDCWD, path)) {
        int result = next(path, 0777);
        if (!result)
            fault("download-public", 0);
        return result;
    }
    const char *leaf = strrchr(path, '/');
    leaf = leaf ? leaf + 1 : path;
    if (!strstr(leaf, ".flea-private-"))
        return next(path, mode);
    const char *claim_parent = getenv("FLEA_FAULT_CLAIM_PARENT");
    if (getenv("FLEA_FAULT_CLAIM_MKDIR")) {
        char *full = claim_parent ? strdup(path) : NULL;
        char *name = full ? strrchr(full, '/') : NULL;
        if (name)
            *name = 0;
        char *parent = name ? realpath(full, NULL) : NULL;
        int deny = !claim_parent || (parent && !strcmp(claim_parent, parent));
        free(parent);
        free(full);
        if (deny && injected_errno("FLEA_FAULT_CLAIM_MKDIR"))
            return -1;
    }
    if (at_matches("mkdir", AT_FDCWD, path))
        return fault("mkdir", 0);
    if (at_matches("mkdir-public", AT_FDCWD, path)) {
        int result = next(path, mode);
        if (!result && chmod(path, 0777))
            _exit(125);
        if (!atomic_exchange(&reported, 1)) {
            const char message[] = "forced fault: mkdir-public resume 0\n";
            if (write(STDERR_FILENO, message, sizeof message - 1) != sizeof message - 1)
                _exit(125);
        }
        return result;
    }
    return next(path, mode);
}

// As soon as FLEA_FAULT_PUT_AFTER has its name, the file FLEA_FAULT_PUT_FROM is moved to FLEA_FAULT_PUT_TO, the way another
// program would. No signal comes between the two, so both mostly fall in one clock tick.
static void put(const char *published) {
    static atomic_int done;
    const char *after = getenv("FLEA_FAULT_PUT_AFTER");
    if (!after || strcmp(published, after) || atomic_exchange(&done, 1))
        return;
    if (rename(getenv("FLEA_FAULT_PUT_FROM"), getenv("FLEA_FAULT_PUT_TO")))
        _exit(125);
}

// A link that was just made can lose its name to another program before anyone looks at it.
int symlink(const char *target, const char *path) {
    int (*next)(const char *, const char *) = dlsym(RTLD_NEXT, "symlink");
    int result = next(target, path);
    return !result && at_matches("linked", AT_FDCWD, path) ? fault("linked", 0) : result;
}

// "removed" stops once a folder is gone.
int rmdir(const char *path) {
    int (*next)(const char *) = dlsym(RTLD_NEXT, "rmdir");
    int found = at_matches("removed", AT_FDCWD, path), result = next(path);
    return found && !result ? fault("removed", 0) : result;
}

int renameat2(int oldfd, const char *old, int newfd, const char *new, unsigned flags) {
    int (*next)(int, const char *, int, const char *, unsigned) = dlsym(RTLD_NEXT, "renameat2");
    if (at_matches("rename", newfd, new))
        return fault("rename", 0);
    if (private_path(newfd, new) && injected_errno("FLEA_FAULT_CLAIM_RENAME"))
        return -1;
    const char *return_leaf = getenv("FLEA_FAULT_CLAIM_RETURN_LEAF");
    const char *new_leaf = strrchr(new, '/');
    if ((!return_leaf || !strcmp(return_leaf, new_leaf ? new_leaf + 1 : new))
            && private_path(oldfd, old) && injected_errno("FLEA_FAULT_CLAIM_RETURN"))
        return -1;
    const char *abandon = getenv("FLEA_FAULT_ABANDON");
    size_t len = strlen(new);
    if (abandon && !strcmp(abandon, "keep-error") && len >= 5 && !strcmp(new + len - 5, "-kept")) {
        errno = EIO;
        return -1;
    }
    // Try the exchange at the root's public name, immediately before the whole tree becomes private.
    const char *swap_root = getenv("FLEA_FAULT_SWAP_ROOT");
    const char *swap_child = getenv("FLEA_FAULT_SWAP_LEAF");
    const char *old_leaf = strrchr(old, '/');
    if (swap_root && swap_child && !strcmp(swap_root, old_leaf ? old_leaf + 1 : old)
            && private_path(newfd, new)) {
        char child[PATH_MAX];
        if (snprintf(child, sizeof child, "%s/%s", old, swap_child) >= (int)sizeof child)
            _exit(125);
        swap_file(oldfd, child, swap_child);
    }
    swap_file(oldfd, old, getenv("FLEA_FAULT_SWAP_LEAF"));
    if (at_matches("undo-claim", oldfd, old))
        fault("undo-claim", 0);
    if (at_matches("recovery-wait", newfd, new)) {
        const char *release = getenv("FLEA_FAULT_RELEASE");
        fault("recovery-wait", 0);
        if (!release)
            _exit(125);
        for (int attempt = 0; access(release, F_OK); ++attempt) {
            if (attempt == 3000)
                _exit(125);
            usleep(10000);
        }
    }
    int result = next(oldfd, old, newfd, new, flags);
    if (!result) {
        put(new);
        const char *kill_claim = getenv("FLEA_FAULT_KILL_CLAIM");
        if (kill_claim && private_path(newfd, new) && at_matches(kill_claim, oldfd, old))
            fault(kill_claim, 0);
    }
    char child[PATH_MAX];
    if (!result && snprintf(child, sizeof child, "%s/one", old) < (int)sizeof child
            && at_matches("undo-tree", oldfd, child))
        fault("undo-tree", 0);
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

// FLEA_FAULT_CLEANUP is how many files of a hidden copy can still be removed before the drive fails.
static int cleanup_fails(const char *path) {
    static atomic_int gone;
    const char *left = getenv("FLEA_FAULT_CLEANUP");
    char *folder = left ? strndup(path, (size_t)(strrchr(path, '/') - path)) : NULL;
    char *real = folder ? realpath(folder, NULL) : NULL;
    int fails = real && strstr(real, "/.flea-part-") && atomic_fetch_add(&gone, 1) >= atoi(left);
    free(folder);
    free(real);
    if (fails)
        errno = EIO;
    return fails;
}

int unlink(const char *path) {
    swap_file(AT_FDCWD, path, getenv("FLEA_FAULT_SWAP_LEAF"));
    if (private_path(AT_FDCWD, path) && getenv("FLEA_FAULT_CLAIM_UNLINK")) {
        // Put enough time between the claim and return to make the ctime refresh observable.
        usleep(25000);
        if (injected_errno("FLEA_FAULT_CLAIM_UNLINK"))
            return -1;
    }
    if (path[0] == '/' && cleanup_fails(path))
        return -1;
    if (at_matches("undo-tree", AT_FDCWD, path))
        fault("undo-tree", 0);
    if (at_matches("undo-unlink", AT_FDCWD, path))
        fault("undo-unlink", 0);
    if (at_matches("undo-claim", AT_FDCWD, path))
        fault("undo-claim", 0);
    if (at_matches("unlink", AT_FDCWD, path))
        return fault("unlink", 0);
    if (at_matches("readonly-rollback", AT_FDCWD, path))
        return fault("readonly-rollback", 0);
    if (trash_payload(AT_FDCWD, path))
        return fault("trash-unlink", 0);
    int (*next)(const char *) = dlsym(RTLD_NEXT, "unlink");
    return next(path);
}

int unlinkat(int fd, const char *path, int flags) {
    if (at_matches("undo-tree", fd, path))
        fault("undo-tree", 0);
    if (at_matches("unlink", fd, path))
        return fault("unlink", 0);
    if (trash_payload(fd, path))
        return fault("trash-unlink", 0);
    int (*next)(int, const char *, int) = dlsym(RTLD_NEXT, "unlinkat");
    return next(fd, path, flags);
}
