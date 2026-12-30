/* Holds or fails fsync for chosen files, so a test decides when a save finishes. The same goes for the copies the
 * kernel makes into files without a name or in the app's `editing` folder, where the private copy of a PDF is made.
 * Their paths get ` (private copy)` at the end, since only some drives give them a name.
 * $APOCHECK_DISK is a folder. While `hold` exists, an fsync of a path containing its
 * text waits. If `fail` then exists and matches, it returns EIO. A text that
 * starts with `=` has to be the whole path. Each matching
 * call adds a line to `log`. This simulates a delay. It says nothing about real disks. */
#define _GNU_SOURCE
#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

static int matches(const char *rule, const char *path) {
    char file[4096], text[256];
    const char *folder = getenv("APOCHECK_DISK");
    if (!folder) return 0;
    snprintf(file, sizeof file, "%s/%s", folder, rule);
    int fd = open(file, O_RDONLY | O_CLOEXEC);
    if (fd < 0) return 0;
    ssize_t n = read(fd, text, sizeof text - 1);
    close(fd);
    if (n <= 0) return 0;
    text[n] = 0;
    return text[0] == '=' ? !strcmp(path, text + 1) : strstr(path, text) != NULL;
}

static void note(const char *what, const char *path) {
    char file[4096], line[4200];
    snprintf(file, sizeof file, "%s/log", getenv("APOCHECK_DISK"));
    int n = snprintf(line, sizeof line, "%s %s\n", what, path);
    int fd = open(file, O_WRONLY | O_CREAT | O_APPEND | O_CLOEXEC, 0600);
    if (fd < 0) return;
    if (write(fd, line, n) != n) abort();
    close(fd);
}

static void name(int fd, char *path, size_t size) {
    char link[64];
    snprintf(link, sizeof link, "/proc/self/fd/%d", fd);
    ssize_t n = readlink(link, path, size - 1);
    path[n > 0 ? n : 0] = 0;
}

/* Waits as long as told and says whether to fail. */
static int stopped(const char *path) {
    if (matches("hold", path)) {
        note("held", path);
        while (matches("hold", path)) usleep(5000);
        note("released", path);
    }
    if (!matches("fail", path)) return 0;
    note("failed", path);
    errno = EIO;
    return 1;
}

static int stopped_copy(int fd) {
    char path[4096];
    name(fd, path, sizeof path);
    if (!strstr(path, " (deleted)") && !strstr(path, "/editing/")) return 0;
    strncat(path, " (private copy)", sizeof path - strlen(path) - 1);
    return stopped(path);
}

int fsync(int fd) {
    static int (*real)(int);
    if (!real) real = (int (*)(int))dlsym(RTLD_NEXT, "fsync");
    char path[4096];
    name(fd, path, sizeof path);
    return stopped(path) ? -1 : real(fd);
}

ssize_t copy_file_range(int in, off64_t *from, int out, off64_t *to, size_t length, unsigned flags) {
    static ssize_t (*real)(int, off64_t *, int, off64_t *, size_t, unsigned);
    if (!real) *(void **)&real = dlsym(RTLD_NEXT, "copy_file_range");
    return stopped_copy(out) ? -1 : real(in, from, out, to, length, flags);
}

ssize_t sendfile64(int out, int in, off64_t *from, size_t length) {
    static ssize_t (*real)(int, int, off64_t *, size_t);
    if (!real) *(void **)&real = dlsym(RTLD_NEXT, "sendfile64");
    return stopped_copy(out) ? -1 : real(out, in, from, length);
}
