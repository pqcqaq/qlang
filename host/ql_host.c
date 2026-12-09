/*
 * ql_host.c -- Qlang L0 host layer: single-file C11 implementation of the
 * Qlang host ABI v1 (host/abi/host-v1.abi), 42 symbols.
 *
 * Contract summary
 * ----------------
 * - Every symbol is defined with C linkage name == ABI name, exact parameter
 *   expansion from the .abi DSL (bytes -> (const uint8_t *, int64_t len),
 *   buf -> (uint8_t *, int64_t cap)).
 * - i64-returning functions use one error convention: >= 0 is success
 *   (fd / byte count / 0), < 0 is -errno using the POSIX value domain from the
 *   [errno] table. Win32 failures are mapped into the same domain; raw
 *   GetLastError() values never leak across the boundary.
 * - Strings and paths cross this boundary as UTF-8 + (ptr,len) and are not
 *   assumed NUL-terminated. All UTF-8 <-> UTF-16 conversion is centralized in
 *   exactly ONE helper pair (qlh__u8_to_u16 / qlh__u16_to_u8), compiled only
 *   on Win32. No other code performs encoding conversion.
 * - The host owns no Qlang object. It only reads/writes caller buffers; its
 *   own memory comes exclusively from qlh_alloc/qlh_realloc/qlh_free.
 * - File descriptors and directory handles are two separate integer
 *   namespaces (qlh_fd_* vs qlh_dir_*). fd 0/1/2 are stdin/stdout/stderr.
 * - Threads/fibers/sockets are NOT part of host-v1.abi: they belong to the L1
 *   engine (crates/ql-runtime, ABI v1.5) and must not be added here.
 * - mmio symbols are declared `bare` in the ABI. On hosted builds they exist
 *   for link/runtime parity: reads return -ENOSYS, writes are no-ops.
 *
 * Platforms: Win32 first (wide-char Win32 APIs for full-Unicode paths);
 * POSIX (Linux/macOS) in the #else branches. No external dependency, C11 only.
 * Build:   cc -std=c11 -O2 -Wall -Wextra -c host/ql_host.c
 *          (link with kernel32 on Win32; nothing extra elsewhere)
 */

/* POSIX feature surface: needed for nanosleep/clock_gettime/getcwd/stat under
 * strict -std=c11 (glibc hides POSIX 2008 declarations behind __STRICT_ANSI__),
 * and for getrandom()/CLOCK_MONOTONIC. Must precede the first system header. */
#if !defined(_WIN32)
#  ifndef _POSIX_C_SOURCE
#    define _POSIX_C_SOURCE 200809L
#  endif
#  if !defined(_DEFAULT_SOURCE) && !defined(_GNU_SOURCE)
#    define _DEFAULT_SOURCE 1
#  endif
#endif

/* ====================================================================== *
 * 0. ABI identity, includes, error domain
 * ====================================================================== */

#ifndef QLH_VERSION
#define QLH_VERSION 1
#endif

#define QLH_ABI_SYMBOL_COUNT 42

#include <stdint.h>
#include <stddef.h>
#include <stdlib.h>
#include <string.h>
#include <stdio.h> /* POSIX rename() is declared here; also used by QLH_SELFTEST */
#include <errno.h>
#include <time.h>
#include <limits.h>

#if defined(_WIN32)
#  ifndef WIN32_LEAN_AND_MEAN
#    define WIN32_LEAN_AND_MEAN 1
#  endif
#  ifndef _WIN32_WINNT
#    define _WIN32_WINNT 0x0602 /* Win8+: GetSystemTimePreciseAsFileTime */
#  endif
#  include <windows.h>
#  include <wchar.h>
#else
#  include <unistd.h>
#  include <fcntl.h>
#  include <sys/stat.h>
#  include <sys/types.h>
#  include <sys/wait.h>
#  include <dirent.h>
#  if defined(__linux__)
#    include <sys/random.h>
#  endif
#endif

/*
 * ABI errno values (single truth: the [errno] table of host-v1.abi, which is
 * the POSIX domain). All code returns these negative constants so the value
 * seen by Qlang is identical on every platform, independent of the host C
 * library's errno numbering (notably MSVC's ENAMETOOLONG/ENOSYS/ENOTEMPTY).
 */
#define QLH_EPERM       ((int64_t)-1)
#define QLH_ENOENT      ((int64_t)-2)
#define QLH_ESRCH       ((int64_t)-3)
#define QLH_EINTR       ((int64_t)-4)
#define QLH_EIO         ((int64_t)-5)
#define QLH_ENXIO       ((int64_t)-6)
#define QLH_E2BIG       ((int64_t)-7)
#define QLH_ENOEXEC     ((int64_t)-8)
#define QLH_EBADF       ((int64_t)-9)
#define QLH_ECHILD      ((int64_t)-10)
#define QLH_EAGAIN      ((int64_t)-11)
#define QLH_ENOMEM      ((int64_t)-12)
#define QLH_EACCES      ((int64_t)-13)
#define QLH_EFAULT      ((int64_t)-14)
#define QLH_EBUSY       ((int64_t)-16)
#define QLH_EEXIST      ((int64_t)-17)
#define QLH_EXDEV       ((int64_t)-18)
#define QLH_ENODEV      ((int64_t)-19)
#define QLH_ENOTDIR     ((int64_t)-20)
#define QLH_EISDIR      ((int64_t)-21)
#define QLH_EINVAL      ((int64_t)-22)
#define QLH_ENFILE      ((int64_t)-23)
#define QLH_EMFILE      ((int64_t)-24)
#define QLH_ENOTTY      ((int64_t)-25)
#define QLH_EFBIG       ((int64_t)-27)
#define QLH_ENOSPC      ((int64_t)-28)
#define QLH_ESPIPE      ((int64_t)-29)
#define QLH_EROFS       ((int64_t)-30)
#define QLH_EMLINK      ((int64_t)-31)
#define QLH_EPIPE       ((int64_t)-32)
#define QLH_EDOM        ((int64_t)-33)
#define QLH_ERANGE      ((int64_t)-34)
#define QLH_ENAMETOOLONG ((int64_t)-36)
#define QLH_ENOSYS      ((int64_t)-38)
#define QLH_ENOTEMPTY   ((int64_t)-39)
#define QLH_ELOOP       ((int64_t)-40)
#define QLH_EOVERFLOW   ((int64_t)-75)
#define QLH_ETIMEDOUT   ((int64_t)-110)

#if defined(_WIN32)
/* Map GetLastError() into the ABI errno domain. Unmapped -> EIO. */
static int64_t qlh__err_from_win32(DWORD e)
{
    switch (e) {
    case ERROR_SUCCESS:              return 0;
    case ERROR_FILE_NOT_FOUND:       /* 2  */ return QLH_ENOENT;
    case ERROR_PATH_NOT_FOUND:       /* 3  */ return QLH_ENOENT;
    case ERROR_TOO_MANY_OPEN_FILES:  /* 4  */ return QLH_EMFILE;
    case ERROR_ACCESS_DENIED:        /* 5  */ return QLH_EACCES;
    case ERROR_INVALID_HANDLE:       /* 6  */ return QLH_EBADF;
    case ERROR_NOT_ENOUGH_MEMORY:    /* 8  */ return QLH_ENOMEM;
    case ERROR_OUTOFMEMORY:          /* 14 */ return QLH_ENOMEM;
    case ERROR_INVALID_DRIVE:        /* 15 */ return QLH_ENODEV;
    case ERROR_NOT_SAME_DEVICE:      /* 17 */ return QLH_EXDEV;
    case ERROR_NO_MORE_FILES:        /* 18 */ return QLH_ENOENT;
    case ERROR_WRITE_PROTECT:        /* 19 */ return QLH_EROFS;
    case ERROR_NOT_READY:            /* 21 */ return QLH_ENODEV;
    case ERROR_BAD_COMMAND:          /* 22 */ return QLH_EINVAL;
    case ERROR_CRC:                  /* 23 */ return QLH_EIO;
    case ERROR_BAD_LENGTH:           /* 24 */ return QLH_EINVAL;
    case ERROR_SEEK:                 /* 25 */ return QLH_ESPIPE;
    case ERROR_SECTOR_NOT_FOUND:     /* 27 */ return QLH_EIO;
    case ERROR_WRITE_FAULT:          /* 29 */ return QLH_EIO;
    case ERROR_READ_FAULT:           /* 30 */ return QLH_EIO;
    case ERROR_GEN_FAILURE:          /* 31 */ return QLH_EIO;
    case ERROR_SHARING_VIOLATION:    /* 32 */ return QLH_EBUSY;
    case ERROR_LOCK_VIOLATION:       /* 33 */ return QLH_EBUSY;
    case ERROR_HANDLE_EOF:           /* 38 */ return QLH_ENOENT;
    case ERROR_HANDLE_DISK_FULL:     /* 39 */ return QLH_ENOSPC;
    case ERROR_NOT_SUPPORTED:        /* 50 */ return QLH_ENOSYS;
    case ERROR_FILE_EXISTS:          /* 80 */ return QLH_EEXIST;
    case ERROR_CANNOT_MAKE:          /* 82 */ return QLH_EPERM;
    case ERROR_INVALID_PARAMETER:    /* 87 */ return QLH_EINVAL;
    case ERROR_BROKEN_PIPE:          /* 109 */ return QLH_EPIPE;
    case ERROR_DISK_FULL:            /* 112 */ return QLH_ENOSPC;
    case ERROR_INSUFFICIENT_BUFFER:  /* 122 */ return QLH_ERANGE;
    case ERROR_INVALID_NAME:         /* 123 */ return QLH_EINVAL;
    case ERROR_DIR_NOT_EMPTY:        /* 145 */ return QLH_ENOTEMPTY;
    case ERROR_FILENAME_EXCED_RANGE: /* 206 */ return QLH_ENAMETOOLONG;
    case ERROR_TIMEOUT:              /* 1460 */ return QLH_ETIMEDOUT;
    default:                         return QLH_EIO;
    }
}

static int64_t qlh__last_winerr(void)
{
    return qlh__err_from_win32(GetLastError());
}
#else
/* POSIX: the ABI errno table is the native Linux/POSIX domain. */
static int64_t qlh__last_errno(void)
{
    return -(int64_t)errno;
}
#endif

/* ====================================================================== *
 * 1. Memory
 * ====================================================================== */

int64_t qlh_alloc(int64_t size)
{
    void *p;
    if (size <= 0) {
        return 0; /* 0 == failure; a zero-byte block has no address contract */
    }
    if ((uint64_t)size > (uint64_t)SIZE_MAX) {
        return 0;
    }
    p = malloc((size_t)size);
    return (int64_t)(intptr_t)p;
}

int64_t qlh_realloc(int64_t ptr, int64_t size)
{
    void *p;
    if (size <= 0) {
        if (ptr != 0) {
            free((void *)(intptr_t)ptr);
        }
        return 0;
    }
    if (ptr == 0) {
        return qlh_alloc(size);
    }
    if ((uint64_t)size > (uint64_t)SIZE_MAX) {
        return 0;
    }
    /* On failure the old block stays valid (C realloc semantics). */
    p = realloc((void *)(intptr_t)ptr, (size_t)size);
    return (int64_t)(intptr_t)p;
}

void qlh_free(int64_t ptr)
{
    if (ptr != 0) {
        free((void *)(intptr_t)ptr);
    }
}

int64_t qlh_memcpy(int64_t dst, int64_t src, int64_t size)
{
    if (size < 0) {
        return QLH_EINVAL;
    }
    if (size == 0) {
        return dst;
    }
    if (dst == 0 || src == 0) {
        return QLH_EFAULT;
    }
    memcpy((void *)(intptr_t)dst, (const void *)(intptr_t)src, (size_t)size);
    return dst;
}

int64_t qlh_memmove(int64_t dst, int64_t src, int64_t size)
{
    if (size < 0) {
        return QLH_EINVAL;
    }
    if (size == 0) {
        return dst;
    }
    if (dst == 0 || src == 0) {
        return QLH_EFAULT;
    }
    memmove((void *)(intptr_t)dst, (const void *)(intptr_t)src, (size_t)size);
    return dst;
}

int64_t qlh_memset(int64_t dst, int64_t byte, int64_t size)
{
    if (size < 0) {
        return QLH_EINVAL;
    }
    if (size == 0) {
        return dst;
    }
    if (dst == 0) {
        return QLH_EFAULT;
    }
    memset((void *)(intptr_t)dst, (int)(byte & 0xFF), (size_t)size);
    return dst;
}

/* ====================================================================== *
 * 2. String / buffer primitives (internal, not part of the ABI)
 * ====================================================================== */

/*
 * Copy n bytes into a caller buffer of cap bytes. Returns n on success and
 * NUL-terminates when there is spare room (never counted in the result).
 * -ERANGE means "cap too small"; -EFAULT means a NULL buffer with n > 0.
 */
static int64_t qlh__copy_out(const uint8_t *src, int64_t n, uint8_t *out, int64_t cap)
{
    if (n < 0 || cap < 0) {
        return QLH_EINVAL;
    }
    if (n > cap) {
        return QLH_ERANGE;
    }
    if (out == NULL) {
        return (n == 0) ? 0 : QLH_EFAULT;
    }
    if (n > 0) {
        if (src == NULL) {
            return QLH_EFAULT;
        }
        memcpy(out, src, (size_t)n);
    }
    if (n < cap) {
        out[n] = 0;
    }
    return n;
}

#if defined(_WIN32)
/* ---------------------------------------------------------------------- *
 * THE UTF-16 CONVERSION PAIR. This is the only UTF-8/UTF-16 conversion code
 * in the file; every Win32 path, environment string, argv entry and directory
 * entry goes through these two functions.
 * ---------------------------------------------------------------------- */

/* UTF-8 (ptr,len) -> NUL-terminated wide string allocated with qlh_alloc.
 * Returns NULL for invalid input, embedded NUL, overflow or OOM. */
static wchar_t *qlh__u8_to_u16(const uint8_t *s, int64_t n)
{
    int wlen;
    wchar_t *w;
    int64_t i;

    if (s == NULL || n < 0 || n > (int64_t)INT_MAX) {
        return NULL;
    }
    for (i = 0; i < n; i++) {
        if (s[i] == 0) {
            return NULL; /* embedded NUL: not a valid path/argument */
        }
    }
    if (n == 0) {
        w = (wchar_t *)qlh_alloc((int64_t)sizeof(wchar_t));
        if (w != NULL) {
            w[0] = L'\0';
        }
        return w;
    }
    wlen = MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS,
                               (const char *)s, (int)n, NULL, 0);
    if (wlen <= 0) {
        return NULL; /* invalid UTF-8 */
    }
    w = (wchar_t *)qlh_alloc(((int64_t)wlen + 1) * (int64_t)sizeof(wchar_t));
    if (w == NULL) {
        return NULL;
    }
    if (MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS,
                            (const char *)s, (int)n, w, wlen) != wlen) {
        qlh_free((int64_t)(intptr_t)w);
        return NULL;
    }
    w[wlen] = L'\0';
    return w;
}

/* NUL-terminated wide string -> UTF-8 into caller buffer (NUL-terminated when
 * cap allows). Returns byte count, -ERANGE, -EFAULT or -EINVAL. */
static int64_t qlh__u16_to_u8(const wchar_t *w, uint8_t *out, int64_t cap)
{
    size_t wl;
    int need;

    if (w == NULL) {
        return QLH_EINVAL;
    }
    if (cap < 0 || (out == NULL && cap > 0)) {
        return QLH_EFAULT;
    }
    wl = wcslen(w);
    if (wl > (size_t)INT_MAX) {
        return QLH_EOVERFLOW;
    }
    need = WideCharToMultiByte(CP_UTF8, 0, w, (int)wl, NULL, 0, NULL, NULL);
    if (need < 0) {
        return QLH_EINVAL;
    }
    if ((int64_t)need > cap) {
        return QLH_ERANGE; /* caller retries with a larger buffer */
    }
    if (need > 0) {
        if (WideCharToMultiByte(CP_UTF8, 0, w, (int)wl,
                                (char *)out, need, NULL, NULL) != need) {
            return QLH_EIO;
        }
    }
    if ((int64_t)need < cap) {
        out[need] = 0;
    }
    return (int64_t)need;
}
#else
/* POSIX: paths/strings are already UTF-8 bytes; only NUL termination is
 * needed on the C side. No encoding conversion exists in this file. */
static char *qlh__u8_to_cstr(const uint8_t *s, int64_t n)
{
    char *p;
    int64_t i;

    if (s == NULL || n < 0 || n > (int64_t)SIZE_MAX - 1) {
        return NULL;
    }
    for (i = 0; i < n; i++) {
        if (s[i] == 0) {
            return NULL;
        }
    }
    p = (char *)qlh_alloc(n + 1);
    if (p == NULL) {
        return NULL;
    }
    if (n > 0) {
        memcpy(p, s, (size_t)n);
    }
    p[n] = '\0';
    return p;
}

static void qlh__cstr_free(char *p)
{
    qlh_free((int64_t)(intptr_t)p);
}
#endif /* _WIN32 */

/* ====================================================================== *
 * 3. File descriptors / byte streams (qlh_fd_*)
 * ====================================================================== */

#if defined(_WIN32)
/*
 * Win32 keeps a small fd table so that the ABI can use POSIX-looking small
 * integers while the OS works with HANDLEs. Slots 0..2 are reserved for the
 * standard streams (mapped straight to GetStdHandle); dynamic slots start at
 * QLH_FD_BASE. Files and directories use distinct namespaces so a handle can
 * never be closed through the wrong API.
 */
#define QLH_FD_BASE 3
#define QLH_FD_SLOTS 256

typedef struct {
    HANDLE h;
    int used;
    int append;
} qlh__fd_slot;

static qlh__fd_slot qlh__fd_table[QLH_FD_SLOTS];

static HANDLE qlh__fd_std_handle(int64_t fd)
{
    switch (fd) {
    case 0:  return GetStdHandle(STD_INPUT_HANDLE);
    case 1:  return GetStdHandle(STD_OUTPUT_HANDLE);
    case 2:  return GetStdHandle(STD_ERROR_HANDLE);
    default: return INVALID_HANDLE_VALUE;
    }
}

static qlh__fd_slot *qlh__fd_slot_of(int64_t fd)
{
    qlh__fd_slot *slot;
    if (fd < QLH_FD_BASE || fd >= QLH_FD_BASE + QLH_FD_SLOTS) {
        return NULL;
    }
    slot = &qlh__fd_table[fd - QLH_FD_BASE];
    return slot->used ? slot : NULL;
}
#endif /* _WIN32 */

int64_t qlh_fd_open(const uint8_t *path, int64_t path_len, int64_t flags)
{
    if (path == NULL || path_len <= 0) {
        return QLH_EINVAL;
    }
#if defined(_WIN32)
    {
        DWORD access;
        DWORD creation;
        HANDLE h;
        wchar_t *wp;
        int64_t i;

        switch (flags) {
        case 0: access = GENERIC_READ;                creation = OPEN_EXISTING; break;
        case 1: access = GENERIC_WRITE;               creation = CREATE_ALWAYS; break;
        case 2: access = GENERIC_READ | GENERIC_WRITE; creation = OPEN_ALWAYS;  break;
        case 3: access = GENERIC_WRITE;               creation = OPEN_ALWAYS;  break;
        default: return QLH_EINVAL;
        }
        wp = qlh__u8_to_u16(path, path_len);
        if (wp == NULL) {
            return QLH_EINVAL;
        }
        h = CreateFileW(wp, access,
                        FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                        NULL, creation, FILE_ATTRIBUTE_NORMAL, NULL);
        qlh_free((int64_t)(intptr_t)wp);
        if (h == INVALID_HANDLE_VALUE) {
            return qlh__last_winerr();
        }
        for (i = 0; i < QLH_FD_SLOTS; i++) {
            if (!qlh__fd_table[i].used) {
                qlh__fd_table[i].used = 1;
                qlh__fd_table[i].h = h;
                qlh__fd_table[i].append = (flags == 3);
                return i + QLH_FD_BASE;
            }
        }
        CloseHandle(h);
        return QLH_EMFILE;
    }
#else
    {
        int oflags;
        int fd;
        char *p;

        switch (flags) {
        case 0: oflags = O_RDONLY;                                   break;
        case 1: oflags = O_WRONLY | O_CREAT | O_TRUNC;               break;
        case 2: oflags = O_RDWR | O_CREAT;                           break;
        case 3: oflags = O_WRONLY | O_CREAT | O_APPEND;              break;
        default: return QLH_EINVAL;
        }
        p = qlh__u8_to_cstr(path, path_len);
        if (p == NULL) {
            return QLH_EINVAL;
        }
        do {
            fd = open(p, oflags, (mode_t)0666);
        } while (fd < 0 && errno == EINTR);
        qlh__cstr_free(p);
        return (fd < 0) ? qlh__last_errno() : (int64_t)fd;
    }
#endif
}

int64_t qlh_fd_read(int64_t fd, uint8_t *out, int64_t out_cap)
{
    if (out_cap < 0 || (out == NULL && out_cap > 0)) {
        return QLH_EFAULT;
    }
    if (out_cap == 0) {
        return 0;
    }
#if defined(_WIN32)
    {
        HANDLE h;
        int64_t total = 0;

        if (fd >= 0 && fd < 3) {
            h = qlh__fd_std_handle(fd);
        } else {
            qlh__fd_slot *slot = qlh__fd_slot_of(fd);
            if (slot == NULL) {
                return QLH_EBADF;
            }
            h = slot->h;
        }
        if (h == NULL || h == INVALID_HANDLE_VALUE) {
            return QLH_EBADF;
        }
        while (total < out_cap) {
            int64_t left = out_cap - total;
            DWORD want = (left > (int64_t)0x40000000) ? (DWORD)0x40000000 : (DWORD)left;
            DWORD got = 0;
            if (!ReadFile(h, out + total, want, &got, NULL)) {
                DWORD e = GetLastError();
                if (total > 0) {
                    break;
                }
                if (e == ERROR_BROKEN_PIPE || e == ERROR_HANDLE_EOF) {
                    return 0; /* EOF on a pipe/file */
                }
                return qlh__err_from_win32(e);
            }
            if (got == 0) {
                break;
            }
            total += (int64_t)got;
            if (got < want) {
                break; /* short read == no more data ready */
            }
        }
        return total;
    }
#else
    {
        int64_t total = 0;
        while (total < out_cap) {
            ssize_t n;
            int64_t want = out_cap - total;
            do {
                n = read((int)fd, out + total, (size_t)want);
            } while (n < 0 && errno == EINTR);
            if (n < 0) {
                if (total > 0) {
                    break;
                }
                return qlh__last_errno();
            }
            if (n == 0) {
                break;
            }
            total += (int64_t)n;
            if ((int64_t)n < want) {
                break; /* short read: no more data ready */
            }
        }
        return total;
    }
#endif
}

int64_t qlh_fd_write(int64_t fd, const uint8_t *data, int64_t data_len)
{
    if (data_len < 0 || (data == NULL && data_len > 0)) {
        return QLH_EFAULT;
    }
    if (data_len == 0) {
        return 0;
    }
#if defined(_WIN32)
    {
        HANDLE h;
        int append = 0;
        int64_t total = 0;

        if (fd >= 0 && fd < 3) {
            h = qlh__fd_std_handle(fd);
        } else {
            qlh__fd_slot *slot = qlh__fd_slot_of(fd);
            if (slot == NULL) {
                return QLH_EBADF;
            }
            h = slot->h;
            append = slot->append;
        }
        if (h == NULL || h == INVALID_HANDLE_VALUE) {
            return QLH_EBADF;
        }
        if (append) {
            LARGE_INTEGER zero;
            zero.QuadPart = 0;
            (void)SetFilePointerEx(h, zero, NULL, FILE_END);
        }
        while (total < data_len) {
            int64_t left = data_len - total;
            DWORD want = (left > (int64_t)0x40000000) ? (DWORD)0x40000000 : (DWORD)left;
            DWORD wrote = 0;
            if (!WriteFile(h, data + total, want, &wrote, NULL)) {
                if (total > 0) {
                    break;
                }
                return qlh__last_winerr();
            }
            if (wrote == 0) {
                break;
            }
            total += (int64_t)wrote;
        }
        return total;
    }
#else
    {
        int64_t total = 0;
        while (total < data_len) {
            ssize_t n;
            do {
                n = write((int)fd, data + total, (size_t)(data_len - total));
            } while (n < 0 && errno == EINTR);
            if (n < 0) {
                if (total > 0) {
                    break;
                }
                return qlh__last_errno();
            }
            if (n == 0) {
                break;
            }
            total += (int64_t)n;
        }
        return total;
    }
#endif
}

int64_t qlh_fd_close(int64_t fd)
{
#if defined(_WIN32)
    qlh__fd_slot *slot;
    if (fd >= 0 && fd < 3) {
        return 0; /* never close the process standard streams on Win32 */
    }
    slot = qlh__fd_slot_of(fd);
    if (slot == NULL) {
        return QLH_EBADF;
    }
    (void)CloseHandle(slot->h);
    slot->used = 0;
    slot->h = NULL;
    slot->append = 0;
    return 0;
#else
    int rc;
    if (fd < 0) {
        return QLH_EBADF;
    }
    do {
        rc = close((int)fd);
    } while (rc < 0 && errno == EINTR);
    return (rc < 0) ? qlh__last_errno() : 0;
#endif
}

int64_t qlh_fd_seek(int64_t fd, int64_t offset, int64_t whence)
{
#if defined(_WIN32)
    HANDLE h;
    LARGE_INTEGER li;
    LARGE_INTEGER newpos;
    DWORD method;

    switch (whence) {
    case 0: method = FILE_BEGIN;   break;
    case 1: method = FILE_CURRENT; break;
    case 2: method = FILE_END;     break;
    default: return QLH_EINVAL;
    }
    if (fd >= 0 && fd < 3) {
        h = qlh__fd_std_handle(fd);
    } else {
        qlh__fd_slot *slot = qlh__fd_slot_of(fd);
        if (slot == NULL) {
            return QLH_EBADF;
        }
        h = slot->h;
    }
    if (h == NULL || h == INVALID_HANDLE_VALUE) {
        return QLH_EBADF;
    }
    li.QuadPart = offset;
    if (!SetFilePointerEx(h, li, &newpos, method)) {
        return qlh__last_winerr();
    }
    if (newpos.QuadPart < 0) {
        return QLH_EINVAL;
    }
    return (int64_t)newpos.QuadPart;
#else
    off_t rc;
    int w;

    switch (whence) {
    case 0: w = SEEK_SET; break;
    case 1: w = SEEK_CUR; break;
    case 2: w = SEEK_END; break;
    default: return QLH_EINVAL;
    }
    if (fd < 0) {
        return QLH_EBADF;
    }
    rc = lseek((int)fd, (off_t)offset, w);
    return (rc < 0) ? qlh__last_errno() : (int64_t)rc;
#endif
}

int64_t qlh_fd_tell(int64_t fd)
{
    return qlh_fd_seek(fd, 0, 1);
}

int64_t qlh_fd_sync(int64_t fd)
{
#if defined(_WIN32)
    HANDLE h;
    if (fd >= 0 && fd < 3) {
        h = qlh__fd_std_handle(fd);
    } else {
        qlh__fd_slot *slot = qlh__fd_slot_of(fd);
        if (slot == NULL) {
            return QLH_EBADF;
        }
        h = slot->h;
    }
    if (h == NULL || h == INVALID_HANDLE_VALUE) {
        return QLH_EBADF;
    }
    return FlushFileBuffers(h) ? 0 : qlh__last_winerr();
#else
    int rc;
    if (fd < 0) {
        return QLH_EBADF;
    }
    do {
        rc = fsync((int)fd);
    } while (rc < 0 && errno == EINTR);
    return (rc < 0) ? qlh__last_errno() : 0;
#endif
}

int64_t qlh_fd_truncate(int64_t fd, int64_t size)
{
    if (size < 0) {
        return QLH_EINVAL;
    }
#if defined(_WIN32)
    {
        HANDLE h;
        LARGE_INTEGER li;
        LARGE_INTEGER cur;
        LARGE_INTEGER zero;

        if (fd >= 0 && fd < 3) {
            return QLH_EINVAL;
        }
        {
            qlh__fd_slot *slot = qlh__fd_slot_of(fd);
            if (slot == NULL) {
                return QLH_EBADF;
            }
            h = slot->h;
        }
        zero.QuadPart = 0;
        if (!SetFilePointerEx(h, zero, &cur, FILE_CURRENT)) {
            return qlh__last_winerr();
        }
        li.QuadPart = size;
        if (!SetFilePointerEx(h, li, NULL, FILE_BEGIN)) {
            return qlh__last_winerr();
        }
        if (!SetEndOfFile(h)) {
            int64_t e = qlh__last_winerr();
            (void)SetFilePointerEx(h, cur, NULL, FILE_BEGIN);
            return e;
        }
        (void)SetFilePointerEx(h, cur, NULL, FILE_BEGIN);
        return 0;
    }
#else
    if (fd < 0) {
        return QLH_EBADF;
    }
    if (ftruncate((int)fd, (off_t)size) != 0) {
        return qlh__last_errno();
    }
    return 0;
#endif
}

/* ====================================================================== *
 * 4. Console (qlh_console_write)
 * ====================================================================== */

int64_t qlh_console_write(int64_t fd, const uint8_t *data, int64_t data_len)
{
    if (fd < 0 || fd > 2) {
        return QLH_EBADF;
    }
    return qlh_fd_write(fd, data, data_len);
}

/* ====================================================================== *
 * 5. Path metadata (qlh_stat_*)
 * ====================================================================== */

#if defined(_WIN32)
/* Fetch Win32 file attributes for a UTF-8 path. 0 / -errno. */
static int64_t qlh__win32_attrs(const uint8_t *path, int64_t path_len,
                                WIN32_FILE_ATTRIBUTE_DATA *ad)
{
    wchar_t *wp;
    BOOL ok;

    if (path == NULL || path_len <= 0) {
        return QLH_EINVAL;
    }
    wp = qlh__u8_to_u16(path, path_len);
    if (wp == NULL) {
        return QLH_EINVAL;
    }
    ok = GetFileAttributesExW(wp, GetFileExInfoStandard, ad);
    qlh_free((int64_t)(intptr_t)wp);
    return ok ? 0 : qlh__last_winerr();
}

static int64_t qlh__filetime_to_unix_ns(const FILETIME *ft)
{
    /* 100ns ticks since 1601-01-01 -> ns since 1970-01-01 */
    const int64_t epoch_diff_100ns = INT64_C(116444736000000000);
    int64_t ticks = (int64_t)(((uint64_t)ft->dwHighDateTime << 32) |
                              (uint64_t)ft->dwLowDateTime);
    if (ticks < epoch_diff_100ns) {
        return 0; /* pre-1970 timestamps clamp to the Unix epoch */
    }
    return (ticks - epoch_diff_100ns) * INT64_C(100);
}
#else
/* stat() a UTF-8 path. 0 / -errno. */
static int64_t qlh__posix_stat(const uint8_t *path, int64_t path_len, struct stat *st)
{
    char *p;
    int rc;

    if (path == NULL || path_len <= 0) {
        return QLH_EINVAL;
    }
    p = qlh__u8_to_cstr(path, path_len);
    if (p == NULL) {
        return QLH_EINVAL;
    }
    do {
        rc = stat(p, st);
    } while (rc != 0 && errno == EINTR);
    qlh__cstr_free(p);
    return (rc != 0) ? qlh__last_errno() : 0;
}
#endif

int64_t qlh_stat_size(const uint8_t *path, int64_t path_len)
{
#if defined(_WIN32)
    WIN32_FILE_ATTRIBUTE_DATA ad;
    int64_t rc = qlh__win32_attrs(path, path_len, &ad);
    uint64_t size;
    if (rc < 0) {
        return rc;
    }
    if ((ad.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY) != 0) {
        return QLH_EISDIR;
    }
    size = ((uint64_t)ad.nFileSizeHigh << 32) | (uint64_t)ad.nFileSizeLow;
    if (size > (uint64_t)INT64_MAX) {
        return QLH_EOVERFLOW;
    }
    return (int64_t)size;
#else
    struct stat st;
    int64_t rc = qlh__posix_stat(path, path_len, &st);
    if (rc < 0) {
        return rc;
    }
    if (S_ISDIR(st.st_mode)) {
        return QLH_EISDIR;
    }
    if (!S_ISREG(st.st_mode)) {
        return QLH_EINVAL;
    }
    if ((uint64_t)st.st_size > (uint64_t)INT64_MAX) {
        return QLH_EOVERFLOW;
    }
    return (int64_t)st.st_size;
#endif
}

int64_t qlh_stat_kind(const uint8_t *path, int64_t path_len)
{
#if defined(_WIN32)
    WIN32_FILE_ATTRIBUTE_DATA ad;
    int64_t rc = qlh__win32_attrs(path, path_len, &ad);
    if (rc < 0) {
        return rc;
    }
    if ((ad.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY) != 0) {
        return 1;
    }
    if ((ad.dwFileAttributes & FILE_ATTRIBUTE_DEVICE) != 0) {
        return 2;
    }
    return 0;
#else
    struct stat st;
    int64_t rc = qlh__posix_stat(path, path_len, &st);
    if (rc < 0) {
        return rc;
    }
    if (S_ISDIR(st.st_mode)) {
        return 1;
    }
    if (S_ISREG(st.st_mode)) {
        return 0;
    }
    return 2;
#endif
}

int64_t qlh_stat_mtime_ns(const uint8_t *path, int64_t path_len)
{
#if defined(_WIN32)
    WIN32_FILE_ATTRIBUTE_DATA ad;
    int64_t rc = qlh__win32_attrs(path, path_len, &ad);
    if (rc < 0) {
        return rc;
    }
    return qlh__filetime_to_unix_ns(&ad.ftLastWriteTime);
#else
    struct stat st;
    int64_t rc = qlh__posix_stat(path, path_len, &st);
    if (rc < 0) {
        return rc;
    }
    if (st.st_mtim.tv_sec > (INT64_MAX / INT64_C(1000000000))) {
        return QLH_EOVERFLOW;
    }
    return (int64_t)st.st_mtim.tv_sec * INT64_C(1000000000) +
           (int64_t)st.st_mtim.tv_nsec;
#endif
}

/* ====================================================================== *
 * 6. Directory iteration (qlh_dir_*)
 *
 * Directory handles live in their own namespace, disjoint from qlh_fd_*
 * descriptors. "." and ".." are skipped; qlh_dir_next returns the UTF-8 name
 * bytes (no NUL required by the ABI, but one is written when cap allows).
 * ====================================================================== */

#if defined(_WIN32)
#define QLH_DIR_TAG   ((int64_t)0x40000000)
#define QLH_DIR_SLOTS 64

typedef struct {
    HANDLE h;
    WIN32_FIND_DATAW data;
    int first;
    int used;
} qlh__dir_slot;

static qlh__dir_slot qlh__dir_table[QLH_DIR_SLOTS];

static qlh__dir_slot *qlh__dir_slot_of(int64_t handle)
{
    int64_t idx;
    if (handle < QLH_DIR_TAG || handle >= QLH_DIR_TAG + QLH_DIR_SLOTS) {
        return NULL;
    }
    idx = handle - QLH_DIR_TAG;
    return qlh__dir_table[idx].used ? &qlh__dir_table[idx] : NULL;
}
#endif

int64_t qlh_dir_open(const uint8_t *path, int64_t path_len)
{
    if (path == NULL || path_len <= 0) {
        return QLH_EINVAL;
    }
#if defined(_WIN32)
    {
        wchar_t *wp;
        wchar_t *pattern;
        size_t wl;
        int64_t i;
        HANDLE h;
        WIN32_FIND_DATAW data;

        wp = qlh__u8_to_u16(path, path_len);
        if (wp == NULL) {
            return QLH_EINVAL;
        }
        wl = wcslen(wp);
        pattern = (wchar_t *)qlh_alloc(((int64_t)wl + 3) * (int64_t)sizeof(wchar_t));
        if (pattern == NULL) {
            qlh_free((int64_t)(intptr_t)wp);
            return QLH_ENOMEM;
        }
        memcpy(pattern, wp, wl * sizeof(wchar_t));
        if (wl == 0 || (wp[wl - 1] != L'\\' && wp[wl - 1] != L'/')) {
            pattern[wl] = L'\\';
            pattern[wl + 1] = L'*';
            pattern[wl + 2] = L'\0';
        } else {
            pattern[wl] = L'*';
            pattern[wl + 1] = L'\0';
        }
        qlh_free((int64_t)(intptr_t)wp);
        h = FindFirstFileW(pattern, &data);
        qlh_free((int64_t)(intptr_t)pattern);
        if (h == INVALID_HANDLE_VALUE) {
            return qlh__last_winerr();
        }
        for (i = 0; i < QLH_DIR_SLOTS; i++) {
            if (!qlh__dir_table[i].used) {
                qlh__dir_table[i].used = 1;
                qlh__dir_table[i].h = h;
                qlh__dir_table[i].data = data;
                qlh__dir_table[i].first = 1;
                return QLH_DIR_TAG + i;
            }
        }
        FindClose(h);
        return QLH_EMFILE;
    }
#else
    {
        char *p;
        DIR *d;

        p = qlh__u8_to_cstr(path, path_len);
        if (p == NULL) {
            return QLH_EINVAL;
        }
        d = opendir(p);
        qlh__cstr_free(p);
        if (d == NULL) {
            return qlh__last_errno();
        }
        return (int64_t)(intptr_t)d;
    }
#endif
}

int64_t qlh_dir_next(int64_t handle, uint8_t *out, int64_t out_cap)
{
    if (out_cap < 0 || (out == NULL && out_cap > 0)) {
        return QLH_EFAULT;
    }
#if defined(_WIN32)
    {
        qlh__dir_slot *slot = qlh__dir_slot_of(handle);
        if (slot == NULL) {
            return QLH_EBADF;
        }
        for (;;) {
            BOOL ok;
            if (slot->first) {
                slot->first = 0;
                ok = TRUE; /* data came from FindFirstFileW */
            } else {
                ok = FindNextFileW(slot->h, &slot->data);
            }
            if (!ok) {
                DWORD e = GetLastError();
                if (e == ERROR_NO_MORE_FILES) {
                    return 0;
                }
                return qlh__err_from_win32(e);
            }
            if (wcscmp(slot->data.cFileName, L".") == 0 ||
                wcscmp(slot->data.cFileName, L"..") == 0) {
                continue;
            }
            return qlh__u16_to_u8(slot->data.cFileName, out, out_cap);
        }
    }
#else
    {
        DIR *d = (DIR *)(intptr_t)handle;
        if (d == NULL) {
            return QLH_EBADF;
        }
        for (;;) {
            struct dirent *ent;
            errno = 0;
            ent = readdir(d);
            if (ent == NULL) {
                return (errno != 0) ? -(int64_t)errno : 0;
            }
            if (strcmp(ent->d_name, ".") == 0 || strcmp(ent->d_name, "..") == 0) {
                continue;
            }
            return qlh__copy_out((const uint8_t *)ent->d_name,
                                 (int64_t)strlen(ent->d_name), out, out_cap);
        }
    }
#endif
}

int64_t qlh_dir_close(int64_t handle)
{
#if defined(_WIN32)
    qlh__dir_slot *slot = qlh__dir_slot_of(handle);
    if (slot == NULL) {
        return QLH_EBADF;
    }
    (void)FindClose(slot->h);
    slot->used = 0;
    slot->h = NULL;
    slot->first = 0;
    return 0;
#else
    DIR *d = (DIR *)(intptr_t)handle;
    if (d == NULL) {
        return QLH_EBADF;
    }
    if (closedir(d) != 0) {
        return qlh__last_errno();
    }
    return 0;
#endif
}

/* ====================================================================== *
 * 7. Filesystem mutation (qlh_remove / rename / mkdir / rmdir)
 *    and working directory (qlh_getcwd / qlh_chdir)
 * ====================================================================== */

int64_t qlh_remove(const uint8_t *path, int64_t path_len)
{
    if (path == NULL || path_len <= 0) {
        return QLH_EINVAL;
    }
#if defined(_WIN32)
    {
        wchar_t *wp = qlh__u8_to_u16(path, path_len);
        BOOL ok;
        if (wp == NULL) {
            return QLH_EINVAL;
        }
        ok = DeleteFileW(wp);
        if (!ok) {
            DWORD e = GetLastError();
            qlh_free((int64_t)(intptr_t)wp);
            return qlh__err_from_win32(e);
        }
        qlh_free((int64_t)(intptr_t)wp);
        return 0;
    }
#else
    {
        char *p = qlh__u8_to_cstr(path, path_len);
        int rc;
        if (p == NULL) {
            return QLH_EINVAL;
        }
        do {
            rc = unlink(p);
        } while (rc != 0 && errno == EINTR);
        qlh__cstr_free(p);
        return (rc != 0) ? qlh__last_errno() : 0;
    }
#endif
}

int64_t qlh_rename(const uint8_t *from, int64_t from_len,
                   const uint8_t *to, int64_t to_len)
{
    if (from == NULL || from_len <= 0 || to == NULL || to_len <= 0) {
        return QLH_EINVAL;
    }
#if defined(_WIN32)
    {
        wchar_t *wf = qlh__u8_to_u16(from, from_len);
        wchar_t *wt = qlh__u8_to_u16(to, to_len);
        BOOL ok;
        if (wf == NULL || wt == NULL) {
            if (wf != NULL) {
                qlh_free((int64_t)(intptr_t)wf);
            }
            if (wt != NULL) {
                qlh_free((int64_t)(intptr_t)wt);
            }
            return QLH_EINVAL;
        }
        /* No MOVEFILE_COPY_ALLOWED: cross-volume moves fail with EXDEV,
         * matching POSIX rename() semantics. */
        ok = MoveFileExW(wf, wt, MOVEFILE_REPLACE_EXISTING);
        if (!ok) {
            DWORD e = GetLastError();
            qlh_free((int64_t)(intptr_t)wf);
            qlh_free((int64_t)(intptr_t)wt);
            return qlh__err_from_win32(e);
        }
        qlh_free((int64_t)(intptr_t)wf);
        qlh_free((int64_t)(intptr_t)wt);
        return 0;
    }
#else
    {
        char *pf = qlh__u8_to_cstr(from, from_len);
        char *pt = qlh__u8_to_cstr(to, to_len);
        int rc;
        if (pf == NULL || pt == NULL) {
            if (pf != NULL) {
                qlh__cstr_free(pf);
            }
            if (pt != NULL) {
                qlh__cstr_free(pt);
            }
            return QLH_EINVAL;
        }
        rc = rename(pf, pt);
        qlh__cstr_free(pf);
        qlh__cstr_free(pt);
        return (rc != 0) ? qlh__last_errno() : 0;
    }
#endif
}

int64_t qlh_mkdir(const uint8_t *path, int64_t path_len)
{
    if (path == NULL || path_len <= 0) {
        return QLH_EINVAL;
    }
#if defined(_WIN32)
    {
        wchar_t *wp = qlh__u8_to_u16(path, path_len);
        BOOL ok;
        if (wp == NULL) {
            return QLH_EINVAL;
        }
        ok = CreateDirectoryW(wp, NULL);
        if (!ok) {
            DWORD e = GetLastError();
            qlh_free((int64_t)(intptr_t)wp);
            return qlh__err_from_win32(e);
        }
        qlh_free((int64_t)(intptr_t)wp);
        return 0;
    }
#else
    {
        char *p = qlh__u8_to_cstr(path, path_len);
        int rc;
        if (p == NULL) {
            return QLH_EINVAL;
        }
        do {
            rc = mkdir(p, (mode_t)0777);
        } while (rc != 0 && errno == EINTR);
        qlh__cstr_free(p);
        return (rc != 0) ? qlh__last_errno() : 0;
    }
#endif
}

int64_t qlh_rmdir(const uint8_t *path, int64_t path_len)
{
    if (path == NULL || path_len <= 0) {
        return QLH_EINVAL;
    }
#if defined(_WIN32)
    {
        wchar_t *wp = qlh__u8_to_u16(path, path_len);
        BOOL ok;
        if (wp == NULL) {
            return QLH_EINVAL;
        }
        ok = RemoveDirectoryW(wp);
        if (!ok) {
            DWORD e = GetLastError();
            qlh_free((int64_t)(intptr_t)wp);
            return qlh__err_from_win32(e);
        }
        qlh_free((int64_t)(intptr_t)wp);
        return 0;
    }
#else
    {
        char *p = qlh__u8_to_cstr(path, path_len);
        int rc;
        if (p == NULL) {
            return QLH_EINVAL;
        }
        do {
            rc = rmdir(p);
        } while (rc != 0 && errno == EINTR);
        qlh__cstr_free(p);
        return (rc != 0) ? qlh__last_errno() : 0;
    }
#endif
}

int64_t qlh_getcwd(uint8_t *out, int64_t out_cap)
{
    if (out_cap <= 0 || out == NULL) {
        return QLH_EINVAL;
    }
#if defined(_WIN32)
    {
        DWORD need = GetCurrentDirectoryW(0, NULL);
        wchar_t *wbuf;
        int64_t rc;

        if (need == 0) {
            return qlh__last_winerr();
        }
        wbuf = (wchar_t *)qlh_alloc(((int64_t)need + 1) * (int64_t)sizeof(wchar_t));
        if (wbuf == NULL) {
            return QLH_ENOMEM;
        }
        if (GetCurrentDirectoryW(need + 1, wbuf) == 0) {
            int64_t e = qlh__last_winerr();
            qlh_free((int64_t)(intptr_t)wbuf);
            return e;
        }
        rc = qlh__u16_to_u8(wbuf, out, out_cap);
        qlh_free((int64_t)(intptr_t)wbuf);
        if (rc >= 0 && rc == out_cap) {
            return QLH_ERANGE; /* no room for the trailing NUL */
        }
        return rc;
    }
#else
    {
        char *buf = (char *)qlh_alloc(out_cap + 1);
        int64_t len;
        if (buf == NULL) {
            return QLH_ENOMEM;
        }
        if (getcwd(buf, (size_t)out_cap + 1) == NULL) {
            int64_t e = qlh__last_errno();
            qlh_free((int64_t)(intptr_t)buf);
            return e;
        }
        len = (int64_t)strlen(buf);
        if (len >= out_cap) {
            qlh_free((int64_t)(intptr_t)buf);
            return QLH_ERANGE;
        }
        memcpy(out, buf, (size_t)len);
        out[len] = 0;
        qlh_free((int64_t)(intptr_t)buf);
        return len;
    }
#endif
}

int64_t qlh_chdir(const uint8_t *path, int64_t path_len)
{
    if (path == NULL || path_len <= 0) {
        return QLH_EINVAL;
    }
#if defined(_WIN32)
    {
        wchar_t *wp = qlh__u8_to_u16(path, path_len);
        BOOL ok;
        if (wp == NULL) {
            return QLH_EINVAL;
        }
        ok = SetCurrentDirectoryW(wp);
        if (!ok) {
            DWORD e = GetLastError();
            qlh_free((int64_t)(intptr_t)wp);
            return qlh__err_from_win32(e);
        }
        qlh_free((int64_t)(intptr_t)wp);
        return 0;
    }
#else
    {
        char *p = qlh__u8_to_cstr(path, path_len);
        int rc;
        if (p == NULL) {
            return QLH_EINVAL;
        }
        rc = chdir(p);
        qlh__cstr_free(p);
        return (rc != 0) ? qlh__last_errno() : 0;
    }
#endif
}

/* ====================================================================== *
 * 8. Environment (qlh_env_get / qlh_env_set)
 * ====================================================================== */

int64_t qlh_env_get(const uint8_t *name, int64_t name_len,
                    uint8_t *out, int64_t out_cap)
{
    if (name == NULL || name_len <= 0) {
        return QLH_EINVAL;
    }
#if defined(_WIN32)
    {
        wchar_t *wn = qlh__u8_to_u16(name, name_len);
        DWORD need;
        wchar_t *wv;
        int64_t rc;

        if (wn == NULL) {
            return QLH_EINVAL;
        }
        need = GetEnvironmentVariableW(wn, NULL, 0);
        if (need == 0) {
            DWORD e = GetLastError();
            qlh_free((int64_t)(intptr_t)wn);
            if (e == ERROR_ENVVAR_NOT_FOUND) {
                return QLH_ENOENT;
            }
            if (e == ERROR_SUCCESS) {
                return qlh__copy_out((const uint8_t *)"", 0, out, out_cap);
            }
            return qlh__err_from_win32(e);
        }
        wv = (wchar_t *)qlh_alloc(((int64_t)need + 1) * (int64_t)sizeof(wchar_t));
        if (wv == NULL) {
            qlh_free((int64_t)(intptr_t)wn);
            return QLH_ENOMEM;
        }
        if (GetEnvironmentVariableW(wn, wv, need + 1) == 0) {
            int64_t e = qlh__last_winerr();
            qlh_free((int64_t)(intptr_t)wn);
            qlh_free((int64_t)(intptr_t)wv);
            return e;
        }
        rc = qlh__u16_to_u8(wv, out, out_cap);
        qlh_free((int64_t)(intptr_t)wn);
        qlh_free((int64_t)(intptr_t)wv);
        return rc;
    }
#else
    {
        char *n;
        const char *v;

        n = qlh__u8_to_cstr(name, name_len);
        if (n == NULL) {
            return QLH_EINVAL;
        }
        v = getenv(n);
        qlh__cstr_free(n);
        if (v == NULL) {
            return QLH_ENOENT;
        }
        return qlh__copy_out((const uint8_t *)v, (int64_t)strlen(v), out, out_cap);
    }
#endif
}

int64_t qlh_env_set(const uint8_t *name, int64_t name_len,
                    const uint8_t *value, int64_t value_len)
{
    if (name == NULL || name_len <= 0 || value == NULL || value_len < 0) {
        return QLH_EINVAL;
    }
#if defined(_WIN32)
    {
        wchar_t *wn = qlh__u8_to_u16(name, name_len);
        wchar_t *wv = qlh__u8_to_u16(value, value_len);
        BOOL ok;
        if (wn == NULL || wv == NULL) {
            if (wn != NULL) {
                qlh_free((int64_t)(intptr_t)wn);
            }
            if (wv != NULL) {
                qlh_free((int64_t)(intptr_t)wv);
            }
            return QLH_EINVAL;
        }
        ok = SetEnvironmentVariableW(wn, wv);
        if (!ok) {
            DWORD e = GetLastError();
            qlh_free((int64_t)(intptr_t)wn);
            qlh_free((int64_t)(intptr_t)wv);
            return qlh__err_from_win32(e);
        }
        qlh_free((int64_t)(intptr_t)wn);
        qlh_free((int64_t)(intptr_t)wv);
        return 0;
    }
#else
    {
        char *n = qlh__u8_to_cstr(name, name_len);
        char *v = qlh__u8_to_cstr(value, value_len);
        int rc;
        if (n == NULL || v == NULL) {
            if (n != NULL) {
                qlh__cstr_free(n);
            }
            if (v != NULL) {
                qlh__cstr_free(v);
            }
            return QLH_EINVAL;
        }
        if (strchr(n, '=') != NULL) { /* names cannot contain '=' on POSIX */
            qlh__cstr_free(n);
            qlh__cstr_free(v);
            return QLH_EINVAL;
        }
        rc = setenv(n, v, 1);
        qlh__cstr_free(n);
        qlh__cstr_free(v);
        return (rc != 0) ? qlh__last_errno() : 0;
    }
#endif
}

/* ====================================================================== *
 * 9. Clocks and sleeping (qlh_clock_ns / qlh_sleep_ns)
 * ====================================================================== */

int64_t qlh_clock_ns(int64_t kind)
{
#if defined(_WIN32)
    if (kind == 0) {
        FILETIME ft;
        GetSystemTimePreciseAsFileTime(&ft);
        return qlh__filetime_to_unix_ns(&ft);
    }
    if (kind == 1) {
        LARGE_INTEGER c;
        LARGE_INTEGER f;
        QueryPerformanceCounter(&c);
        QueryPerformanceFrequency(&f);
        if (f.QuadPart <= 0) {
            return QLH_ENOSYS;
        }
        return (c.QuadPart / f.QuadPart) * INT64_C(1000000000) +
               ((c.QuadPart % f.QuadPart) * INT64_C(1000000000)) / f.QuadPart;
    }
    return QLH_EINVAL;
#else
    {
        struct timespec ts;
        clockid_t id;

        switch (kind) {
        case 0: id = CLOCK_REALTIME;  break;
        case 1: id = CLOCK_MONOTONIC; break;
        default: return QLH_EINVAL;
        }
        if (clock_gettime(id, &ts) != 0) {
            return qlh__last_errno();
        }
        if (ts.tv_sec > INT64_MAX / INT64_C(1000000000)) {
            return QLH_EOVERFLOW;
        }
        return (int64_t)ts.tv_sec * INT64_C(1000000000) + (int64_t)ts.tv_nsec;
    }
#endif
}

#if defined(_WIN32)
typedef UINT(WINAPI *qlh__time_begin_period_fn)(UINT);
static qlh__time_begin_period_fn qlh__time_begin_period = NULL;
static int qlh__sleep_precision_ready = 0;

/* Raise the system timer resolution to 1 ms once (winmm!timeBeginPeriod),
 * otherwise Sleep() rounds every request up to ~15.6 ms and qlh_sleep_ns
 * would be visibly wrong for small delays. Loaded dynamically: no extra
 * link dependency. */
static void qlh__sleep_precision_init(void)
{
    HMODULE m;
    if (qlh__sleep_precision_ready) {
        return;
    }
    qlh__sleep_precision_ready = 1;
    m = LoadLibraryW(L"winmm.dll");
    if (m == NULL) {
        return;
    }
    {
        union {
            FARPROC p;
            qlh__time_begin_period_fn f;
        } u;
        u.p = GetProcAddress(m, "timeBeginPeriod");
        qlh__time_begin_period = u.f;
    }
    if (qlh__time_begin_period != NULL) {
        (void)qlh__time_begin_period(1);
    }
}
#endif

int64_t qlh_sleep_ns(int64_t ns)
{
    if (ns < 0) {
        return QLH_EINVAL;
    }
    if (ns == 0) {
        return 0;
    }
#if defined(_WIN32)
    {
        int64_t remaining = ns;
        qlh__sleep_precision_init();
        while (remaining > 0) {
            if (remaining >= INT64_C(1000000)) {
                DWORD ms = (DWORD)(remaining / INT64_C(1000000));
                if (ms > 0x7FFFFFFFu) {
                    ms = 0x7FFFFFFFu;
                }
                Sleep(ms);
                remaining -= (int64_t)ms * INT64_C(1000000);
            } else {
                /* sub-millisecond: spin on QPC; Sleep() granularity is too
                 * coarse to honour the ABI's nanosecond request. */
                LARGE_INTEGER f;
                LARGE_INTEGER start;
                LARGE_INTEGER now;
                int64_t target;

                QueryPerformanceFrequency(&f);
                if (f.QuadPart <= 0) {
                    return QLH_ENOSYS;
                }
                QueryPerformanceCounter(&start);
                target = (int64_t)((remaining * f.QuadPart) / INT64_C(1000000000));
                if (target <= 0) {
                    target = 1;
                }
                do {
                    QueryPerformanceCounter(&now);
                    if (now.QuadPart - start.QuadPart >= target) {
                        break;
                    }
                } while (1);
                remaining = 0;
            }
        }
        return 0;
    }
#else
    {
        struct timespec req;
        struct timespec rem;

        req.tv_sec = (time_t)(ns / INT64_C(1000000000));
        req.tv_nsec = (long)(ns % INT64_C(1000000000));
        while (nanosleep(&req, &rem) != 0) {
            if (errno != EINTR) {
                return qlh__last_errno();
            }
            req = rem;
        }
        return 0;
    }
#endif
}

/* ====================================================================== *
 * 10. Entropy (qlh_random)
 * ====================================================================== */

#if defined(_WIN32)
typedef BOOLEAN(WINAPI *qlh__rtlgenrandom_fn)(PVOID, ULONG);
static qlh__rtlgenrandom_fn qlh__rtlgenrandom = NULL;

static int qlh__rtlgenrandom_load(void)
{
    HMODULE m;
    if (qlh__rtlgenrandom != NULL) {
        return 1;
    }
    m = LoadLibraryW(L"advapi32.dll");
    if (m == NULL) {
        return 0;
    }
    /* SystemFunction036 == RtlGenRandom; avoids a link-time dependency.
     * Union punning instead of a function-pointer cast keeps -Wextra clean. */
    {
        union {
            FARPROC p;
            qlh__rtlgenrandom_fn f;
        } u;
        u.p = GetProcAddress(m, "SystemFunction036");
        qlh__rtlgenrandom = u.f;
    }
    return (qlh__rtlgenrandom != NULL);
}
#endif

int64_t qlh_random(uint8_t *out, int64_t out_cap)
{
    if (out_cap < 0 || (out == NULL && out_cap > 0)) {
        return QLH_EFAULT;
    }
    if (out_cap == 0) {
        return 0;
    }
#if defined(_WIN32)
    {
        int64_t done = 0;
        if (qlh__rtlgenrandom_load()) {
            while (done < out_cap) {
                ULONG chunk = (ULONG)(((out_cap - done) > (int64_t)0x40000000)
                                          ? (int64_t)0x40000000
                                          : (out_cap - done));
                if (!qlh__rtlgenrandom(out + done, chunk)) {
                    break;
                }
                done += (int64_t)chunk;
            }
            if (done == out_cap) {
                return 0;
            }
        }
        {
            /* Degraded fallback: seeded xorshift64*. Never zero-filled. */
            static uint64_t state = 0;
            int64_t i;
            if (state == 0) {
                state = (uint64_t)GetTickCount64() ^ ((uint64_t)GetCurrentProcessId() << 32) ^
                        (uint64_t)(uintptr_t)&state ^ (uint64_t)time(NULL);
                if (state == 0) {
                    state = UINT64_C(0x9E3779B97F4A7C15);
                }
            }
            for (i = done; i < out_cap; i++) {
                state ^= state >> 12;
                state ^= state << 25;
                state ^= state >> 27;
                out[i] = (uint8_t)((state * UINT64_C(2685821657736338717)) >> 56);
            }
        }
        return 0;
    }
#else
    {
        int64_t done = 0;
#if defined(__linux__)
        while (done < out_cap) {
            ssize_t n = getrandom(out + done, (size_t)(out_cap - done), 0);
            if (n < 0) {
                if (errno == EINTR) {
                    continue;
                }
                break; /* fall back to /dev/urandom */
            }
            done += (int64_t)n;
        }
        if (done == out_cap) {
            return 0;
        }
#endif
        {
            int fd = open("/dev/urandom", O_RDONLY);
            if (fd < 0) {
                return qlh__last_errno();
            }
            while (done < out_cap) {
                ssize_t n = read(fd, out + done, (size_t)(out_cap - done));
                if (n < 0) {
                    if (errno == EINTR) {
                        continue;
                    }
                    {
                        int64_t e = qlh__last_errno();
                        (void)close(fd);
                        return e;
                    }
                }
                if (n == 0) {
                    (void)close(fd);
                    return QLH_EIO;
                }
                done += (int64_t)n;
            }
            (void)close(fd);
        }
        return 0;
    }
#endif
}

/* ====================================================================== *
 * 11. Process management (qlh_spawn / qlh_wait / qlh_exit / qlh_argv)
 *
 * qlh_spawn's argv parameter is a raw address of an int64 array whose entries
 * are addresses of NUL-terminated UTF-8 strings (caller owns both arrays).
 * ====================================================================== */

#if defined(_WIN32)
#define QLH_CHILD_SLOTS 64

typedef struct {
    DWORD pid;
    HANDLE h;
    int used;
} qlh__child_slot;

static qlh__child_slot qlh__children[QLH_CHILD_SLOTS];

/* Append one argument to a wide command line using CommandLineToArgvW's
 * reverse quoting rules. dst must be large enough for the caller's worst-case
 * size estimate (2 * wcslen(arg) + 4). */
static void qlh__cmdline_append_arg(wchar_t *dst, int64_t *pos, const wchar_t *arg)
{
    int need_quote = (*arg == L'\0');
    const wchar_t *p;

    for (p = arg; *p != L'\0'; p++) {
        if (*p == L' ' || *p == L'\t' || *p == L'"') {
            need_quote = 1;
            break;
        }
    }
    if (!need_quote) {
        for (p = arg; *p != L'\0'; p++) {
            dst[(*pos)++] = *p;
        }
        return;
    }
    dst[(*pos)++] = L'"';
    p = arg;
    while (*p != L'\0') {
        int64_t backslashes = 0;
        int64_t j;
        while (*p == L'\\') {
            backslashes++;
            p++;
        }
        if (*p == L'\0') {
            for (j = 0; j < 2 * backslashes; j++) {
                dst[(*pos)++] = L'\\';
            }
            break;
        }
        if (*p == L'"') {
            for (j = 0; j < 2 * backslashes + 1; j++) {
                dst[(*pos)++] = L'\\';
            }
            dst[(*pos)++] = L'"';
            p++;
        } else {
            for (j = 0; j < backslashes; j++) {
                dst[(*pos)++] = L'\\';
            }
            dst[(*pos)++] = *p;
            p++;
        }
    }
    dst[(*pos)++] = L'"';
}

static int64_t qlh__build_cmdline(int64_t argv_addr, int64_t argc, wchar_t **out)
{
    const int64_t *vec = (const int64_t *)(intptr_t)argv_addr;
    int64_t i;
    int64_t total = 0;
    int64_t pos = 0;
    int64_t cap;
    wchar_t *buf;

    if (vec == NULL || argc <= 0) {
        return QLH_EINVAL;
    }
    if (argc > 4096) {
        return QLH_E2BIG;
    }
    for (i = 0; i < argc; i++) {
        const char *s = (const char *)(intptr_t)vec[i];
        wchar_t *w;
        if (s == NULL) {
            return QLH_EINVAL;
        }
        w = qlh__u8_to_u16((const uint8_t *)s, (int64_t)strlen(s));
        if (w == NULL) {
            return QLH_EINVAL;
        }
        total += 2 * (int64_t)wcslen(w) + 4;
        qlh_free((int64_t)(intptr_t)w);
    }
    if (total > (INT64_MAX / (int64_t)sizeof(wchar_t)) - 1) {
        return QLH_E2BIG;
    }
    cap = total + 1;
    buf = (wchar_t *)qlh_alloc(cap * (int64_t)sizeof(wchar_t));
    if (buf == NULL) {
        return QLH_ENOMEM;
    }
    for (i = 0; i < argc; i++) {
        const char *s = (const char *)(intptr_t)vec[i];
        wchar_t *w = qlh__u8_to_u16((const uint8_t *)s, (int64_t)strlen(s));
        if (w == NULL) {
            qlh_free((int64_t)(intptr_t)buf);
            return QLH_EINVAL;
        }
        if (i > 0) {
            buf[pos++] = L' ';
        }
        qlh__cmdline_append_arg(buf, &pos, w);
        qlh_free((int64_t)(intptr_t)w);
    }
    buf[pos] = L'\0';
    *out = buf;
    return 0;
}

typedef LPWSTR *(WINAPI *qlh__cmdline_to_argvw_fn)(LPCWSTR, int *);
static qlh__cmdline_to_argvw_fn qlh__cmdline_to_argvw = NULL;

static int qlh__cmdline_to_argvw_load(void)
{
    HMODULE m;
    if (qlh__cmdline_to_argvw != NULL) {
        return 1;
    }
    m = LoadLibraryW(L"shell32.dll");
    if (m == NULL) {
        return 0;
    }
    {
        union {
            FARPROC p;
            qlh__cmdline_to_argvw_fn f;
        } u;
        u.p = GetProcAddress(m, "CommandLineToArgvW");
        qlh__cmdline_to_argvw = u.f;
    }
    return (qlh__cmdline_to_argvw != NULL);
}
#endif /* _WIN32 */

int64_t qlh_spawn(int64_t argv, int64_t argc)
{
    if (argv == 0 || argc <= 0) {
        return QLH_EINVAL;
    }
#if defined(_WIN32)
    {
        wchar_t *cmdline = NULL;
        STARTUPINFOW si;
        PROCESS_INFORMATION pi;
        int64_t rc;
        int64_t i;

        rc = qlh__build_cmdline(argv, argc, &cmdline);
        if (rc < 0) {
            return rc;
        }
        ZeroMemory(&si, sizeof(si));
        si.cb = sizeof(si);
        ZeroMemory(&pi, sizeof(pi));
        if (!CreateProcessW(NULL, cmdline, NULL, NULL, TRUE, 0, NULL, NULL,
                            &si, &pi)) {
            DWORD e = GetLastError();
            qlh_free((int64_t)(intptr_t)cmdline);
            return qlh__err_from_win32(e);
        }
        qlh_free((int64_t)(intptr_t)cmdline);
        (void)CloseHandle(pi.hThread);
        for (i = 0; i < QLH_CHILD_SLOTS; i++) {
            if (!qlh__children[i].used) {
                qlh__children[i].used = 1;
                qlh__children[i].pid = pi.dwProcessId;
                qlh__children[i].h = pi.hProcess;
                return (int64_t)pi.dwProcessId;
            }
        }
        /* Handle table full: fall back to OpenProcess() in qlh_wait. */
        (void)CloseHandle(pi.hProcess);
        return (int64_t)pi.dwProcessId;
    }
#else
    {
        const int64_t *vec = (const int64_t *)(intptr_t)argv;
        char **args;
        pid_t pid;
        int64_t i;
        int64_t rc = 0;

        if (argc > 4096) {
            return QLH_E2BIG;
        }
        args = (char **)qlh_alloc((argc + 1) * (int64_t)sizeof(char *));
        if (args == NULL) {
            return QLH_ENOMEM;
        }
        for (i = 0; i < argc; i++) {
            const char *s = (const char *)(intptr_t)vec[i];
            if (s == NULL) {
                rc = QLH_EINVAL;
                break;
            }
            args[i] = (char *)s;
        }
        if (rc == 0) {
            args[argc] = NULL;
        }
        if (rc < 0) {
            qlh_free((int64_t)(intptr_t)args);
            return rc;
        }
        pid = fork();
        if (pid < 0) {
            rc = qlh__last_errno();
            qlh_free((int64_t)(intptr_t)args);
            return rc;
        }
        if (pid == 0) {
            /* Child: args live in the copy-on-write memory image; execvp does
             * the PATH search. Any failure means "cannot execute". */
            execvp(args[0], args);
            _exit(127);
        }
        qlh_free((int64_t)(intptr_t)args);
        return (int64_t)pid;
    }
#endif
}

int64_t qlh_wait(int64_t pid)
{
    if (pid <= 0) {
        return QLH_EINVAL;
    }
#if defined(_WIN32)
    {
        HANDLE h = NULL;
        int64_t slot = -1;
        int64_t i;
        DWORD code = 0;

        for (i = 0; i < QLH_CHILD_SLOTS; i++) {
            if (qlh__children[i].used && (int64_t)qlh__children[i].pid == pid) {
                h = qlh__children[i].h;
                slot = i;
                break;
            }
        }
        if (h == NULL) {
            h = OpenProcess(SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION,
                            FALSE, (DWORD)pid);
            if (h == NULL) {
                DWORD e = GetLastError();
                if (e == ERROR_INVALID_PARAMETER) {
                    return QLH_ESRCH;
                }
                return qlh__err_from_win32(e);
            }
        }
        if (WaitForSingleObject(h, INFINITE) != WAIT_OBJECT_0) {
            DWORD e = GetLastError();
            (void)CloseHandle(h);
            return (e == ERROR_SUCCESS) ? QLH_ECHILD : qlh__err_from_win32(e);
        }
        if (!GetExitCodeProcess(h, &code)) {
            DWORD e = GetLastError();
            (void)CloseHandle(h);
            return qlh__err_from_win32(e);
        }
        (void)CloseHandle(h);
        if (slot >= 0) {
            qlh__children[slot].used = 0;
            qlh__children[slot].h = NULL;
            qlh__children[slot].pid = 0;
        }
        return (int64_t)code;
    }
#else
    {
        int status = 0;
        pid_t r;
        do {
            r = waitpid((pid_t)pid, &status, 0);
        } while (r < 0 && errno == EINTR);
        if (r < 0) {
            return qlh__last_errno();
        }
        if (WIFEXITED(status)) {
            return (int64_t)WEXITSTATUS(status);
        }
        if (WIFSIGNALED(status)) {
            /* Conventional shell encoding for signal deaths. */
            return 128 + (int64_t)WTERMSIG(status);
        }
        return QLH_ECHILD;
    }
#endif
}

void qlh_exit(int64_t code)
{
#if defined(_WIN32)
    ExitProcess((UINT)(code & (int64_t)0xFFFFFFFF));
#else
    exit((int)code);
#endif
}

int64_t qlh_argv(int64_t index, uint8_t *out, int64_t out_cap)
{
    if (index < 0 || out_cap < 0 || (out == NULL && out_cap > 0)) {
        return QLH_EINVAL;
    }
#if defined(_WIN32)
    {
        LPWSTR *args;
        int count = 0;
        int64_t rc;

        if (!qlh__cmdline_to_argvw_load()) {
            return QLH_ENOSYS;
        }
        args = qlh__cmdline_to_argvw(GetCommandLineW(), &count);
        if (args == NULL) {
            return QLH_ENOSYS;
        }
        if (index >= (int64_t)count) {
            LocalFree(args);
            return QLH_ENOENT;
        }
        rc = qlh__u16_to_u8(args[index], out, out_cap);
        LocalFree(args);
        return rc;
    }
#else
    {
        int fd;
        char *buf;
        int64_t cap = 4096;
        int64_t len = 0;
        int64_t pos = 0;
        int64_t cur = 0;
        int64_t rc;

        fd = open("/proc/self/cmdline", O_RDONLY);
        if (fd < 0) {
            return QLH_ENOSYS; /* no /proc: argv not recoverable without main() */
        }
        buf = (char *)qlh_alloc(cap);
        if (buf == NULL) {
            (void)close(fd);
            return QLH_ENOMEM;
        }
        for (;;) {
            ssize_t n;
            do {
                n = read(fd, buf + len, (size_t)(cap - len));
            } while (n < 0 && errno == EINTR);
            if (n < 0) {
                rc = qlh__last_errno();
                (void)close(fd);
                qlh_free((int64_t)(intptr_t)buf);
                return rc;
            }
            if (n == 0) {
                break;
            }
            len += (int64_t)n;
            if (len == cap) {
                char *nb;
                if (cap > (INT64_MAX / 2)) {
                    (void)close(fd);
                    qlh_free((int64_t)(intptr_t)buf);
                    return QLH_E2BIG;
                }
                nb = (char *)qlh_realloc((int64_t)(intptr_t)buf, cap * 2);
                if (nb == NULL) {
                    (void)close(fd);
                    qlh_free((int64_t)(intptr_t)buf);
                    return QLH_ENOMEM;
                }
                buf = nb;
                cap *= 2;
            }
        }
        (void)close(fd);
        while (pos < len) {
            int64_t start = pos;
            while (pos < len && buf[pos] != '\0') {
                pos++;
            }
            if (cur == index) {
                rc = qlh__copy_out((const uint8_t *)(buf + start), pos - start,
                                   out, out_cap);
                qlh_free((int64_t)(intptr_t)buf);
                return rc;
            }
            cur++;
            pos++; /* skip the NUL separator */
        }
        qlh_free((int64_t)(intptr_t)buf);
        return QLH_ENOENT;
    }
#endif
}

/* ====================================================================== *
 * 12. Memory-mapped I/O (qlh_mmio_*)
 *
 * The ABI declares these symbols `bare` only. On hosted builds they are
 * defined for link/runtime parity but refuse to touch address 0 or arbitrary
 * integers: reads return -ENOSYS and writes are no-ops. Define QLH_BARE when
 * compiling for a bare-metal target to get the real volatile accesses.
 * ====================================================================== */

int64_t qlh_mmio_read8(int64_t address)
{
#if defined(QLH_BARE)
    return (int64_t)(*(volatile uint8_t *)(uintptr_t)address);
#else
    (void)address;
    return QLH_ENOSYS;
#endif
}

int64_t qlh_mmio_read16(int64_t address)
{
#if defined(QLH_BARE)
    return (int64_t)(*(volatile uint16_t *)(uintptr_t)address);
#else
    (void)address;
    return QLH_ENOSYS;
#endif
}

int64_t qlh_mmio_read32(int64_t address)
{
#if defined(QLH_BARE)
    return (int64_t)(*(volatile uint32_t *)(uintptr_t)address);
#else
    (void)address;
    return QLH_ENOSYS;
#endif
}

void qlh_mmio_write8(int64_t address, int64_t value)
{
#if defined(QLH_BARE)
    *(volatile uint8_t *)(uintptr_t)address = (uint8_t)value;
#else
    (void)address;
    (void)value;
#endif
}

void qlh_mmio_write16(int64_t address, int64_t value)
{
#if defined(QLH_BARE)
    *(volatile uint16_t *)(uintptr_t)address = (uint16_t)value;
#else
    (void)address;
    (void)value;
#endif
}

void qlh_mmio_write32(int64_t address, int64_t value)
{
#if defined(QLH_BARE)
    *(volatile uint32_t *)(uintptr_t)address = (uint32_t)value;
#else
    (void)address;
    (void)value;
#endif
}

/* ====================================================================== *
 * 13. ABI self-check
 *
 * The table forces a compile-time reference to every ABI symbol, so a symbol
 * renamed/removed here fails the build instead of failing at Qlang link time.
 * host/contract/check_abi.py cross-checks this file against the .abi source.
 * ====================================================================== */

const int64_t qlh_abi_symbol_count = QLH_ABI_SYMBOL_COUNT;

const uintptr_t qlh_abi_symbols[QLH_ABI_SYMBOL_COUNT] = {
    /* mem */
    (uintptr_t)&qlh_alloc,
    (uintptr_t)&qlh_realloc,
    (uintptr_t)&qlh_free,
    (uintptr_t)&qlh_memcpy,
    (uintptr_t)&qlh_memmove,
    (uintptr_t)&qlh_memset,
    /* io */
    (uintptr_t)&qlh_fd_open,
    (uintptr_t)&qlh_fd_read,
    (uintptr_t)&qlh_fd_write,
    (uintptr_t)&qlh_fd_close,
    (uintptr_t)&qlh_fd_seek,
    (uintptr_t)&qlh_fd_tell,
    (uintptr_t)&qlh_fd_sync,
    (uintptr_t)&qlh_fd_truncate,
    /* fs */
    (uintptr_t)&qlh_stat_size,
    (uintptr_t)&qlh_stat_kind,
    (uintptr_t)&qlh_stat_mtime_ns,
    (uintptr_t)&qlh_dir_open,
    (uintptr_t)&qlh_dir_next,
    (uintptr_t)&qlh_dir_close,
    (uintptr_t)&qlh_remove,
    (uintptr_t)&qlh_rename,
    (uintptr_t)&qlh_mkdir,
    (uintptr_t)&qlh_rmdir,
    (uintptr_t)&qlh_getcwd,
    (uintptr_t)&qlh_chdir,
    /* proc */
    (uintptr_t)&qlh_spawn,
    (uintptr_t)&qlh_wait,
    (uintptr_t)&qlh_exit,
    (uintptr_t)&qlh_argv,
    /* env */
    (uintptr_t)&qlh_env_get,
    (uintptr_t)&qlh_env_set,
    /* time */
    (uintptr_t)&qlh_clock_ns,
    (uintptr_t)&qlh_sleep_ns,
    /* rand */
    (uintptr_t)&qlh_random,
    /* console */
    (uintptr_t)&qlh_console_write,
    /* mmio (bare) */
    (uintptr_t)&qlh_mmio_read8,
    (uintptr_t)&qlh_mmio_read16,
    (uintptr_t)&qlh_mmio_read32,
    (uintptr_t)&qlh_mmio_write8,
    (uintptr_t)&qlh_mmio_write16,
    (uintptr_t)&qlh_mmio_write32,
};

_Static_assert(sizeof(qlh_abi_symbols) / sizeof(qlh_abi_symbols[0]) ==
                   QLH_ABI_SYMBOL_COUNT,
               "host-v1.abi symbol count mismatch: ql_host.c is out of sync "
               "with the ABI single source");

#if defined(QLH_SELFTEST)
/*
 * Optional smoke test, compiled only with -DQLH_SELFTEST:
 *   cc -std=c11 -Wall -Wextra -DQLH_SELFTEST host/ql_host.c -o qlh_selftest
 * The real contract test lives in host/tests/c_host_contract.c (tester-owned).
 */
#include <stdio.h>

int main(void)
{
    int64_t buf[4] = {0, 0, 0, 0};
    int64_t p;
    int64_t t0;
    int64_t t1;
    uint8_t rnd[16];
    uint8_t cwd[1024];
    int64_t n;
    int failures = 0;

    if (qlh_abi_symbol_count != QLH_ABI_SYMBOL_COUNT) {
        printf("FAIL: symbol count %lld\n", (long long)qlh_abi_symbol_count);
        failures++;
    }
    if (qlh_memcpy((int64_t)(intptr_t)buf, (int64_t)(intptr_t)"abc", 3) !=
            (int64_t)(intptr_t)buf ||
        buf[0] != 0x00636261) {
        printf("FAIL: memcpy\n");
        failures++;
    }
    if (qlh_memset((int64_t)(intptr_t)buf, 7, 4) != (int64_t)(intptr_t)buf ||
        buf[0] != 0x07070707) {
        printf("FAIL: memset\n");
        failures++;
    }
    p = qlh_alloc(64);
    if (p == 0) {
        printf("FAIL: alloc\n");
        failures++;
    } else {
        qlh_free(p);
    }
    t0 = qlh_clock_ns(1);
    qlh_sleep_ns(2 * 1000 * 1000);
    t1 = qlh_clock_ns(1);
    if (t0 <= 0 || t1 <= t0) {
        printf("FAIL: monotonic clock/sleep\n");
        failures++;
    }
    if (qlh_random(rnd, (int64_t)sizeof(rnd)) != 0) {
        printf("FAIL: random\n");
        failures++;
    }
    n = qlh_getcwd(cwd, (int64_t)sizeof(cwd));
    if (n <= 0) {
        printf("FAIL: getcwd\n");
        failures++;
    }
    printf("qlh_selftest: %s (%lld symbols, clock delta %lld ns)\n",
           failures == 0 ? "PASS" : "FAIL",
           (long long)qlh_abi_symbol_count,
           (long long)(t1 - t0));
    return failures == 0 ? 0 : 1;
}
#endif /* QLH_SELFTEST */
