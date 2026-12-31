// JD's LAN server requests a wildcard bind, including on port fallback.
// Narrow wildcard listeners in the local-mode JVM without changing outgoing
// connections or DNS. This is a guard for cooperative software, not a sandbox.
#define _GNU_SOURCE
#include <dlfcn.h>
#include <errno.h>
#include <netinet/in.h>

int bind(int fd, const struct sockaddr *addr, socklen_t len) {
    int (*next)(int, const struct sockaddr *, socklen_t) = dlsym(RTLD_NEXT, "bind");
    if (!next) {
        errno = EACCES;
        return -1;
    }
    if (addr && addr->sa_family == AF_INET && len == sizeof(struct sockaddr_in)) {
        struct sockaddr_in local = *(const struct sockaddr_in *)addr;
        if (local.sin_addr.s_addr == htonl(INADDR_ANY)) {
            local.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
            return next(fd, (const struct sockaddr *)&local, len);
        }
    }
    if (addr && addr->sa_family == AF_INET6 && len == sizeof(struct sockaddr_in6)) {
        struct sockaddr_in6 local = *(const struct sockaddr_in6 *)addr;
        if (IN6_IS_ADDR_UNSPECIFIED(&local.sin6_addr)) {
            local.sin6_addr = in6addr_loopback;
            return next(fd, (const struct sockaddr *)&local, len);
        }
    }
    return next(fd, addr, len);
}

// A no-exec mount can make the dynamic loader silently skip the library.
// Verify a wildcard bind in the same Java installation before starting JD.
#include <stdlib.h>
#include <unistd.h>
#include <sys/socket.h>

__attribute__((constructor))
static void verify_loopback(void) {
    if (!getenv("GJD_VERIFY_LOOPBACK")) return;
    int fd = socket(AF_INET, SOCK_STREAM, 0);
    if (fd < 0) return;
    struct sockaddr_in local = { .sin_family = AF_INET };
    socklen_t len = sizeof local;
    if (bind(fd, (struct sockaddr *)&local, len) == 0 &&
        getsockname(fd, (struct sockaddr *)&local, &len) == 0 &&
        local.sin_addr.s_addr == htonl(INADDR_LOOPBACK)) {
        const char ok[] = "GJD_LOOPBACK_OK\n";
        (void)write(STDERR_FILENO, ok, sizeof ok - 1);
    }
    close(fd);
}
