/* android PROGRAM ARGUMENTS: runs it with what Android's rules refuse an app, for tests on a computer. Seen in the logs of a phone:
 * a second name for a file, and all questions about a file but the common ones, answer "permission denied". */
#include <errno.h>
#include <linux/audit.h>
#include <linux/filter.h>
#include <linux/seccomp.h>
#include <stddef.h>
#include <stdio.h>
#include <sys/prctl.h>
#include <sys/syscall.h>
#include <unistd.h>

#define AT(field) offsetof(struct seccomp_data, field)
#define DENY BPF_STMT(BPF_RET | BPF_K, SECCOMP_RET_ERRNO | EACCES)
#define NOT(v) BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, v, 0, 1), DENY
int main(int n, char **a) {
    struct sock_filter f[] = {
        BPF_STMT(BPF_LD | BPF_W | BPF_ABS, AT(nr)),
        NOT(SYS_linkat),
        BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, SYS_ioctl, 1, 0),
        BPF_STMT(BPF_RET | BPF_K, SECCOMP_RET_ALLOW),
        BPF_STMT(BPF_LD | BPF_W | BPF_ABS, AT(args[1])),
        /* Projects of sizes, a file's flags, and f2fs' own. */
        NOT(0x801c581f), NOT(0x401c5820), NOT(0x80086601), NOT(0x40086602), NOT(0xf546), NOT(0x8004f50c),
        BPF_STMT(BPF_RET | BPF_K, SECCOMP_RET_ALLOW),
    };
    struct sock_fprog p = {sizeof f / sizeof *f, f};
    if (n < 2 || prctl(PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) || prctl(PR_SET_SECCOMP, SECCOMP_MODE_FILTER, &p)) { perror("android"); return 1; }
    execvp(a[1], a + 1);
    perror(a[1]);
    return 127;
}
