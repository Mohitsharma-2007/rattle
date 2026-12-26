// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0
// Routes the guest's system calls to a stand-in process, which owns the guest's files, directory
// and process number. It shares with the runner only struct shared and descriptor 2.
#define _GNU_SOURCE
#include "confine.h"
#include "maps.h"
#include "timers.h"
#include <cpuid.h>
#include <elf.h>
#include <errno.h>
#include <fcntl.h>
#include <lean/lean.h>
#include <linux/close_range.h>
#include <malloc.h>
#include <poll.h>
#include <pthread.h>
#include <sched.h>
#include <semaphore.h>
#include <signal.h>
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/auxv.h>
#include <sys/mman.h>
#include <sys/prctl.h>
#include <sys/resource.h>
#include <sys/shm.h>
#include <sys/signalfd.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <time.h>
#include <unistd.h>

enum { ROOM = 1 << 23, ROOMS = 10, HEARD = 64 };

// From host_start on, one for each thread allowed and a last for the requests of maps.h.
static uint64_t lines = 1;
#define SPARE (lines - 1)

// Linux never raises this signal itself. It cuts short a call of the stand-in.
enum { INTERRUPT = SIGSTKFLT };

// One thread of the stand-in and the call it is making, with room for a buffer per argument.
struct line {
  sem_t asked, answered;
  long thread, number, args[6], result, raised;
  atomic_int begun, cut;  // a wait for `listening` is outside what has begun
  char rooms[ROOMS][ROOM];
} __attribute__((aligned(4096)));

// The memory shared by one runner and its stand-in, at the same address in both.
static struct shared {
  int status;
  atomic_int signal;  // how both end; read by watch while the runner may still set it
  sem_t over;
  atomic_int runner;
  sem_t listening;  // held to take signals, and to look at or shorten mapped files
  atomic_uint heard, passed, changed;
  siginfo_t signals[HEARD];
  struct line lines[];
} *shared;

static size_t shared_size(void) { return sizeof *shared + lines * sizeof *shared->lines; }

static atomic_int stand_in;

// The signals that this process holds for the guest.
static sigset_t held;

static void await(sem_t *event) {
  while (sem_wait(event) != 0) continue;
}

static void move_in(struct shared *fresh) {
  must(mremap(fresh, shared_size(), shared_size(), MREMAP_MAYMOVE | MREMAP_FIXED, shared) == shared,
       "mremap");
}

// Raw system calls, because glibc refuses signals 32 and 33.
static _Noreturn void end(void) {
  int number = shared->signal;
  if (number == 0) _exit(shared->status);
  uint64_t default_action[4] = {0}, mask = 1ull << (number - 1);
  if (mask & 0x418004FC) prctl(PR_SET_DUMPABLE, 0);  // the signals that dump core
  syscall(SYS_rt_sigaction, number, default_action, NULL, sizeof mask);
  syscall(SYS_rt_sigprocmask, SIG_UNBLOCK, &mask, NULL, sizeof mask);
  syscall(SYS_tgkill, getpid(), syscall(SYS_gettid), number);
  _exit(128 + number);
}

static int take(siginfo_t *found) {
  return syscall(SYS_rt_sigtimedwait, &held, found, &(struct timespec){0, 0}, 8) > 0;
}

// Moves signals from the stand-in to the shared list. With mine, one from itself is only returned.
static int listen_once(int mine) {
  int raised = 0;
  for (siginfo_t found; shared->heard - shared->passed < HEARD && take(&found);) {
    if (found.si_code < 0) ((long *)&found)[15] = found.si_errno, found.si_errno = 0;
    if (found.si_code == AIMED) found.si_code = SI_TKILL;
    if (mine && found.si_code == SI_USER && found.si_pid == getpid()) raised = found.si_signo;
    else shared->signals[shared->heard % HEARD] = found, shared->heard++;
  }
  return raised;
}

// Ends this process after the other one, using descriptors that the guest does not share.
// The stand-in also listens for signals, and may get another runner.
static void *watch(void *signals) {
  must(syscall(SYS_close_range, 0, ~0u, CLOSE_RANGE_UNSHARE) == 0, "close_range");
  struct pollfd events[] = {{-1, POLLIN, 0}, {signals ? signalfd(-1, signals, 0) : -1, POLLIN, 0}};
  atomic_int *other = signals ? &shared->runner : &stand_in;
  for (int watched = 0;; poll(events, 2, 1000)) {
    if (watched != *other)
      close(events[0].fd), events[0].fd = syscall(SYS_pidfd_open, watched = *other, 0);
    else if (events[0].fd < 0 || events[0].revents != 0) end();
    if (signals == NULL) continue;
    await(&shared->listening);
    listen_once(0);
    sem_post(&shared->listening);
    usleep(100);
  }
}

static void start_thread(void *(*work)(void *), void *argument) {
  pthread_t thread;
  errno = pthread_create(&thread, NULL, work, argument);
  must(errno == 0,
       "cannot start a thread: lower --threads, or raise ulimit -u, -v or the cgroup limit");
}

// The stand-in.

static void serve_all(void);

static long probe(const long *unused) { return (void)unused, open("/", O_PATH); }

// The arguments are flags, room for a descriptor, and the memory of the child.
// Limitation (#136): fork() runs while watch, end_when_told, and sibling serve threads exist,
// and the child continues without execve() (calling move_in and pthread_create). This is not
// strictly POSIX async-signal-safe: sibling serve threads that released shared->listening to
// run answer() may still hold glibc internal locks (e.g. allocator locks) at fork time.
// confine.c guards its own noted[] lock with pthread_atfork, and persona is atomic.
static long fork_stand_in(struct line *line) {
  if (line->args[1] && apart(probe, NULL) < 0) return -EMFILE;
  struct shared *fresh = shmat(line->args[2], NULL, 0);
  if (fresh == (void *)-1) return -ENOMEM;
  await(&shared->listening);
  fresh->changed = shared->changed;
  pid_t child = fork();
  if (child == 0) move_in(fresh), serve_all();
  sem_post(&shared->listening);
  shmdt(fresh);
  if (line->args[1] && child > 0) *(int *)line->args[1] = syscall(SYS_pidfd_open, child, 0);
  return child < 0 ? -EAGAIN : child;
}

static __thread struct line *serving;

// Linux is about to make the call again. It ends instead, with the result inside the kernel.
// A close at that point has yet to be made.
static void interrupt(int signal, siginfo_t *info, void *context) {
  greg_t *r = ((ucontext_t *)context)->uc_mcontext.gregs;
  (void)signal, (void)info;
  if (serving && serving->cut && r[REG_RIP] + 2 == r[REG_RCX] && r[REG_RAX] == serving->number
      && serving->number != SYS_close
      && (serving->number != SYS_futex || r[REG_RDI] == serving->args[0]))
    r[REG_RIP] += 2, r[REG_RAX] = -512;
}

// Signals that a call causes are heard before it is answered. Linux sends SIGPIPE and SIGXFSZ to
// the calling thread, so no other line can take them.
static void call(struct line *line) {
  int kills = line->number == SYS_kill || line->number == SYS_pidfd_send_signal;
  await(&shared->listening);
  if (line->number == SYS_futex) locate(&line->args[0]), locate(&line->args[4]);
  int alone = kills || may_shorten(line->number, line->args);
  if (!keep_maps(line->number, line->args, &line->result)) {
    if (!alone) sem_post(&shared->listening);
    line->begun = 1;
    line->result = answer(line->number, line->args);
    line->begun = 0;
    if (line->result == -EINTR && line->cut && line->number == SYS_futex) line->result = -516;
    if (!alone) await(&shared->listening);
  }
  shared->changed = note_change(line->number, line->args, line->result);
  line->raised = listen_once(line != &shared->lines[SPARE]);
  sem_post(&shared->listening);
}

static void *serve(void *argument) {
  struct line *line = serving = argument;
  line->thread = syscall(SYS_gettid);
  for (;;) {
    sem_post(&line->answered);
    await(&line->asked);
    if (line->number == SYS_clone) line->result = fork_stand_in(line);
    else call(line);
  }
  return NULL;
}

static void *end_when_told(void *unused) {
  (void)unused;
  await(&shared->over);
  end();
}

static void serve_all(void) {
  start_thread(watch, &held);
  prctl(PR_SET_PDEATHSIG, 0);
  start_thread(end_when_told, NULL);
  for (size_t i = 1; i < lines; i++) start_thread(serve, &shared->lines[i]);
  serve(&shared->lines[0]);
}

// The first request gives the arguments of host_start, and memory that holds all lines.
static void stand_in_main(void) {
  struct sigaction action = {.sa_sigaction = interrupt, .sa_flags = SA_SIGINFO | SA_RESTART};
  sigaction(INTERRUPT, &action, NULL);
  sigdelset(&held, INTERRUPT);
  sigprocmask(SIG_SETMASK, &held, NULL);

  mallopt(M_ARENA_MAX, 1);  // glibc opens files to manage more
  struct line *first = &shared->lines[0];
  prctl(PR_SET_PDEATHSIG, SIGKILL);
  if (getppid() != shared->runner) end();
  await(&first->asked);
  long *given = first->args;
  struct shared *all = shmat(given[0], (void *)given[1], 0);
  must(all != (void *)-1, "shmat");
  confine(first->rooms[0], first->rooms[1], given[2], given[3], given[4]);
  lines = given[5];
  shmdt(shared);
  shared = all;
  serve_all();
}

// The runner's side.

static int *asking, *overdue, copied, turns;

// The stand-ins of children that have no runner of their own yet, by line.
#define NEW_CHILD lines
static struct child {
  struct shared *memory;
  int number, end;
} *children;

// The memory goes away with the last process that has it.
static struct shared *new_memory(long *name) {
  *name = shmget(IPC_PRIVATE, shared_size(), SHM_NORESERVE | 0600);
  if (*name < 0) return NULL;
  struct shared *fresh = shmat(*name, NULL, 0);
  shmctl(*name, IPC_RMID, NULL);
  if (fresh == (void *)-1) return NULL;
  fresh->status = FAILED;
  fresh->runner = getpid();
  sem_init(&fresh->listening, 1, 1);
  sem_init(&fresh->over, 1, 0);
  for (size_t i = 0; i < lines; i++) {
    sem_init(&fresh->lines[i].asked, 1, 0);
    sem_init(&fresh->lines[i].answered, 1, 0);
  }
  return fresh;
}

static void check_space(void) {
  struct rlimit space;
  getrlimit(RLIMIT_AS, &space);
  errno = ENOMEM;
  must(space.rlim_cur >= (4ul << 30) + (lines - 1) * ROOMS * ROOM,
       "needs 4 GiB of address space and 80 MiB a thread: lower --threads or raise ulimit -v");
}

static struct shared *needed_memory(long *name) {
  struct shared *fresh = new_memory(name);
  must(fresh != NULL, "needs 80 MiB of shared memory a thread: lower --threads or raise the limits "
                      "(sysctl shmmax, shmall, overcommit_memory)");
  return fresh;
}

static uint64_t blocked, ignored;

// Faults, children and job control are the runner's own.
static void hold_signals(void) {
  for (long number = 1, action[4]; number <= 64; number++)
    if (syscall(SYS_rt_sigaction, number, NULL, action, 8) == 0 && action[0] == (long)SIG_IGN)
      ignored |= 1ul << (number - 1);
  int own[] = {SIGILL, SIGABRT, SIGBUS, SIGFPE, SIGSEGV, SIGCHLD, SIGTSTP, SIGTTIN, SIGTTOU};
  for (size_t i = 0; i < sizeof own / sizeof *own; i++) sigdelset(&held, own[i]);
  syscall(SYS_rt_sigprocmask, SIG_SETMASK, &held, &blocked, 8);
}

// Lean's run time exits by itself when it runs out of memory.
static void give_up(void) {
  shared->signal = 0;
  _exit(FAILED);
}

static char inherited[1024];

// Notes the guest's descriptors, and keeps the files of the Lean runtime off 0 to 2.
static void note_descriptors(void) {
  syscall(SYS_close_range, sizeof inherited, ~0u, 0);
  for (size_t i = 0; i < sizeof inherited; i++) inherited[i] = fcntl(i, F_GETFD) >= 0;
  for (int i = 0; i < 3; i++)
    if (!inherited[i]) open("/dev/null", O_RDWR);
}

// Forks before the Lean runtime has threads or files.
__attribute__((constructor)) static void first_stand_in(int count, char **args) {
  struct rlimit files;
  getrlimit(RLIMIT_NOFILE, &files);
  errno = EMFILE;
  must(files.rlim_cur >= 16, "needs a limit of at least 16 open files: raise ulimit -n");
  if (count > 1 && strcmp(args[1], "--boot") == 0) return note_descriptors();
  check_space();
  atexit(give_up);
  if (count < 2) {
    shared = mmap(NULL, offsetof(struct shared, lines), PROT_READ | PROT_WRITE,
                  MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    must(shared != MAP_FAILED, "mmap");
    return note_descriptors();
  }
  int self = syscall(SYS_pidfd_open, getpid(), 0);
  must(self >= 0, "the system call pidfd_open is needed");
  close(self);
  shared = needed_memory(&(long){0});
  sigfillset(&held);
  pid_t child = fork();
  must(child >= 0, "fork");
  if (child == 0) stand_in_main();
  stand_in = child;
  note_descriptors();
  turns = syscall(SYS_memfd_create, "", 0);
  hold_signals();
  signal(SIGCHLD, SIG_IGN);
}

static int answered(struct line *line, long microseconds) {
  if (microseconds == 0) return sem_trywait(&line->answered) == 0;
  struct timespec limit;
  clock_gettime(CLOCK_REALTIME, &limit);
  long nanoseconds = limit.tv_nsec + microseconds * 1000;
  limit.tv_sec += nanoseconds / 1000000000;
  limit.tv_nsec = nanoseconds % 1000000000;
  return sem_timedwait(&line->answered, &limit) == 0;
}

static int ended(int end) { return end < 0 || poll(&(struct pollfd){end, POLLIN, 0}, 1, 0) > 0; }

// Once the lines are open, a process whose partner vanishes counts as killed.
static void await_lines(struct shared *fresh, int end, int watch_end) {
  for (size_t i = 0; i < lines; i++)
    while (!answered(&fresh->lines[i], 1000) && !(watch_end && ended(end))) continue;
  fresh->signal = SIGKILL;
}

// A child has its own folder and descriptors and no new namespace, and sends SIGCHLD to its maker
// when it ends.
static void fork_child(struct line *line) {
  enum { NAMESPACES = CLONE_NEWNS | CLONE_NEWCGROUP | CLONE_NEWUTS | CLONE_NEWIPC | CLONE_NEWUSER
                      | CLONE_NEWPID | CLONE_NEWNET };
  enum { SHARING = CLONE_FS | CLONE_FILES | CLONE_PARENT };
  int usual = (line->args[0] & (CSIGNAL | SHARING | NAMESPACES)) == SIGCHLD;
  struct shared *fresh = usual ? new_memory(&line->args[2]) : NULL;
  line->result = line->args[0] & NAMESPACES ? -EPERM : -EAGAIN;
  if (fresh) sem_post(&line->asked), await(&line->answered);
  int number = line->result;
  sem_post(&line->answered);
  if (number < 0) return (void)shmdt(fresh);
  int end = syscall(SYS_pidfd_open, number, 0);
  must(end >= 0 || errno == ESRCH, "pidfd_open");
  children[NEW_CHILD] = (struct child){fresh, number, end};
  await_lines(fresh, end, 1);
}

static void forget(struct child *child) {
  if (child->memory) {
    shmdt(child->memory);
    if (child->end >= 0) close(child->end);
  }
  child->memory = NULL;
}

static struct line *line_at(uint64_t index) {
  errno = ERANGE;
  must(index < lines, "line");
  return children[index].memory ? children[index].memory->lines : &shared->lines[index];
}

static int serves(uint64_t index) {
  return children[index].memory ? children[index].number : stand_in;
}

// Leaves the answer to be collected.
static int has_answer(struct line *line, long microseconds) {
  return answered(line, microseconds) && sem_post(&line->answered) == 0;
}

// The line's thread waits for an event. A call that causes it directly changes this state at once.
static int asleep(int index) {
  char path[64], text[256];
  snprintf(path, sizeof path, "/proc/%d/task/%ld/status", serves(index), line_at(index)->thread);
  FILE *status = fopen(path, "r");
  must(status != NULL || errno == ENOENT, path);
  if (status == NULL) return 0;
  text[fread(text, 1, sizeof text - 1, status)] = 0;
  fclose(status);
  return strstr(text, "\nState:\tS") != NULL;
}

// The number of blocked calls, or -1 if a call is making progress. A call that does so beyond
// the limit counts as blocked from then on, since it may wait for a lock held by a blocked call.
static int blocked_calls(time_t limit) {
  int blocked = 0;
  for (size_t i = 0; i < lines; i++) {
    struct line *line = line_at(i);
    if (!asking[i] || has_answer(line, 0)) continue;
    int waits = overdue[i] || (line->begun && asleep(i) && line->begun);
    if (has_answer(line, waits ? 0 : 50)) continue;
    if (!waits) {
      overdue[i] = time(NULL) > limit;
      return -1;
    }
    blocked++;
  }
  return blocked;
}

// Waits until every call has ended or is blocked. One call may unblock another, so two counts in
// a row must agree.
static void settle(void) {
  time_t limit = time(NULL) + 2;
  int before = -1, now = blocked_calls(limit);
  while (now != 0 && (now < 0 || now != before)) {
    before = now;
    now = blocked_calls(limit);
  }
}

static char *room(uint64_t index, uint64_t arg, uint64_t size) {
  struct line *line = line_at(index);
  must(arg < ROOMS && size <= ROOM, "room");
  return line->rooms[arg];
}

static siginfo_t *news;  // room for host_hear

// The stand-in has mapped nothing since the fork, so a place that is free here is free there.
lean_obj_res host_start(b_lean_obj_arg folder, b_lean_obj_arg file, uint64_t stack, uint8_t net,
                        uint64_t threads, uint64_t processors) {
  struct shared *old = shared;
  struct line *first = old->lines;
  first->args[5] = lines = threads + 1;
  check_space();
  first->args[1] = (long)(shared = needed_memory(&first->args[0]));
  asking = calloc(lines + 1, sizeof *asking);
  overdue = calloc(lines, sizeof *overdue);
  children = calloc(lines + 1, sizeof *children);
  news = calloc(2 * HEARD + lines, sizeof *news);
  must(asking && overdue && children && news, "calloc");
  snprintf(first->rooms[0], ROOM, "%s", lean_string_cstr(folder));
  snprintf(first->rooms[1], ROOM, "%s", lean_string_cstr(file));
  first->args[2] = stack;
  first->args[3] = net;
  first->args[4] = processors;
  start_thread(watch, NULL);
  sem_post(&first->asked);
  await_lines(shared, -1, 0);
  shmdt(old);
  return lean_box(0);
}

uint64_t host_lines(void) { return lines; }

lean_obj_res host_yield(void) {
  int null = open("/dev/null", O_RDWR);
  must(null >= 0, "/dev/null");
  for (size_t i = 0; i < sizeof inherited; i++)
    if (inherited[i] && i != 2) dup2(null, i);
  if ((size_t)null >= sizeof inherited || !inherited[null]) close(null);
  return lean_box(0);
}

// The stand-in ends first, so that its files are closed when the runner has ended.
lean_obj_res host_end(uint8_t status, uint8_t signal) {
  int started = shared->signal != 0;
  shared->status = status;
  shared->signal = signal;
  sem_post(&shared->over);
  if (started) sleep(5);  // watch cuts this short
  end();
}

// Every stand-in has its own memory at the address of `shared`.
uint64_t host_room_address(uint64_t index, uint64_t arg) {
  return (uint64_t)shared->lines[line_at(index) == &shared->lines[index] ? index : 0].rooms[arg];
}

lean_obj_res host_put(uint64_t index, uint64_t arg, b_lean_obj_arg bytes) {
  size_t size = lean_sarray_size(bytes);
  memcpy(room(index, arg, size), lean_sarray_cptr(bytes), size);
  return lean_box(0);
}

lean_obj_res host_get(uint64_t index, uint64_t arg, uint64_t size) {
  lean_object *bytes = lean_alloc_sarray(1, size, size);
  memcpy(lean_sarray_cptr(bytes), room(index, arg, size), size);
  return bytes;
}

// A vfork child cannot fork or map files, and its timers stay in its stand-in.
lean_obj_res host_ask(uint64_t index, uint64_t number, uint64_t a, uint64_t b, uint64_t c,
                      uint64_t d, uint64_t e, uint64_t f) {
  struct line *line = line_at(index);
  line->number = number;
  long args[6] = {a, b, c, d, e, f};
  memcpy(line->args, args, sizeof args);
  line->begun = line->cut = line->raised = overdue[index] = 0;
  asking[index] = 1;
  int vforked = children[number == NAME ? ~a : index].memory != NULL;
  if (vforked && (number == SYS_clone || number == NAME))
    line->result = -ENOMEM, sem_post(&line->answered);
  else if (number == SYS_clone) fork_child(line);
  else if (!vforked && keep_time(number, args, &line->result)) sem_post(&line->answered);
  else sem_post(&line->asked);
  while (index == SPARE && !has_answer(line, 1000)) continue;
  settle();
  return lean_box(0);
}

// SIGKILL ended a stand-in early. The parent learns of it once the child has gone its own way.
static int struck(void) {
  for (size_t i = 0; i <= NEW_CHILD; i++)
    if (children[i].memory && ended(children[i].end)) return 1;
  return 0;
}

uint8_t host_answered(uint64_t index, uint32_t microseconds) {
  struct line *line = line_at(index);
  int waits = line->number == SYS_wait4 || line->number == SYS_waitid;
  return has_answer(line, microseconds) && !(waits && struck());
}

// The stand-in of a vfork child may be killed before it answers.
uint64_t host_result(uint64_t index) {
  asking[index] = 0;
  while (!answered(line_at(index), 1000))
    if (children[index].memory && ended(children[index].end)) return -EINTR;
  return line_at(index)->result;
}

lean_obj_res host_attach_vfork_child(uint64_t index) {
  children[index] = children[NEW_CHILD];
  children[NEW_CHILD].memory = NULL;
  return lean_box(0);
}

// Limitation (#136): fork() runs while the watch thread (and Lean runtime) are active, and the
// child continues without execve() (calling forget_timers/free and pthread_create). Full POSIX
// fork-safety would require a redesign (e.g. spawning a fresh process or fork before threading).
uint8_t host_fork_runner(uint64_t index) {
  struct child *child = &children[index];
  if (child->memory == NULL) return 0;
  pid_t copy = fork();
  if (copy < 0) {
    perror("x86-run: host: fork failed, so the new process ends with status 125");
    child->memory->signal = 0;
  }
  if (copy != 0) {
    child->memory->runner = copy;
    asking[index] = 0;
    forget(child);
    return 0;
  }
  move_in(child->memory);
  stand_in = child->number;
  for (size_t i = 0; i <= NEW_CHILD; i++) forget(&children[i]);
  memset(asking, 0, lines * sizeof *asking);
  forget_timers();  // fork keeps no timers
  shared->signal = 0;
  start_thread(watch, NULL);
  shared->signal = SIGKILL;
  return copied = 1;
}

uint64_t host_raised(uint64_t index) { return line_at(index)->raised; }

lean_obj_res host_maps(uint64_t number, uint64_t a, uint64_t b, b_lean_obj_arg page) {
  if (number == REPORT && !shared->changed) return lean_alloc_sarray(1, 0, 0);
  host_put(SPARE, 1, page);
  host_ask(SPARE, number, a, b, host_room_address(SPARE, 1), host_room_address(SPARE, 0), 0, 0);
  long result = host_result(SPARE);
  errno = -result;
  must(result >= 0, "storing to a mapped file");
  return host_get(SPARE, 0, result);
}

// Holding on to the page makes the next write to the frame copy it.
uint8_t host_renewed(uint64_t frame, lean_obj_arg page) {
  static struct seen { uint64_t frame; lean_object *page; } seen[1 << 22];
  struct seen *slot = &seen[frame % (1 << 22)], old = *slot;
  *slot = (struct seen){frame, page};
  if (old.page) lean_dec(old.page);
  return old.page != page || old.frame != frame;
}

uint64_t host_inherited(uint8_t ignoring) { return ignoring ? ignored : blocked; }

// What a terminal sends reaches the stand-in too, unless it has left the group, and the runner's
// own writes concern no guest. Stand-ins are kept from signalling a runner. Others address only
// the first one.
static int passes(siginfo_t *found) {
  int number = found->si_signo;
  if (found->si_code == SI_TIMER) return describe_timer(found);
  if (found->si_code != SI_KERNEL) return !copied && found->si_pid != getpid();
  if (!copied && getpgid(stand_in) != getpgrp()) return 1;
  return number == SIGALRM || number == SIGVTALRM || number == SIGPROF || number == SIGXCPU;
}

// One signal for a vfork child. Only SIGKILL ends its stand-in.
static int hear_child(struct child *child, siginfo_t *found) {
  struct shared *from = child->memory;
  if (from == NULL) return 0;
  if (from->passed != from->heard) *found = from->signals[from->passed % HEARD], from->passed++;
  else if (ended(child->end)) *found = (siginfo_t){.si_signo = SIGKILL};
  else return 0;
  ((long *)found)[15] = child->number;
  return 1;
}

// Lets a signal to a process group reach every member, and the stand-in list what it got.
static void catch_up(void) {
  setpgid(-1, 1);  // fails, after waiting for the kernel's lock on tasks, which the sender holds
  host_ask(SPARE, LET_GO, 0, 0, 0, 0, 0, 0);
  host_result(SPARE);
}

lean_obj_res host_turn(uint8_t starts) {
  while (lockf(turns, starts ? F_LOCK : F_ULOCK, 0) != 0) must(errno == EINTR, "lockf");
  if (starts) catch_up();
  return lean_box(0);
}

// A signal that both processes got counts once, unless more than HEARD are queued.
lean_obj_res host_hear(void) {
  siginfo_t *found = news, own[HEARD];
  size_t count = withdrawn_timer(found), mine = 0;
  for (int sent = 0;; sent = 0, catch_up()) {
    for (; shared->passed != shared->heard && count < HEARD; shared->passed++)
      sent |= (found[count++] = shared->signals[shared->passed % HEARD]).si_code == SI_USER;
    while (mine < HEARD && take(&own[mine]))
      sent |= own[mine].si_code == SI_USER, mine += passes(&own[mine]);
    if (!sent) break;
  }
  for (size_t i = 0, k; i < count; i++) {
    for (k = 0; k < mine && memcmp(&own[k], &found[i], sizeof *own) != 0;) k++;
    if (k < mine) own[k].si_signo = -1;
  }
  for (size_t k = 0; k < mine; k++)
    if (own[k].si_signo > 0) found[count++] = own[k];
  for (size_t i = 0; i < lines; i++) count += hear_child(&children[i], &found[count]);
  lean_object *bytes = lean_alloc_sarray(1, count * sizeof *found, count * sizeof *found);
  memcpy(lean_sarray_cptr(bytes), found, count * sizeof *found);
  return bytes;
}

lean_obj_res host_taken(uint32_t timer, uint32_t count) {
  note_overrun(timer, count);
  return lean_box(0);
}

lean_obj_res host_interrupt(uint64_t index) {
  struct line *line = line_at(index);
  line->cut = 1;
  int gone = children[index].memory && ended(children[index].end);  // its number may be reused
  if (!gone && !has_answer(line, 0)) syscall(SYS_tgkill, serves(index), line->thread, INTERRUPT);
  settle();
  return lean_box(0);
}

// The calls of the old program end first.
lean_obj_res host_exec(uint64_t index, b_lean_obj_arg kept) {
  for (size_t i = 0; i < lines; i++) {
    while (asking[i] && !has_answer(line_at(i), 1000)) host_interrupt(i);
    if (asking[i]) host_result(i);
  }
  host_put(index, 0, kept);
  host_ask(index, BECOME, host_room_address(index, 0), lean_sarray_size(kept) / 4, 0, 0, 0, 0);
  must((errno = -host_result(index)) == 0, "execve");
  return lean_box(0);
}

// The section headers come last in the image.
lean_obj_res host_vdso(void) {
  const Elf64_Ehdr *image = (const Elf64_Ehdr *)getauxval(AT_SYSINFO_EHDR);
  size_t size = image ? image->e_shoff + image->e_shnum * image->e_shentsize : 0;
  lean_object *bytes = lean_alloc_sarray(1, size, size);
  if (image) memcpy(lean_sarray_cptr(bytes), image, size);
  return bytes;
}

uint32_t host_cpuid(uint32_t leaf, uint32_t subleaf, uint8_t part) {
  uint32_t r[4];
  __cpuid_count(leaf, subleaf, r[0], r[1], r[2], r[3]);
  return r[part % 4];
}
