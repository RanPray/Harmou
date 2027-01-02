#!/usr/bin/env bash
# Tests Harker on ARM64 Linux: programs of another root, static and with musl's loader, have to behave as if that root were "/".
#   guest.sh HARKER      needs busybox-static and musl-tools; leaves its folder under /tmp
set -euo pipefail
harker=$(realpath "$1")
t=$(mktemp -d)
ln -s . "$t/again"
root="$t/again/root" # a name with a link in it, as /data/user/0 of a phone: the kernel tells another
mkdir -p "$root"/{bin,lib,etc,tmp,data,system/bin}
cp "$(command -v busybox)" "$root/system/bin/busybox"
for n in sh ls cat echo id readlink pwd env mkdir mv ln rm stat touch uname seq wc sleep true chown chmod grep test; do ln -s /system/bin/busybox "$root/bin/$n"; done
cp -L /lib/ld-musl-aarch64.so.1 "$root/lib/"
echo inside > "$root/etc/name"
echo outside > "$t/name"
cat > "$t/hello.c" <<'C'
#include <errno.h>
#include <pthread.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/un.h>
#include <unistd.h>
int setresuid(uid_t, uid_t, uid_t); int setresgid(gid_t, gid_t, gid_t); int getresuid(uid_t *, uid_t *, uid_t *);
static _Thread_local double own = 1.5;
static void *work(void *p) { own *= 2; struct stat s; *(int *)p = own == 3.0 && !stat("/etc/name", &s); return 0; }
static int talk(const char *name) { /* to a socket that is a file */
    struct sockaddr_un a = {AF_UNIX}; strcpy(a.sun_path, name); char b[9] = {0};
    int s = socket(AF_UNIX, SOCK_STREAM, 0), t = socket(AF_UNIX, SOCK_STREAM, 0);
    if (bind(s, (void *)&a, sizeof a) || listen(s, 1) || connect(t, (void *)&a, sizeof a)) return errno;
    int u = accept(s, 0, 0), g = socket(AF_UNIX, SOCK_DGRAM, 0), h = socket(AF_UNIX, SOCK_DGRAM, 0);
    if (write(t, "hello", 5) != 5 || read(u, b, 8) != 5 || strcmp(b, "hello")) return 1000;
    strcat(a.sun_path, "2"); if (bind(g, (void *)&a, sizeof a)) return errno;
    return sendto(h, "x", 1, 0, (void *)&a, sizeof a) == 1 && read(g, b, 8) == 1 ? 0 : 1001;
}
int main(int c, char **v) {
    if (c > 2 && v[1][0] == 's') { printf("%d ", talk(v[2])); fflush(stdout); return talk(v[2]) == EADDRINUSE ? 0 : 1; }
    if (c > 1 && v[1][0] == '@') { /* who the process is, and who what it starts is */
        uid_t r, e, s; int ok = !setresgid(7, 7, 7) && !setresuid(20, 30, 4000000000u) && !getresuid(&r, &e, &s);
        printf("%d %u %u %u %d %d ", ok, r, e, s, setuid(0), seteuid(20)); fflush(stdout);
        execl("/bin/id", "id", (char *)0); return 9;
    }
    sigset_t all; sigfillset(&all); sigprocmask(SIG_SETMASK, &all, 0); /* must not shut Harker out */
    FILE *f = fopen("/etc/name", "r"); char b[20] = {0}; if (!f || !fgets(b, 20, f)) return 2;
    int ok[8], n = 0; pthread_t t[8];
    for (int i = 0; i < 8; i++) pthread_create(t + i, 0, work, ok + i);
    for (int i = 0; i < 8; i++) { pthread_join(t[i], 0); n += ok[i]; }
    char self[99] = {0}; if (readlink("/proc/self/exe", self, 98) < 0) return 3;
    errno = 0; int bad = access((char *)8, 0) == -1 && errno == EFAULT;
    printf("%s %s %d %d %s %s", self, b[0] == 'i' ? "inside" : "outside", n, bad, c > 1 ? v[1] : "-", getenv("WORD")); fflush(stdout); return 7;
}
C
musl-gcc -O2 -o "$root/bin/hello" "$t/hello.c" -lpthread
printf '#!/bin/sh -e\necho "script $0 $1"\n' > "$root/bin/script"; chmod +x "$root/bin/script"
failed=0
same() {
    local got; got=$(WORD=word PATH=/bin timeout 20 "$harker" "$root" /bin/sh sh -c "$1" 2>&1) || got+=" [status $?]"
    if [[ "$got" == "$2" ]]; then printf 'ok: %s\n' "$1"; else printf 'FAILED: %s\n  wanted: %s\n  got:    %s\n' "$1" "$2" "$got"; failed=1; fi
}
same 'cat /etc/name' inside
same 'cat ../../../../../etc/name; cd /etc && cat name; cat ../../name || echo none' $'inside\ninside\ncat: can\'t open \'../../name\': No such file or directory\nnone'
same 'pwd; cd /system/bin; pwd' $'/\n/system/bin'
same 'id -u' 0
same 'readlink /bin/ls; readlink -f /bin/ls' $'/system/bin/busybox\n/system/bin/busybox'
same 'echo new > /data/file && mv /data/file /data/other && cat /data/other && ln -s /data/other /tmp/l && cat /tmp/l && rm /data/other /tmp/l && ls /data' $'new\nnew'
same 'mkdir -p /data/a/b && touch /data/a/b/c && ls /data/a/b' c
same 'mkdir /data/own && chown 1000:2000 /data/own && stat -c "%u %g" /data/own && chown :3 /data/own && stat -c "%u %g" /data/own /etc/name; chown 1 /nothing || true' $'1000 2000\n1000 3\n0 0\nchown: /nothing: No such file or directory'
same '/bin/hello argument; echo " $?"' '/bin/hello inside 8 1 argument word 7'
same 'mkdir -p /data/a_folder_with_a_name_that_makes_the_whole_of_it_longer_than_a_socket_can_have && cd /data/a_folder*/ && /bin/hello s $PWD/sock && ls && test -S sock && echo socket' $'0 sock\nsock2\nsocket'
same '/bin/hello @' '1 20 30 4000000000 -1 0 uid=20 gid=7'
same 'cd /bin; ./hello; echo " $?"' '/bin/hello inside 8 1 - word 7'
same '/bin/script one' 'script /bin/script one'
same 'seq 1 2000 | wc -l; echo x > /dev/null; ls /dev/null' $'2000\n/dev/null'
same '/bin/nothing; echo $?' $'sh: /bin/nothing: not found\n127'
same 'for i in $(seq 1 200); do /bin/true || echo bad; done; echo done' done
same 'grep -o hardware=harmou /proc/cmdline; cat /sys/fs/selinux/enforce; echo; cat /proc/self/attr/current | wc -c' $'hardware=harmou\n0\n12'
same 'test "$(cat "$(grep -m1 -o "/.*busybox" /proc/self/maps)" | wc -c)" -gt 1000 && echo read' read
same 'case "$(cat /proc/self/cmdline)" in cat*) echo its own;; esac' 'its own'
mkdir -p "$root/dev/input"; mkfifo "$root/dev/input/event1"; chmod 1601 "$root/dev/input/event1"
same 'stat -c "%F %t %T" /dev/input/event1' 'character special file d 41'
same 'echo a word > /dev/kmsg' ''
[[ "$(cat "$t/kmsg.log")" == "a word" ]] || { echo "FAILED: the kernel's log"; failed=1; }
gcc -O1 -o "$t/android" "$(dirname "$0")/android.c"
cat > "$t/project.c" <<'C'
#include <errno.h>
#include <fcntl.h>
#include <linux/fs.h>
#include <stdio.h>
#include <sys/ioctl.h>
int main(void) { struct fsxattr x; int f = open("/data", O_RDONLY); printf("%d %d", ioctl(f, FS_IOC_FSGETXATTR, &x), ioctl(f, FS_IOC_FSSETXATTR, &x)); printf(" %d\n", ioctl(f, 0xf546) && errno == ENOTTY); }
C
musl-gcc -O1 -idirafter /usr/include -idirafter "/usr/include/$(uname -m)-linux-gnu" -o "$root/bin/project" "$t/project.c"
got=$(PATH=/bin "$t/android" "$harker" "$root" /bin/project project) || true
echo "refused: $(cat "$t/refused.log" 2>/dev/null | head -n 5)"
if [[ "$got" == "0 0 1" ]]; then echo "ok: a file's project"; else echo "FAILED: a file's project: $got"; failed=1; fi
# News of a folder is news of HarmonyOS' folder, not of Android's of the same name.
cat > "$t/news.c" <<'C'
#include <fcntl.h>
#include <stdio.h>
#include <sys/inotify.h>
#include <unistd.h>
int main(void) { char b[512]; int n = inotify_init1(IN_NONBLOCK), w = inotify_add_watch(n, "/only_here", IN_CREATE); close(open("/only_here/file", O_CREAT | O_WRONLY, 0600)); printf("%d %d\n", w > 0, read(n, b, sizeof b) > 0); }
C
mkdir "$root/only_here"; musl-gcc -O1 -o "$root/bin/news" "$t/news.c"
same '/bin/news' '1 1'
# Where Android refuses a second name for a file, a second file takes its place.
got=$(PATH=/bin "$t/android" "$harker" "$root" /bin/sh sh -c 'echo a word > /data/one; chmod 640 /data/one; ln /data/one /data/two && cat /data/two && stat -c %a /data/two; ln /data/one /data/two 2> /dev/null || echo taken; rm /data/one /data/two' 2>&1) || true
if [[ "$got" == $'a word\n640\ntaken' ]]; then echo "ok: a second name"; else printf 'FAILED: a second name\n%s\n' "$got"; failed=1; fi
musl-gcc -O1 -o "$root/bin/init" "$(dirname "$0")/binder.c" -lpthread
got=$(timeout -s KILL 60 "$harker" "$root" /bin/init init) || failed=1
if [[ "$got" == $'call and answer\nthe caller\'s number\none-way\na file\nan object called back\nnews of its end\na child with its parent\'s binder\n32000 calls from 16 threads\na dead manager' ]]; then echo "ok: binder"; else printf 'FAILED: binder\n%s\n' "$got"; failed=1; fi
# A child that outlives init: nothing of HarmonyOS does.
cat > "$t/left.c" <<'C'
#include <unistd.h>
int main(void) { if (!fork()) { execl("/bin/sleep", "sleep", "77", (char *)0); _exit(1); } sleep(1); return 0; }
C
musl-gcc -O1 -o "$root/bin/init" "$t/left.c"; "$harker" "$root" /bin/init init; sleep 0.3
if pgrep -f 'sleep.* 77' > /dev/null; then echo "FAILED: a process outlived init"; failed=1; else echo "ok: nothing outlives init"; fi
"$harker" --self-test "$t"
if [[ -e "$t/harker-self-test" ]]; then echo "FAILED: the self-test left its file"; failed=1; fi
time PATH=/bin "$harker" "$root" /bin/sh sh -c 'for i in $(seq 1 500); do /bin/true; done'
exit $failed
