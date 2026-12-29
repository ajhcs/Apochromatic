
/* Appended to the test disk in a private copy of the Linux desktop runner.
 * Match the exact destination. The test checks the source before releasing
 * the hold. Any subsequent rollback proceeds without another pause. */
static int hold_install(const char *operation, const char *from, const char *to) {
    char path[4096];
    int n = snprintf(path, sizeof path, "%s (install)", to);
    if (n <= 0 || n >= (int)sizeof path || !matches("hold", path)) return 0;
    note(operation, from);
    stopped(path);
    return 1;
}

/* Some filesystems reject RENAME_EXCHANGE. Preserve errno for the fallback. */
static int installed(int held, int result) {
    if (held) {
        int saved = errno;
        char code[32];
        snprintf(code, sizeof code, "%d", result == 0 ? 0 : saved);
        note("install_errno", code);
        errno = saved;
    }
    return result;
}

int rename(const char *from, const char *to) {
    int (*real)(const char *, const char *) = dlsym(RTLD_NEXT, "rename");
    int held = hold_install("rename", from, to);
    return installed(held, real(from, to));
}

int renameat2(int fromfd, const char *from, int tofd, const char *to, unsigned flags) {
    int (*real)(int, const char *, int, const char *, unsigned) = dlsym(RTLD_NEXT, "renameat2");
    int held = fromfd == AT_FDCWD && tofd == AT_FDCWD && flags == RENAME_EXCHANGE &&
               hold_install("renameat2(RENAME_EXCHANGE)", from, to);
    return installed(held, real(fromfd, from, tofd, to, flags));
}
