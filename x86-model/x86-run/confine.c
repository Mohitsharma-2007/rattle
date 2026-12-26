// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0
// Limits the stand-in process with Landlock, and checks or rewrites its calls.
#define _GNU_SOURCE
#include "confine.h"
#include <asm/ioctls.h>
#include <asm/termbits.h>
#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <limits.h>
#include <linux/capability.h>
#include <linux/close_range.h>
#include <linux/ethtool.h>
#include <linux/fs.h>
#include <linux/ioprio.h>
#include <linux/kd.h>
#include <linux/landlock.h>
#include <linux/netlink.h>
#include <linux/seccomp.h>
#include <linux/sockios.h>
#include <linux/vt.h>
#include <pthread.h>
#include <sched.h>
#include <signal.h>
#include <stdatomic.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/param.h>
#include <sys/prctl.h>
#include <sys/resource.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <sys/wait.h>
#include <unistd.h>

void must(int ok, const char *what) {
  if (ok) return;
  fprintf(stderr, "x86-run: host: %s: %s\n", what, strerror(errno));
  _exit(FAILED);
}

static char box[PATH_MAX], program[PATH_MAX];
static int online, processors, first_group;
static struct termios terminal;  // as the controlling terminal was at the start
static struct rlimit noted[2];    // on data and address space, which would stop the stand-in
static pthread_mutex_t limits_lock = PTHREAD_MUTEX_INITIALIZER;
static _Atomic long persona;
enum { SET_ID = S_ISUID | S_ISGID };

static void limits_lock_acquire(void) { pthread_mutex_lock(&limits_lock); }
static void limits_lock_release(void) { pthread_mutex_unlock(&limits_lock); }

// Landlock as of Linux 6.12, which older headers do not describe.
struct ruleset {
  uint64_t files, network, scopes;
};
enum { TRUNCATE = 1 << 14, IOCTL_DEV = 1 << 15 };
enum { ALL_FILES = 0xFFFF, ALL_NETWORK = 3, ALL_SCOPES = 3 };

// The version of Landlock, and the first for each subject (Linux 6.7, 6.10 and 6.12).
static long version;
enum { PORTS = 4, DEVICES, SCOPES };

static void allow(int rules, const char *path, uint64_t access) {
  struct landlock_path_beneath_attr rule = {access, open(path, O_PATH)};
  must(syscall(SYS_landlock_add_rule, rules, LANDLOCK_RULE_PATH_BENEATH, &rule, 0) == 0, path);
  close(rule.parent_fd);
}

static int within(const char *path, const char *folder) {
  size_t length = strlen(folder);
  if (strncmp(path, folder, length) != 0) return 0;
  return length == 1 || path[length] == '/' || path[length] == 0;
}

static void choose_box(const char *folder) {
  must(realpath(folder, box) != NULL, folder);
  errno = EPERM;
  must(!within(box, "/proc") && !within(box, "/sys") && !within("/dev/pts", box),
       "the box may not hold /dev/pts or lie in /proc or /sys");
}

// Everything outside /dev, which holds the user's terminals, and three places in it.
static void allow_reading(int rules) {
  allow(rules, "/", LANDLOCK_ACCESS_FS_READ_DIR);
  DIR *root = opendir("/");
  must(root != NULL, "/");
  for (struct dirent *entry; (entry = readdir(root)) != NULL;) {
    char name[PATH_MAX], path[PATH_MAX];
    snprintf(name, sizeof name, "/%s", entry->d_name);
    if (realpath(name, path) != NULL && !within("/dev", path) && !within(path, "/dev"))
      allow(rules, path, LANDLOCK_ACCESS_FS_READ_FILE);
  }
  closedir(root);
  const char *sources[] = {"/dev/random", "/dev/urandom", "/dev/shm"};
  for (int i = 0; i < 3; i++)
    if (access(sources[i], F_OK) == 0)
      allow(rules, sources[i],
            LANDLOCK_ACCESS_FS_READ_FILE | (i < 2 && version >= DEVICES ? IOCTL_DEV : 0));
}

// A file that takes the output may be opened again.
static void allow_output(int rules, int descriptor, const char *path) {
  struct stat target;
  if ((fcntl(descriptor, F_GETFL) & O_ACCMODE) == O_RDONLY) return;
  if (fstat(descriptor, &target) == 0 && S_ISREG(target.st_mode) && target.st_nlink != 0)
    allow(rules, path, LANDLOCK_ACCESS_FS_WRITE_FILE | TRUNCATE);
}

// Landlock also closes the memory and descriptors of other processes under /proc.
void confine(const char *folder, const char *file, long stack, int net, int cpus) {
  online = net;
  processors = cpus;
  first_group = getpgrp();
  if (folder[0] != 0) choose_box(folder);
  for (int i = 0; i < 3; i++)
    if (tcgetpgrp(i) >= 0) syscall(SYS_ioctl, i, TCGETS, &terminal);
  must(realpath(file, program) != NULL, file);
  struct rlimit limit;
  getrlimit(RLIMIT_STACK, &limit);
  limit.rlim_cur = MIN((rlim_t)stack, limit.rlim_max);
  must(setrlimit(RLIMIT_STACK, &limit) == 0, "stack limit");
  getrlimit(RLIMIT_DATA, &noted[0]), getrlimit(RLIMIT_AS, &noted[1]);
  // Prevent a forked stand-in from inheriting limits_lock held by a sibling serve thread.
  pthread_atfork(limits_lock_acquire, limits_lock_release, limits_lock_release);
  atomic_store_explicit(&persona, syscall(SYS_personality, ~0u), memory_order_relaxed);

  uint64_t devices = IOCTL_DEV | LANDLOCK_ACCESS_FS_MAKE_CHAR | LANDLOCK_ACCESS_FS_MAKE_BLOCK;
  errno = ENOTSUP;
  version = syscall(SYS_landlock_create_ruleset, NULL, 0, LANDLOCK_CREATE_RULESET_VERSION);
  must(version >= PORTS, "Linux 6.7 or later is needed, with Landlock turned on");
  struct ruleset handled = {ALL_FILES, net ? 0 : ALL_NETWORK, ALL_SCOPES};
  if (version < DEVICES) handled.files &= ~IOCTL_DEV;
  if (version < SCOPES) handled.scopes = 0;
  int rules = syscall(SYS_landlock_create_ruleset, &handled, sizeof handled, 0);
  must(rules >= 0, "landlock");
  uint64_t sink = LANDLOCK_ACCESS_FS_READ_FILE | LANDLOCK_ACCESS_FS_WRITE_FILE | IOCTL_DEV;
  sink &= handled.files;
  allow_reading(rules);
  allow(rules, "/dev/null", sink);
  allow(rules, "/dev/full", sink);
  allow(rules, "/dev/zero", sink);
  allow_output(rules, 1, "/dev/stdout");
  allow_output(rules, 2, "/dev/stderr");
  if (box[0] != 0) allow(rules, box, ALL_FILES & ~devices);
  must(prctl(PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) == 0, "prctl");
  must(syscall(SYS_landlock_restrict_self, rules, 0) == 0, "landlock");
  close(rules);

  struct __user_cap_header_struct self = {_LINUX_CAPABILITY_VERSION_3, 0};
  struct __user_cap_data_struct none[2] = {0};
  must(syscall(SYS_capset, &self, none) == 0, "capset");
}

long perform(long number, const long *a) {
  long result = syscall(number, a[0], a[1], a[2], a[3], a[4], a[5]);
  return result == -1 ? -errno : result;
}

struct job {
  long (*work)(const long *);
  const long *args;
  long result;
};

static void *run_job(void *argument) {
  struct job *job = argument;
  if (syscall(SYS_close_range, ~0u, ~0u, CLOSE_RANGE_UNSHARE) != 0) return NULL;
  job->result = job->work(job->args);
  syscall(SYS_close_range, 0, ~0u, 0);
  return NULL;
}

long apart(long (*work)(const long *), const long *args) {
  struct job job = {work, args, -ENOMEM};
  pthread_t thread;
  if (pthread_create(&thread, NULL, run_job, &job) != 0) return job.result;
  // Sleeping here would look like a blocked call.
  while (pthread_tryjoin_np(thread, NULL) != 0) sched_yield();
  return job.result;
}

// Landlock does not cover modes, owners and times. Such a change is made as fchmodat, fchownat or
// utimensat on a link to the opened target, and refused unless that is in the box or a memfd.
struct change {
  long number, directory, path, flags, first, second;
};

int in_box(const char *link) {
  char name[PATH_MAX] = "";
  if (readlink(link, name, sizeof name - 1) < 0) return 0;
  return strncmp(name, "/memfd:", 7) == 0 || (box[0] != 0 && within(name, box));
}

static long open_target(const struct change *c) {
  const char *path = (const char *)c->path;
  int itself = c->flags & AT_EMPTY_PATH && path != NULL && path[0] == 0;
  if (itself && (int)c->directory != AT_FDCWD) return perform(SYS_dup, (long[6]){c->directory});
  long how = c->flags & AT_SYMLINK_NOFOLLOW ? O_PATH | O_NOFOLLOW : O_PATH;
  return perform(SYS_openat, (long[6]){c->directory, (long)(itself ? "." : path), how});
}

static int sets_id(const struct change *c, const char *link) {
  struct stat target;
  if (c->number != SYS_fchmodat || !(c->first & SET_ID)) return 0;
  return stat(link, &target) != 0 || !S_ISDIR(target.st_mode);
}

// Runs apart, so the file checked is the file changed.
static long change_in_box(const long *argument) {
  const struct change *c = (const void *)argument;
  char link[64];
  long target = open_target(c);
  if (target < 0) return target;
  snprintf(link, sizeof link, "/proc/thread-self/fd/%ld", target);
  long args[6] = {AT_FDCWD, (long)link, c->first, c->second};
  return in_box(link) && !sets_id(c, link) ? perform(c->number, args) : -EPERM;
}

static long change(long number, long directory, long path, long flags, long first, long second) {
  struct change c = {number, directory, path, flags, first, second};
  if (flags & ~(AT_EMPTY_PATH | AT_SYMLINK_NOFOLLOW)) return -EINVAL;
  return apart(change_in_box, (const void *)&c);
}

static long change_open(long number, int descriptor, long first, long second) {
  if (fcntl(descriptor, F_GETFL) & O_PATH) return -EBADF;  // or closed
  return change(number, descriptor, (long)"", AT_EMPTY_PATH, first, second);
}

static int names_program(const char *path) {
  char own[64];
  snprintf(own, sizeof own, "/proc/%d/exe", getpid());
  return path != NULL && (strcmp(path, "/proc/self/exe") == 0 || strcmp(path, own) == 0);
}

static long read_link(long directory, const char *path, char *text, int size) {
  if (!names_program(path) || text == NULL || size <= 0)
    return perform(SYS_readlinkat, (long[6]){directory, (long)path, (long)text, size});
  size_t length = strnlen(program, size);
  memcpy(text, program, length);
  return length;
}

static long fetch(const long *a) {
  struct stat target;
  const char *path = names_program((char *)a[0]) ? program : (char *)a[0];
  if (access(path, X_OK) != 0 || stat(path, &target) != 0) return -errno;
  if (!S_ISREG(target.st_mode)) return -EACCES;
  long file = perform(SYS_open, (long[6]){(long)path, O_NONBLOCK});
  return file < 0 ? file : perform(SYS_pread64, (long[6]){file, a[1], a[2], a[3]});
}

static __thread char chosen[PATH_MAX];

static long choose(const char *path) {
  if (names_program(path)) path = program;
  if (realpath(path, chosen) == NULL) snprintf(chosen, sizeof chosen, "%s", path);
  return 0;
}

struct shown {
  const char *text;
  long size;
  char link[64];
  _Atomic int step;
};

// Holds the text in a table of its own until the guest has opened it.
static void *hold(void *argument) {
  struct shown *s = argument;
  int own = syscall(SYS_close_range, 0, ~0u, CLOSE_RANGE_UNSHARE) == 0;
  int file = own ? syscall(SYS_memfd_create, "", 0) : -1;
  if (file >= 0 && pwrite(file, s->text, s->size, 0) >= 0)
    snprintf(s->link, sizeof s->link, "/proc/self/task/%ld/fd/%d", syscall(SYS_gettid), file);
  for (s->step = 1; s->step == 1;) sched_yield();
  return NULL;
}

static long show(const char *text, long size, long flags) {
  struct shown s = {text, size, "", 0};
  pthread_t thread;
  if (pthread_create(&thread, NULL, hold, &s) != 0) return -ENOMEM;
  while (s.step == 0) sched_yield();
  long file = perform(SYS_open, (long[6]){(long)s.link, flags & (O_ACCMODE | O_PATH | O_CLOEXEC)});
  for (s.step = 2; pthread_tryjoin_np(thread, NULL) != 0;) sched_yield();
  return file;
}

static void never_runs(int signal) { (void)signal; }

// The signal stays blocked. Setting the default action would discard it.
static long reap(long handler, long flags) {
  struct sigaction action = {.sa_handler = handler == (long)SIG_IGN ? SIG_IGN : never_runs,
                             .sa_flags = flags & (SA_NOCLDSTOP | SA_NOCLDWAIT)};
  return sigaction(SIGCHLD, &action, NULL);
}

static int decimal(const char *digit) {
  int value = 0;
  while (*digit >= '0' && *digit <= '9') value = 10 * value + *digit++ - '0';
  return value;
}

// The folder shows the guest's descriptors in order.
static long list(const long *a) {
  DIR *descriptors = opendir("/proc/self/fd");
  if (descriptors == NULL) return -errno;
  long count = 0;
  for (struct dirent *entry; count < a[1] && (entry = readdir(descriptors)) != NULL;)
    if (entry->d_name[0] != '.' && fcntl(decimal(entry->d_name), F_GETFD) == 0)
      ((int *)a[0])[count++] = decimal(entry->d_name);
  closedir(descriptors);
  return count < a[1] ? count : -EMFILE;
}

static long become(const int *kept, long count) {
  struct sigaction old;
  sigaction(SIGCHLD, NULL, &old);
  reap((long)old.sa_handler, 0);
  prctl(PR_SET_DUMPABLE, 1);
  strcpy(program, chosen);
  long next = 0;
  for (long i = 0; i < count; next = kept[i++] + 1)
    if (next < kept[i]) syscall(SYS_close_range, next, kept[i] - 1, 0);
  return perform(SYS_close_range, (long[6]){next, ~0u});
}

// A terminal answers queries as if typed, so its settings can signal other programs. Signal keys
// may only go off and back on, and nothing new may strip input or stop writers.
static int alike(const struct termios *wanted, const struct termios *old) {
  int keys[] = {VINTR, VQUIT, VSUSP};
  for (int i = 0; i < 3; i++)
    if (wanted->c_cc[keys[i]] != 0 && wanted->c_cc[keys[i]] != old->c_cc[keys[i]]) return 0;
  return !(wanted->c_iflag & ~old->c_iflag & ISTRIP || wanted->c_lflag & ~old->c_lflag & TOSTOP);
}

static int child(int process) {
  return waitid(P_PID, process, &(siginfo_t){0}, WEXITED | WNOHANG | WNOWAIT) == 0;
}

// Landlock lets a guest inspect only guests, and the children of a guest are guests.
static int guest(int process) {
  long list[2];
  return syscall(SYS_get_robust_list, process, list, list + 1) == 0 || child(process);
}

static long signal_each(const long *a) {
  DIR *all = opendir("/proc");
  if (all == NULL) return -EPERM;
  int target = a[0], number = a[1], group = target ? -target : getpgrp(), parent = 0;
  long result = target == -1 ? 0 : -EPERM;
  for (struct dirent *entry; (entry = readdir(all)) != NULL;) {
    int process = decimal(entry->d_name);
    if (process == 0 || process == getpid()) continue;
    if ((target != -1 && getpgid(process) != group) || !guest(process)) continue;
    if (process == getppid()) parent = process;  // last, since its end may end the caller
    else kill(process, number);
    result = 0;
  }
  closedir(all);
  if (parent && parent == getppid()) kill(parent, number);
  return target != -1 && group == getpgrp() ? kill(getpid(), number) : result;
}

// As kill, for guests only. Landlock sees to that if it has scopes.
static long signal_guests(int target, unsigned number) {
  int checked = version >= SCOPES || number > 64 || (target > 0 && guest(target));
  long result = perform(SYS_kill, (long[6]){target, checked ? number : 0});
  if (checked || result == -ESRCH) return result;
  return target > 0 ? -EPERM : apart(signal_each, (long[]){target, number});
}

// An error unless the process is a guest. A free number may be given out at any time.
static long stranger(int process) {
  return version < SCOPES && process > 0 ? signal_guests(process, 0) : 0;
}

static long signal_by_descriptor(const long *a) {
  enum { GROUP = 4 };
  char path[64], text[256] = "";
  if (syscall(SYS_pidfd_send_signal, a[0], 0, NULL, a[3]) != 0) return -errno;
  snprintf(path, sizeof path, "/proc/thread-self/fdinfo/%d", (int)a[0]);
  int file = open(path, O_CLOEXEC);
  syscall(SYS_read, file, text, sizeof text - 1), close(file);
  char *line = strstr(text, "\nPid:\t");
  int process = line ? decimal(line + 6) : 0;
  return process > 1 ? signal_guests(a[3] & GROUP ? -process : process, a[1]) : -EPERM;
}

// Landlock may refuse the question.
static int is_terminal(int descriptor) { return isatty(descriptor) || errno == EACCES; }

static int foreign(int group) {
  return group != first_group && (group <= 1 || signal_guests(-group, 0) == -EPERM);
}

// Only the controlling terminal may be set or flushed, from its foreground, which passes only
// among guests. None may be adopted, resized, stopped, locked, sent a break, injected with
// keystrokes, made to signal its group, switched, or have its modem lines, packet mode or
// console modes set.
static int disturbs_terminal(const long *a) {
  long barred[] = {TIOCSCTTY, TIOCSWINSZ, FIOASYNC,    TCSBRKP,       TIOCSBRK, TIOCCBRK,
                   TIOCEXCL,  TIOCNXCL,   TIOCMBIS,    TIOCMBIC,      TIOCMSET, TIOCPKT,
                   TIOCSTI,   KDSETMODE, KDSKBMODE,   VT_ACTIVATE, VT_DISALLOCATE};
  for (size_t i = 0; i < sizeof barred / sizeof *barred; i++)
    if (a[1] == barred[i]) return is_terminal(a[0]);
  if ((a[1] == TCXONC && a[2] != TCOON) || (a[1] == TCSBRK && a[2] == 0)) return isatty(a[0]);
  if (a[1] == TIOCSPGRP && a[2] != 0)
    return isatty(a[0]) && (foreign(tcgetpgrp(a[0])) || foreign(*(int *)a[2]));
  long sets[] = {TCSETS, TCSETSW, TCSETSF, TCSETS2, TCSETSW2, TCSETSF2};
  int setting = 0, front = 0;
  for (int i = 0; i < 6; i++) setting |= a[1] == sets[i] && a[2] != 0;
  if (!setting && a[1] != TCFLSH) return 0;
  if (syscall(SYS_ioctl, a[0], TIOCGPGRP, &front) != 0) return isatty(a[0]);
  return front != getpgrp() || (setting && !alike((const struct termios *)a[2], &terminal));
}

// Landlock may let a descriptor signal a whole group.
static int signals_group(const long *a) {
  if (a[1] == F_SETOWN) return (int)a[2] < 0;
  return a[1] == F_SETFL && a[2] & O_ASYNC && is_terminal(a[0]);
}

static long watch(const long *a) {
  char full[PATH_MAX];
  if (!a[1]) return -EFAULT;
  if (!realpath((char *)a[1], full)) return -errno;
  if (within(full, "/dev") && !within(full, "/dev/shm")) return -EACCES;
  return perform(SYS_inotify_add_watch, a);
}

static long new_mode(long number, const long *a) {
  enum { CREATES = O_CREAT | (O_TMPFILE & ~O_DIRECTORY) };
  switch (number) {
  case SYS_creat:
  case SYS_mknod: return a[1];
  case SYS_mknodat: return a[2];
  case SYS_open: return a[1] & CREATES ? a[2] : 0;
  case SYS_openat: return a[2] & CREATES ? a[3] : 0;
  case SYS_openat2: return a[2] != 0 && a[3] >= 16 ? ((const long *)a[2])[1] : 0;
  default: return 0;
  }
}

// The first guest counts as the leader of a group that the runner leads.
static long set_group(const long *a) {
  if (a[0] == 0 && a[1] == 0 && getppid() == getpgrp() && getpgrp() == first_group) return 0;
  return (int)a[1] > 0 && foreign(a[1]) ? -EPERM : perform(SYS_setpgid, a);
}

// A stand-in needs two descriptors. It knows only its own limits and those of its children.
static long limits(int who, long resource, const struct rlimit *new, struct rlimit *old) {
  int own = who == 0 || who == getpid(), memory = resource == RLIMIT_AS || resource == RLIMIT_DATA;
  if (!own && !child(who)) return -EPERM;
  if (new && (memory ? !own : resource == RLIMIT_NOFILE && new->rlim_cur < 2)) return -EPERM;
  if (!own || !memory)
    return perform(SYS_prlimit64, (long[6]){who, resource, (long)new, (long)old});
  pthread_mutex_lock(&limits_lock);
  struct rlimit *now = &noted[resource == RLIMIT_AS];
  long result = 0;
  if (new && new->rlim_cur > new->rlim_max) result = -EINVAL;
  else if (new && new->rlim_max > now->rlim_max) result = -EPERM;
  else {
    if (old) *old = *now;
    if (new) *now = *new;
  }
  pthread_mutex_unlock(&limits_lock);
  return result;
}

static long impersonate(unsigned wanted) {
  if (wanted == ~0u) return atomic_load_explicit(&persona, memory_order_relaxed);
  return atomic_exchange_explicit(&persona, (long)wanted, memory_order_relaxed);
}

static long aim(int process, int thread, int number, const void *given) {
  siginfo_t info = {.si_code = AIMED, .si_pid = getpid(), .si_uid = getuid()};
  if (process <= 0 || thread <= 0) return -EINVAL;
  if (number == SIGSTOP) return -EPERM;
  // AIMED is this file's own encoding (confine.h): a guest that supplies it would forge a
  // thread-aimed SI_TKILL at the receiving guest, so only the encoding made here may carry it.
  if (given && ((const siginfo_t *)given)->si_code == AIMED) return -EPERM;
  if (given) memcpy(&info, given, 48);
  info.si_errno = thread;
  return stranger(process) ?: perform(SYS_rt_sigqueueinfo, (long[6]){process, number, (long)&info});
}

// A thread that is named is taken to be the caller. Groups and users may only be asked about.
static long prioritize(long number, const long *a, long thread) {
  if (a[0] == thread) return perform(number, (long[6]){thread, (int)a[1] < 0 ? a[1] : 0, a[2]});
  return number == SYS_getpriority || number == SYS_ioprio_get ? perform(number, a) : -EPERM;
}

static int real_time(int policy) {
  policy &= ~SCHED_RESET_ON_FORK;
  return policy == SCHED_FIFO || policy == SCHED_RR;
}

// The set is as large as the host's, or as the processors need.
static long affinity(const long *a) {
  long size = perform(SYS_sched_getaffinity, (long[6]){(int)a[0] < 0 ? a[0] : 0, a[1], a[2]});
  if (size < 0) return size;
  size = MAX(size, (processors + 63) / 64 * 8);
  if ((unsigned)a[1] < size) return -EINVAL;
  char *set = memset((char *)a[2], 0, size);
  for (int i = 0; i < processors; i++) setbit(set, i);
  return size;
}

static long first_processor(int *processor, int *node) {
  if (processor != NULL) *processor = 0;
  if (node != NULL) *node = 0;
  return 0;
}

// The message names no peer and sets no protocol option.
static int stays(struct msghdr *m) {
  struct cmsghdr *c = m->msg_control ? CMSG_FIRSTHDR(m) : NULL;
  while (c != NULL && c->cmsg_level == SOL_SOCKET) c = CMSG_NXTHDR(m, c);
  return (m->msg_name == NULL || m->msg_namelen == 0) && c == NULL;
}

// During the call, this word of the request at a[3] points to a[2], the copy of the buffer.
static long ask_network(const long *a, int word) {
  long *header = (long *)a[3], old = header[word];
  header[word] = a[2];
  long result = online ? perform(SYS_ioctl, (long[6]){a[0], a[1], a[3]}) : -EACCES;
  header[word] = old;
  return result;
}

// Linux ignores a bit past its table of descriptors, whose size is a power of two.
static long within_table(int count) {
  for (long size = 64; size < count; size *= 2) {
    long *set = calloc(size / 64 + 1, 8);
    if (set == NULL) return -ENOMEM;
    set[size / 64] = 1;
    long found = perform(SYS_select, (long[6]){size + 1, 0, 0, (long)set, (long)(long[2]){0}});
    found = found == 0 && set[size / 64];
    free(set);
    if (found) return size;
  }
  return count < 0 ? -EINVAL : count;
}

static int among(long value, const long *list) {
  while (*list && *list != value) list++;
  return *list != 0;
}

// The owner of a user namespace needs no capabilities for these.
static const long network_changes[] = {
    SIOCSIFFLAGS,   SIOCSIFADDR,   SIOCSIFDSTADDR, SIOCSIFBRDADDR, SIOCSIFNAME, SIOCSIFHWADDR,
    SIOCSIFNETMASK, SIOCSIFTXQLEN, SIOCSIFMTU,     SIOCSARP,       SIOCDARP,    0};

static const long link_queries[] = {
    ETHTOOL_GSET,      ETHTOOL_GDRVINFO,    ETHTOOL_GWOL,          ETHTOOL_GLINK,
    ETHTOOL_GTSO,      ETHTOOL_GRINGPARAM,  ETHTOOL_GPERMADDR,     ETHTOOL_GUFO,
    ETHTOOL_GGSO,      ETHTOOL_GFLAGS,      ETHTOOL_GGRO,          ETHTOOL_GRXRINGS,
    ETHTOOL_GCHANNELS, ETHTOOL_GET_TS_INFO, ETHTOOL_GLINKSETTINGS, 0};

static const long port_filters[] = {SO_ATTACH_REUSEPORT_CBPF, SO_ATTACH_REUSEPORT_EBPF,
                                    SO_DETACH_REUSEPORT_BPF, 0};

long answer(long number, const long *a) {
  enum { FCHMODAT2 = 452, STATMOUNT = 457, LISTMOUNT, WIRELESS_NAME = 0x8B01 };
  enum { SETXATTRAT = 463, GETXATTRAT, REMOVEXATTRAT = 466, OPEN_TREE_ATTR, FILE_SETATTR = 469 };
  enum { SET_MDWE = 65, SET_VMA = 0x53564D41, CLONE_TREE = 1 };
  if (new_mode(number, a) & SET_ID) return -EPERM;
  switch (number) {
  case SYS_chmod: return change(SYS_fchmodat, AT_FDCWD, a[0], 0, a[1], 0);
  case SYS_fchmod: return change_open(SYS_fchmodat, a[0], a[1], 0);
  case SYS_fchmodat: return change(SYS_fchmodat, a[0], a[1], 0, a[2], 0);
  case FCHMODAT2: return change(SYS_fchmodat, a[0], a[1], a[3], a[2], 0);
  case SYS_chown: return change(SYS_fchownat, AT_FDCWD, a[0], 0, a[1], a[2]);
  case SYS_fchown: return change_open(SYS_fchownat, a[0], a[1], a[2]);
  case SYS_lchown: return change(SYS_fchownat, AT_FDCWD, a[0], AT_SYMLINK_NOFOLLOW, a[1], a[2]);
  case SYS_fchownat: return change(SYS_fchownat, a[0], a[1], a[4], a[2], a[3]);
  case SYS_utimensat:
    if (a[1] != 0) return change(SYS_utimensat, a[0], a[1], a[3], a[2], 0);
    return a[3] != 0 ? -EINVAL : change_open(SYS_utimensat, a[0], a[2], 0);
  case SYS_setxattr:
  case SYS_lsetxattr:
  case SYS_fsetxattr:
  case SYS_removexattr:
  case SYS_lremovexattr:
  case SYS_fremovexattr:
  case SETXATTRAT:
  case REMOVEXATTRAT:
  case SYS_landlock_create_ruleset: return -ENOTSUP;
  case GETXATTRAT: return perform(number, (long[6]){a[0], a[1], a[2], a[3], (long)(a + 4), 16});
  case SYS_add_key:
  case SYS_request_key:
  case SYS_keyctl:
  case SYS_shmget:
  case SYS_shmctl:
  case SYS_semget:
  case SYS_semop:
  case SYS_semtimedop:
  case SYS_semctl:
  case SYS_msgget:
  case SYS_msgsnd:
  case SYS_msgrcv:
  case SYS_msgctl:
  case SYS_mq_open ... SYS_mq_getsetattr:
  case STATMOUNT:
  case LISTMOUNT:
  case SYS_utime:
  case SYS_utimes:
  case SYS_futimesat: return -ENOSYS;
  case SYS_signalfd:
  case SYS_signalfd4: return -EMFILE;
  case SYS_prctl:
    if (a[0] == PR_SET_MM || a[0] == PR_SCHED_CORE || (a[0] == PR_SET_PDEATHSIG && a[1] == SIGSTOP))
      return -EPERM;
    if (a[0] == SET_MDWE) return -EINVAL;
    // Other guests could no longer tell that this is one.
    if (a[0] == PR_SET_DUMPABLE && a[1] == 0 && version < SCOPES) return 0;
    return a[0] == SET_VMA || a[0] == PR_SET_PTRACER ? 0 : perform(number, a);
  // The model runs filters.
  case SYS_seccomp:
    if (a[0] == SECCOMP_SET_MODE_STRICT) return a[1] || a[2] || prctl(PR_GET_SECCOMP) ? -EINVAL : 0;
    return a[0] == SECCOMP_SET_MODE_FILTER && a[2] ? 0 : perform(number, a);
  case SYS_sched_setaffinity: return a[2] || !(unsigned)a[1] ? 0 : -EFAULT;
  case SYS_sync:
  case SYS_msync: return 0;
  case SYS_syslog:
  case SYS_process_vm_readv:
  case SYS_process_vm_writev:
  case SYS_unshare:
  case SYS_setns:
  case SYS_mount:
  case SYS_umount2:
  case SYS_pivot_root:
  case SYS_move_mount ... SYS_fspick:
  case SYS_mount_setattr:
  case OPEN_TREE_ATTR:
  case SYS_pidfd_getfd:
  case FILE_SETATTR:
  case SYS_sethostname:
  case SYS_setdomainname: return -EPERM;
  case SYS_open_tree: return a[2] & CLONE_TREE ? -EPERM : perform(number, a);
  case SYS_fcntl:
    // A later host may have more commands, and has none for -1.
    if (a[1] > F_SET_RW_HINT) return perform(number, (long[6]){a[0], -1});
    if (a[1] == F_SETSIG || a[1] == F_SETOWN_EX || a[1] == F_SETLEASE || a[1] == F_NOTIFY)
      return -EPERM;
    if (a[1] == F_SETOWN && stranger(a[2])) return -EPERM;
    return signals_group(a) || a[1] == F_SET_RW_HINT ? -EPERM : perform(number, a);
  // An odd sixth argument asks how many descriptors Linux looks at. The model keeps the masks.
  case SYS_select: return a[5] & 1 ? within_table(a[0]) : perform(number, a);
  case SYS_pselect6: return perform(number, (long[6]){a[0], a[1], a[2], a[3], a[4]});
  case SYS_ppoll: return perform(number, (long[6]){a[0], a[1], a[2]});
  case SYS_inotify_add_watch: return watch(a);
  case SYS_ioctl:
    if (a[1] != (unsigned)a[1]) return -EINVAL;
    // The copy of a buffer has a limited size.
    if (a[1] == SIOCGIFCONF) *(int *)a[3] = MIN(*(int *)a[3], 1 << 20);
    if (a[1] == SIOCGIFCONF) return ask_network(a, 1);
    if (a[1] == SIOCETHTOOL)
      return among(*(unsigned *)a[2], link_queries) ? ask_network(a, 2) : -EPERM;
    if ((a[1] == SIOCGARP || a[1] == WIRELESS_NAME) && !online) return -EACCES;
    // PROCMAP_QUERY would show the mappings of the runner.
    if (a[1] == _IOWR('f', 17, char[104])) return -ENOTTY;
    // FS_IOC_FIEMAP could write past the copy of its buffer.
    if (a[1] == _IOWR('f', 11, char[32])) return -EOPNOTSUPP;
    if (a[1] == FS_IOC_SETFLAGS || a[1] == FS_IOC_FSSETXATTR || a[1] == TIOCSLCKTRMIOS)
      return -EPERM;
    if (a[1] == SIOCGSKNS || among(a[1], network_changes)) return -EPERM;
    return disturbs_terminal(a) ? -EPERM : perform(number, a);
  // Linux hangs up a process group that is orphaned while a member is stopped.
  case SYS_kill: return (int)a[1] == SIGSTOP ? -EPERM : signal_guests(a[0], a[1]);
  case SYS_rt_sigqueueinfo:
    if ((int)a[1] == SIGSTOP || (a[2] && ((const siginfo_t *)a[2])->si_code == AIMED)) return -EPERM;
    return stranger(a[0]) ?: perform(number, a);
  case SYS_pidfd_send_signal:
    if ((int)a[1] == SIGSTOP || a[2]) return -EPERM;
    return version >= SCOPES ? perform(number, a) : apart(signal_by_descriptor, a);
  case SYS_tkill: return aim(a[0], a[0], a[1], NULL);
  case SYS_tgkill: return aim(a[0], a[1], a[2], NULL);
  case SYS_rt_tgsigqueueinfo: return a[3] ? aim(a[0], a[1], a[2], (void *)a[3]) : -EFAULT;
  case SYS_getrlimit: return limits(0, a[0], NULL, (void *)a[1]) ?: a[1] ? 0 : -EFAULT;
  case SYS_setrlimit: return a[1] ? limits(0, a[0], (void *)a[1], NULL) : -EFAULT;
  case SYS_prlimit64: return limits(a[0], a[1], (void *)a[2], (void *)a[3]);
  case SYS_personality: return impersonate(a[0]);
  case SYS_close_range: return perform(number, (long[6]){a[0], a[1], a[2] & ~CLOSE_RANGE_UNSHARE});
  case SYS_setpgid: return set_group(a);
  case FETCH: return apart(fetch, a);
  case LIST: return apart(list, a);
  case CHOOSE: return choose((char *)a[0]);
  case BECOME: return become((int *)a[0], a[1]);
  case SHOW: return show((char *)a[0], a[1], a[2]);
  case REAP: return reap(a[0], a[1]);
  // The host does not know the numbers of the guest's threads.
  case SYS_sched_getparam:
  case SYS_sched_setparam:
  case SYS_sched_setscheduler:
  case SYS_sched_getscheduler:
  case SYS_sched_setattr:
  case SYS_sched_getattr:
  case SYS_sched_rr_get_interval:
    if (number == SYS_sched_setscheduler && real_time(a[1])) return -EPERM;
    // The policy follows the size. The copy has a[3] bytes, only 4 if Linux refuses the size.
    if (number == SYS_sched_setattr && a[3] > 4 && real_time(((int *)a[1])[1])) return -EPERM;
    return perform(number, (long[6]){(int)a[0] < 0 ? a[0] : 0, a[1], a[2], a[3]});
  case SYS_getpriority:
  case SYS_setpriority: return prioritize(number, a, PRIO_PROCESS);
  case SYS_ioprio_get:
  case SYS_ioprio_set: return prioritize(number, a, IOPRIO_WHO_PROCESS);
  case SYS_clock_gettime:
  case SYS_clock_getres:
    return perform(number, (long[6]){(int)a[0] < 0 && a[0] & 4 ? a[0] | ~7 : a[0], a[1]});
  case SYS_sched_getaffinity: return affinity(a);
  // The host does not have the guest's addresses, so it is asked about one of its own.
  case SYS_get_mempolicy:
    return perform(number, (long[6]){a[0], a[1], a[2], a[3] ? (long)a : 0, a[4]});
  case SYS_getcpu: return first_processor((int *)a[0], (int *)a[1]);
  case SYS_socket:
    if (a[0] == AF_NETLINK && a[2] != NETLINK_ROUTE) return -EPROTONOSUPPORT;
    if (a[0] != AF_UNIX && a[0] != AF_INET && a[0] != AF_INET6 && a[0] != AF_NETLINK)
      return -EAFNOSUPPORT;
    return online && (a[1] & 15) != SOCK_PACKET ? perform(number, a) : -EAFNOSUPPORT;
  case SYS_socketpair: return a[0] == AF_UNIX ? perform(number, a) : -EOPNOTSUPP;
  // Landlock covers at most bind and connect on TCP, and abstract names.
  case SYS_accept:
  case SYS_accept4:
  case SYS_bind:
  case SYS_listen:
  case SYS_connect: return online ? perform(number, a) : -EACCES;
  case SYS_sendto:
    return online || a[4] == 0 || (unsigned int)a[5] == 0 ? perform(number, a) : -EACCES;
  case SYS_sendmsg: return online || stays((struct msghdr *)a[1]) ? perform(number, a) : -EACCES;
  case SYS_setsockopt:
    // Rebuild the filter's header from the count in a[5] and the address in a[3].
    if (a[1] == SOL_SOCKET && a[2] == SO_ATTACH_FILTER)
      return perform(number, (long[6]){a[0], a[1], a[2], (long)(long[]){a[5], a[3]}, 16});
    // These act on an interface, or on all sockets that share a port.
    if (a[1] == SOL_PACKET || (a[1] == SOL_SOCKET && among(a[2], port_filters))) return -EPERM;
    return online || a[1] == SOL_SOCKET ? perform(number, a) : -EACCES;
  case SYS_readlink: return read_link(AT_FDCWD, (char *)a[0], (char *)a[1], a[2]);
  case SYS_readlinkat: return read_link(a[0], (char *)a[1], (char *)a[2], a[3]);
  default: return perform(number, a);
  }
}
