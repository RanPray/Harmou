/* Binder in Harker, spoken to directly. Starts as HarmonyOS' init: a manager, and clients that call it, hand it an object
 * that it calls back and a file, and end before it. Prints one line for each thing that works. */
#define _GNU_SOURCE
#include <fcntl.h>
#include <poll.h>
#include <pthread.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/mman.h>
#include <sched.h>
#include <sys/mount.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <sys/prctl.h>
#include <sys/socket.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>
typedef uint32_t u32; typedef uint64_t u64;
struct wr { u64 ws, wd, wb, rs, rd, rb; };
struct tr { u64 target, cookie; u32 code, flags, pid, uid; u64 size, osize, data, offs; } __attribute__((packed, aligned(4)));
struct obj { u32 type, flags; u64 v, cookie; };
#define _IOC_SIZE(c) ((c) >> 16 & 0x3fff)
#define WR _IOWR('b', 1, struct wr)
#define C_TR _IOW('c', 0, struct tr)
#define C_REPLY _IOW('c', 1, struct tr)
#define C_FREE _IOW('c', 3, u64)
#define C_ACQUIRE _IOW('c', 5, u32)
#define C_ENTER _IO('c', 12)
#define C_DEATH 0x400c630e
#define C_DEAD_DONE _IOW('c', 16, u64)
#define R_TR _IOR('r', 2, struct tr)
#define R_REPLY _IOR('r', 3, struct tr)
#define R_DEAD _IO('r', 5)
#define R_DEAD_BINDER _IOR('r', 15, u64)
#define CHECK(x) do { if (!(x)) { printf("binder: failed: %s, line %d\n", #x, __LINE__); fflush(stdout); _exit(1); } } while (0)
static int fd; static void *room; static u32 wanted;
static void start(void) { fd = open("/dev/binder", O_RDWR | O_CLOEXEC); CHECK(fd >= 0); room = mmap(0, 1 << 20, PROT_READ, MAP_PRIVATE | MAP_NORESERVE, fd, 0); CHECK(room != MAP_FAILED); int v = 0; CHECK(!ioctl(fd, _IOWR('b', 9, int), &v) && v == 8); }
struct buf { char b[512]; int n; };
static void put(struct buf *b, const void *p, int n) { memcpy(b->b + b->n, p, n); b->n += n; }
static void put32(struct buf *b, u32 v) { put(b, &v, 4); }
static void tell(struct buf *b) { struct wr w = {b->n, 0, (u64)b->b, 0, 0, 0}; CHECK(!ioctl(fd, WR, &w) && w.wd == b->n); b->n = 0; }
static void done(u64 data) { struct buf b = {.n = 0}; put32(&b, C_FREE); put(&b, &data, 8); tell(&b); }
/* Reads until a message, an answer or a death comes; answers what has to be answered. */
static u32 hear(struct buf *out, struct tr *t) {
    static _Thread_local char r[1024]; static _Thread_local u32 at, len;
    for (;;) {
        while (at < len) {
            u32 c; memcpy(&c, r + at, 4); char *a = r + at + 4; at += 4 + _IOC_SIZE(c);
            if (c == _IOR('r', 7, char[16]) || c == _IOR('r', 8, char[16])) { struct buf b = {.n = 0}; put32(&b, c == _IOR('r', 7, char[16]) ? _IOW('c', 8, char[16]) : _IOW('c', 9, char[16])); put(&b, a, 16); tell(&b); }
            if (c == R_TR || c == R_REPLY) { memcpy(t, a, sizeof *t); return c; }
            if (c == R_DEAD_BINDER) { memcpy(&t->cookie, a, 8); return c; }
            if (c == _IO('r', 13)) wanted++;
            if (c == R_DEAD || c == _IO('r', 17)) return c;
        }
        struct wr w = {out ? out->n : 0, 0, out ? (u64)out->b : 0, sizeof r, 0, (u64)r};
        CHECK(!ioctl(fd, WR, &w)); if (out) out->n = 0; at = 0; len = w.rd;
    }
}
static struct tr message(u32 target, u32 code, u32 flags, void *data, u64 size, u64 *offs, u64 osize) { struct tr t = {.target = target, .code = code, .flags = flags, .size = size, .osize = osize, .data = (u64)data, .offs = (u64)offs}; return t; }
static u32 say(u32 kind, struct tr t, struct tr *back) { struct buf b = {.n = 0}; put32(&b, kind); put(&b, &t, sizeof t); return hear(&b, back); }
static u32 held, notes; 
static void answer(struct tr t) { /* and wait for the next, which the caller's loop does */ struct buf b = {.n = 0}; put32(&b, C_REPLY); put(&b, &t, sizeof t); tell(&b); }
static void serve(void) {
    struct tr t, in; struct buf b = {.n = 0}; put32(&b, C_ENTER); tell(&b);
    for (;;) {
        u32 c = hear(0, &in);
        if (c == R_DEAD_BINDER) { notes += 100; struct buf d = {.n = 0}; put32(&d, C_DEAD_DONE); put(&d, &in.cookie, 8); tell(&d); continue; }
        if (c != R_TR) continue;
        static _Thread_local u32 v; v = 0;
        if (in.code == 1) { v = *(u32 *)in.data + 1; }
        if (in.code == 2) { /* an object: kept, watched, and called back */
            struct obj *o = (void *)in.data; CHECK(in.osize == 8 && o->type == 0x73682a85); held = o->v;
            struct buf k = {.n = 0}; put32(&k, C_ACQUIRE); put32(&k, held); put32(&k, C_DEATH); put32(&k, held); u64 ck = 77; put(&k, &ck, 8); tell(&k);
            u32 x = 5; CHECK(say(C_TR, message(held, 9, 0, &x, 4, 0, 0), &t) == R_REPLY); v = *(u32 *)t.data; done(t.data);
        }
        if (in.code == 3) { struct obj *o = (void *)in.data; CHECK(write((int)o->v, "file", 4) == 4); close((int)o->v); }
        if (in.code == 4) notes++;
        if (in.code == 5) v = notes;
        if (in.code == 6) v = in.pid;
        done(in.data);
        if (!(in.flags & 1)) answer(message(0, 0, 0, &v, 4, 0, 0));
    }
}
static u32 call(u32 code, void *data, u64 size, u64 *offs, u64 osize) { struct tr t; u32 r = say(C_TR, message(0, code, 0, data, size, offs, osize), &t); CHECK(r == R_REPLY); u32 v = *(u32 *)t.data; done(t.data); return v; }
static void *caller(void *p) { for (u32 i = 0; i < 2000; i++) CHECK(call(1, &i, 4, 0, 0) == i + 1); return p; }
static void *worker(void *p) { serve(); return p; }
static int small(void *n) { return (int)(long)n; }
int main(void) {
    setvbuf(stdout, 0, _IOLBF, 0);
    CHECK(getpid() == 1);
    { /* who speaks on a socket: HarmonyOS' number and user, not Android's */
        int s[2], yes = 1, st; CHECK(!socketpair(AF_UNIX, SOCK_DGRAM, 0, s) && !setsockopt(s[0], SOL_SOCKET, SO_PASSCRED, &yes, sizeof yes));
        struct ucred c; socklen_t l = sizeof c; CHECK(!getsockopt(s[0], SOL_SOCKET, SO_PEERCRED, &c, &l) && c.pid == 1 && c.uid == 0 && c.gid == 0);
        pid_t child = fork(); if (!child) { CHECK(!setresgid(7, 7, 7) && !setresuid(30, 30, 30)); _exit(write(s[1], "x", 1) != 1); }
        char b, room[CMSG_SPACE(sizeof c)] __attribute__((aligned(8))); struct iovec v = {&b, 1}; struct msghdr m = {.msg_iov = &v, .msg_iovlen = 1, .msg_control = room, .msg_controllen = sizeof room};
        CHECK(wait(&st) == child && !st && recvmsg(s[0], &m, 0) == 1 && CMSG_FIRSTHDR(&m)); memcpy(&c, CMSG_DATA(CMSG_FIRSTHDR(&m)), sizeof c);
        CHECK(c.pid == child && c.uid == 30 && c.gid == 7);
    }
    { /* children with rooms of their own, which an app may not make: on a stack of their own, and as fork */
        static char stack[65536] __attribute__((aligned(16))); int st;
        CHECK(clone(small, stack + sizeof stack, CLONE_NEWPID | CLONE_NEWNS | SIGCHLD, (void *)33) > 0 && wait(&st) > 0 && WEXITSTATUS(st) == 33);
        long child = syscall(SYS_clone, CLONE_NEWNET | CLONE_NEWPID | SIGCHLD, 0, 0, 0, 0); if (!child) _exit(34); CHECK(child > 0 && wait(&st) == child && WEXITSTATUS(st) == 34);
    }
    { /* memory given up is empty again */
        char *m = mmap(0, 8192, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0); m[5] = 7; CHECK(!madvise(m, 8192, MADV_DONTNEED) && !m[5] && madvise((void *)1, 1, MADV_DONTNEED) == -1);
    }
    { /* shared memory as HarmonyOS makes it */
        int m = open("/dev/ashmem", O_RDWR | O_CLOEXEC); struct stat st; CHECK(m >= 0 && !fstat(m, &st) && S_ISCHR(st.st_mode) && !ioctl(m, _IOW(0x77, 3, size_t), 8192) && ioctl(m, _IO(0x77, 4)) == 8192); close(m);
        m = open("/etc/name", O_RDONLY); unsigned f = 0; CHECK(!fstat(m, &st) && S_ISREG(st.st_mode) && !st.st_uid && !ioctl(m, 0x40806685, &st) && !ioctl(m, 0x80086601, &f) && f & 0x100000); close(m);
    }
    if (!fork()) { /* a room of its own, as HarmonyOS makes one for an app; the next program is in it too */
        const char *b = "/data/box"; int st;
        CHECK(!mkdir(b, 0755) && !mkdir("/data/box/etc", 0755) && !mkdir("/data/box/bin", 0755) && !mkdir("/data/box/system", 0755) && !mkdir("/data/box/lib", 0755));
        int out = open("/proc/self/ns/mnt", O_RDONLY | O_CLOEXEC); CHECK(out >= 0 && !unshare(CLONE_NEWNS));
        CHECK(!mount(b, b, 0, MS_BIND | MS_REC, 0) && !mount("/etc", "/data/box/etc", 0, MS_BIND | MS_REC, 0) && !mount("/bin", "/data/box/bin", 0, MS_BIND, 0) && !mount("/system", "/data/box/system", 0, MS_BIND, 0) && !mount("/lib", "/data/box/lib", 0, MS_BIND, 0));
        CHECK(!access("/data/box/etc/name", R_OK) && mount("/nothing", b, 0, MS_BIND, 0) == -1);
        if (!fork()) { CHECK(!syscall(SYS_pivot_root, b, b) && !umount2(".", MNT_DETACH)); execl("/bin/sh", "sh", "-c", "test -f /etc/name && ! test -e /data && test $(pwd) = / && cd /etc && test $(pwd) = /etc && test -f ../bin/cat", (char *)0); _exit(9); }
        char at[64]; CHECK(wait(&st) > 0 && !st); CHECK(!chdir(b) && !setns(out, CLONE_NEWNS) && access("/data/box/etc/name", R_OK) && getcwd(at, sizeof at) && !strcmp(at, "/")); _exit(0);
    }
    { int st; CHECK(wait(&st) > 0 && !st); }
    int up[2]; CHECK(!pipe(up));
    pid_t manager = fork();
    if (!manager) { start(); CHECK(!ioctl(fd, _IOW('b', 7, int), 0)); CHECK(write(up[1], "x", 1) == 1); sleep(1); /* busy elsewhere, and still known to all */ int v; CHECK(!ioctl(fd, _IOWR('b', 9, int), &v)); pthread_t t; for (int i = 0; i < 3; i++) pthread_create(&t, 0, worker, 0); serve(); }
    char c; CHECK(read(up[0], &c, 1) == 1);
    start();
    u32 x = 41; { struct tr t; u32 r = R_DEAD; for (int i = 0; i < 60 && r == R_DEAD; i++) { r = say(C_TR, message(0, 1, 0, &x, 4, 0, 0), &t); usleep(5000); } CHECK(r == R_REPLY); done(t.data); }
    CHECK(call(1, &x, 4, 0, 0) == 42); puts("call and answer");
    CHECK(call(6, &x, 4, 0, 0) == 1); puts("the caller's number");
    for (int i = 0; i < 50; i++) { struct tr t = message(0, 4, 1, &x, 4, 0, 0); struct buf b = {.n = 0}; put32(&b, C_TR); put(&b, &t, sizeof t); tell(&b); }
    u32 n = 0; for (int i = 0; i < 200 && n != 50; i++) { n = call(5, &x, 4, 0, 0); usleep(5000); } CHECK(n == 50); puts("one-way");
    int p[2]; CHECK(!pipe(p)); struct obj f = {0x66642a85, 0, p[1], 0}; u64 off = 0; call(3, &f, sizeof f, &off, 8); close(p[1]); char w[9] = {0}; CHECK(read(p[0], w, 8) == 4 && !strcmp(w, "file") && read(p[0], w, 8) == 0); puts("a file");
    if (!fork()) { /* gives an object, is called back in the same thread, and ends */
        start(); struct obj o = {0x73622a85, 0x100, 0x1000, 0x2000}; struct tr t; u64 zero = 0;
        u32 r = say(C_TR, message(0, 2, 0, &o, sizeof o, &zero, 8), &t); CHECK(r == R_TR && t.code == 9 && t.target == 0x1000 && t.cookie == 0x2000 && *(u32 *)t.data == 5);
        u32 v = 6; done(t.data); r = say(C_REPLY, message(0, 0, 0, &v, 4, 0, 0), &t); CHECK(r == R_REPLY && *(u32 *)t.data == 6); puts("an object called back"); _exit(0);
    }
    int st; CHECK(wait(&st) > 0 && !st);
    for (int i = 0; i < 400 && n < 150; i++) { n = call(5, &x, 4, 0, 0); usleep(5000); } CHECK(n == 150); puts("news of its end");
    u32 most = 3; CHECK(!ioctl(fd, _IOW('b', 5, u32), &most) && !wanted);
    if (!fork()) { /* with what its parent opened, as HarmonyOS' apps do with appspawn's; it is asked for a thread */ CHECK(call(1, &x, 4, 0, 0) == 42 && call(6, &x, 4, 0, 0) == (u32)getpid() && wanted == 1); _exit(0); }
    CHECK(wait(&st) > 0 && !st && call(1, &x, 4, 0, 0) == 42); puts("a child with its parent's binder");
    for (int k = 0; k < 4; k++) if (!fork()) { start(); pthread_t t[4]; for (int i = 0; i < 4; i++) pthread_create(t + i, 0, caller, 0); for (int i = 0; i < 4; i++) pthread_join(t[i], 0); _exit(0); }
    struct timespec a, b; clock_gettime(CLOCK_MONOTONIC, &a);
    for (int k = 0; k < 4; k++) CHECK(wait(&st) > 0 && !st); puts("32000 calls from 16 threads");
    clock_gettime(CLOCK_MONOTONIC, &b); fprintf(stderr, "time: %.1f us a call\n", ((b.tv_sec - a.tv_sec) * 1e6 + (b.tv_nsec - a.tv_nsec) / 1e3) / 32000);
    kill(manager, 9); CHECK(wait(&st) == manager);
    struct tr t; for (int i = 0; i < 200; i++) { u32 r = say(C_TR, message(0, 1, 0, &x, 4, 0, 0), &t); if (r == R_DEAD) { puts("a dead manager"); return 0; } CHECK(r == R_REPLY || r == R_DEAD); usleep(5000); }
    return 1;
}
