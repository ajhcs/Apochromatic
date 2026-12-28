/* Holds or fails fsync for chosen files, so a test decides when a save finishes.
 * $APOCHECK_DISK is a folder. While `hold` exists, an fsync of a path containing its
 * text waits. If `fail` then exists and matches, fsync returns EIO. A text that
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

int fsync(int fd) {
    static int (*real)(int);
    if (!real) real = (int (*)(int))dlsym(RTLD_NEXT, "fsync");
    char link[64], path[4096];
    snprintf(link, sizeof link, "/proc/self/fd/%d", fd);
    ssize_t n = readlink(link, path, sizeof path - 1);
    path[n > 0 ? n : 0] = 0;
    if (matches("hold", path)) {
        note("held", path);
        while (matches("hold", path)) usleep(5000);
        note("released", path);
    }
    if (matches("fail", path)) {
        note("failed", path);
        errno = EIO;
        return -1;
    }
    return real(fd);
}
