// Run only in an ephemeral official macOS worker; no user service or state.
#include <errno.h>
#include <libproc.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <sys/proc_info.h>
#include <sys/types.h>
#include <sys/wait.h>
#include <unistd.h>

static void one(const char *mode, int iteration, int wait_exit, int ssh) {
    int ready[2];
    if (pipe(ready)) exit(2);
    pid_t child = fork();
    if (child < 0) exit(3);
    if (child == 0) {
        close(ready[0]);
        if (setpgid(0, 0)) _exit(4);
        alarm(5);
        if (write(ready[1], "r", 1) != 1) _exit(5);
        close(ready[1]);
        if (ssh) {
            execl("/usr/bin/ssh", "ssh", "-V", (char *)NULL);
            _exit(6);
        }
        _exit(0);
    }
    close(ready[1]);
    char value;
    if (read(ready[0], &value, 1) != 1) exit(7);
    close(ready[0]);
    siginfo_t info = {0};
    int seen = 0;
    for (int i = 0; i < (wait_exit ? 2000 : 1); i++) {
        info = (siginfo_t){0};
        if (waitid(P_PID, child, &info, WEXITED | WNOHANG | WNOWAIT)) exit(8);
        seen = info.si_pid == child;
        if (seen || !wait_exit) break;
        usleep(1000);
    }
    errno = 0;
    int killed = kill(-child, SIGKILL), kill_error = errno;
    pid_t members[2] = {0};
    errno = 0;
    int count = proc_listpgrppids(child, members, sizeof members), list_error = errno;
    struct proc_bsdinfo bsd = {0};
    errno = 0;
    int bytes = proc_pidinfo(child, PROC_PIDTBSDINFO, 0, &bsd, sizeof bsd), info_error = errno;
    printf("{\"mode\":\"%s\",\"iteration\":%d,\"child\":%d,\"waitidExit\":%d,\"killReturn\":%d,\"killErrno\":%d,\"groupCount\":%d,\"groupErrno\":%d,\"members\":[%d,%d],\"bsdBytes\":%d,\"bsdErrno\":%d,\"bsdPid\":%u,\"bsdGroup\":%u,\"bsdStatus\":%u}\n",
        mode, iteration, child, seen, killed, kill_error, count, list_error,
        members[0], members[1], bytes, info_error, bsd.pbi_pid, bsd.pbi_pgid, bsd.pbi_status);
    fflush(stdout);
    int status;
    if (waitpid(child, &status, 0) != child) exit(9);
}
int main(void) {
    for (int i = 0; i < 32; i++) one("exit-confirmed", i, 1, 0);
    for (int i = 0; i < 32; i++) one("exit-race", i, 0, 0);
    for (int i = 0; i < 8; i++) one("ssh-version-exit-confirmed", i, 1, 1);
    return 0;
}
