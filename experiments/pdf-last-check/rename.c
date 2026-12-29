
/* Added to the test disk in a private copy of the Linux desktop runner.
 * The destination distinguishes the final PDF rename from the stage fsync. */
int rename(const char *from, const char *to) {
    int (*real)(const char *, const char *) = dlsym(RTLD_NEXT, "rename");
    char path[4096];
    int n = snprintf(path, sizeof path, "%s (rename)", to);
    if (n > 0 && n < (int)sizeof path && stopped(path)) return -1;
    return real(from, to);
}
