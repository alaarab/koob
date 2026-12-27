// Count user-mode instructions from exec through exit, including worker threads.
// The parent never execs, so its copy of the event stays disabled.
#include <linux/perf_event.h>
#include <stdio.h>
#include <sys/syscall.h>
#include <sys/wait.h>
#include <unistd.h>

int main(int argc, char **argv) {
    if (argc < 2) return 2;
    struct perf_event_attr event = {
        .size = sizeof event,
        .type = PERF_TYPE_HARDWARE,
        .config = PERF_COUNT_HW_INSTRUCTIONS,
        .disabled = 1, .enable_on_exec = 1, .inherit = 1,
        .exclude_kernel = 1, .exclude_hv = 1,
    };
    int fd = syscall(SYS_perf_event_open, &event, 0, -1, -1, PERF_FLAG_FD_CLOEXEC);
    if (fd < 0) {
        perror("perf_event_open");
        return 1;
    }
    pid_t pid = fork();
    if (pid == 0) {
        execvp(argv[1], argv + 1);
        perror(argv[1]);
        _exit(127);
    }
    int status;
    if (pid < 0 || waitpid(pid, &status, 0) != pid || !WIFEXITED(status)) return 1;
    unsigned long long n;
    if (read(fd, &n, sizeof n) != sizeof n || !n) {
        fprintf(stderr, "No instruction count\n");
        return 1;
    }
    fprintf(stderr, "%llu\n", n);
    return WEXITSTATUS(status);
}
