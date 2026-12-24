// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

// Runs single instructions on this processor and writes what each one did.
//
//   record FORMS INPUTS OUT
//
// FORMS is forms.tsv. Each line that says "compare" runs INPUTS times, from states that depend on
// nothing but the line's number and the input's. OUT gets a header and then one struct Record per run,
// which x86-compare replays on the model.
//
// The instruction lies in a page of INT3. A signal handler puts the state in the frame that the kernel
// restores, so sigreturn starts the instruction with every register set. The next signal, from the INT3
// behind it or from a fault, brings the state back. Linux on x86-64 with AVX alone.

#define _GNU_SOURCE
#include <cpuid.h>
#include <fcntl.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/ucontext.h>
#include <unistd.h>

// These three are known to forms.tsv's writer and to the comparer too.
#define DATA 0x10000000ul
#define CODE 0x20000000ul
#define START (CODE + 0x800)

#define DATA_BYTES 256
#define CODE_BYTES 4096
#define MAX_FORMS 20000
#define STATUS_FLAGS 0x8D5ul
#define NO_FAULT 0xFFFFFFFFu

struct State {
  uint64_t gpr[16]; // in the order of the encoding: rax, rcx, rdx, rbx, rsp, rbp, rsi, rdi, r8 to r15
  uint64_t rip;
  uint64_t flags;
  uint32_t mxcsr;
  uint32_t zero;
  uint8_t ymm[16][32];
  uint8_t memory[DATA_BYTES];
};

struct Record {
  uint32_t line;  // of forms.tsv, from 0
  uint32_t fault; // the vector, or NO_FAULT
  struct State before, after;
};

struct Header {
  char magic[8];
  char vendor[12];
  uint32_t signature; // CPUID leaf 1, EAX
  uint32_t record_bytes;
  uint32_t zero;
};

_Static_assert(sizeof(struct State) == 920, "x86-compare reads these sizes");
_Static_assert(sizeof(struct Record) == 1848, "x86-compare reads these sizes");
_Static_assert(sizeof(struct Header) == 32, "x86-compare reads these sizes");

struct Form {
  uint32_t line;
  uint8_t bytes[15];
  uint8_t length;
};

static struct Form forms[MAX_FORMS];
static size_t form_count;
static size_t inputs;
static int out;

static struct Record records[256];
static size_t held;
static size_t next_run;
static int running;

static const int gpr_places[16] = {REG_RAX, REG_RCX, REG_RDX, REG_RBX, REG_RSP, REG_RBP,
                                   REG_RSI, REG_RDI, REG_R8,  REG_R9,  REG_R10, REG_R11,
                                   REG_R12, REG_R13, REG_R14, REG_R15};

static void die(const char *why) {
  // from the handler too, so no stdio
  (void)!write(2, "record: ", 8);
  (void)!write(2, why, strlen(why));
  (void)!write(2, "\n", 1);
  _exit(2);
}

static void write_all(const void *data, size_t bytes) {
  const char *at = data;
  while (bytes != 0) {
    ssize_t n = write(out, at, bytes);
    if (n <= 0) die("cannot write the output");
    at += n;
    bytes -= (size_t)n;
  }
}

// ---- inputs ----

static uint64_t seed;

// SplitMix64
static uint64_t draw(void) {
  uint64_t z = (seed += 0x9E3779B97F4A7C15u);
  z = (z ^ (z >> 30)) * 0xBF58476D1CE4E5B9u;
  z = (z ^ (z >> 27)) * 0x94D049BB133111EBu;
  return z ^ (z >> 31);
}

static uint64_t below(uint64_t n) { return draw() % n; }

#define PICK(list) ((list)[below(sizeof(list) / sizeof(*(list)))])

static uint64_t integer(void) {
  static const uint64_t edges[] = {0,          1,          2,           3,          7,
                                   8,          15,         16,          31,         32,
                                   33,         63,         64,          65,         0x7F,
                                   0x80,       0xFF,       0x100,       0x7FFF,     0x8000,
                                   0xFFFF,     0x10000,    0x7FFFFFFF,  0x80000000, 0xFFFFFFFF,
                                   1ull << 32, 1ull << 62, INT64_MAX,   1ull << 63, UINT64_MAX,
                                   UINT64_MAX - 1};
  switch (below(4)) {
  case 0:
    return draw();
  case 1:
    return draw() >> below(64);
  case 2:
    return -(draw() >> below(64));
  default:
    return PICK(edges);
  }
}

static uint32_t single(void) {
  static const uint32_t edges[] = {0,          0x80000000, 0x3F800000, 0xBF800000, 0x7F800000, 0xFF800000,
                                   0x7FC00000, 0xFFC00000, 0x7F800001, 0xFFA00000, 0x00000001, 0x807FFFFF,
                                   0x00800000, 0x7F7FFFFF, 0x3F000000, 0x4F000000, 0xCF000000, 0x5F000000,
                                   0xDF000000, 0x4B000000, 0x4EFFFFFF, 0x3FC00000, 0x40200000};
  uint32_t x = (uint32_t)draw();
  switch (below(4)) {
  case 0:
    return PICK(edges);
  case 1:
    return x;
  default: // near one, so that sums cancel and products stay in range
    return (x & 0x807FFFFF) | (uint32_t)(119 + below(40)) << 23;
  }
}

static uint64_t real(void) {
  static const uint64_t edges[] = {
      0,                  1ull << 63,         0x3FF0000000000000, 0xBFF0000000000000, 0x7FF0000000000000,
      0xFFF0000000000000, 0x7FF8000000000000, 0xFFF8000000000000, 0x7FF0000000000001, 0xFFF4000000000000,
      1,                  0x800FFFFFFFFFFFFF, 0x0010000000000000, 0x7FEFFFFFFFFFFFFF, 0x3FE0000000000000,
      0x41E0000000000000, 0xC1E0000000000000, 0x41DFFFFFFFC00000, 0x43E0000000000000, 0xC3E0000000000000,
      0x4330000000000000, 0x47EFFFFFE0000000, 0x47F0000000000000, 0x3690000000000000, 0x3FF8000000000000};
  uint64_t x = draw();
  switch (below(4)) {
  case 0:
    return PICK(edges);
  case 1:
    return x;
  default:
    return (x & 0x800FFFFFFFFFFFFF) | (1015 + below(72)) << 52;
  }
}

static uint8_t small(void) {
  static const uint8_t edges[] = {0, 1, 0x7F, 0x80, 0x81, 0xFF};
  return below(2) ? PICK(edges) : (uint8_t)draw();
}

// Fills whole vectors with one kind of number, as the instructions take them.
static void fill(uint8_t *to, size_t bytes, unsigned kind) {
  for (size_t at = 0; at < bytes; at += 8) {
    uint64_t x = 0;
    switch (kind) {
    case 0:
      x = real();
      break;
    case 1:
      x = single() | (uint64_t)single() << 32;
      break;
    case 2:
      x = integer();
      break;
    default:
      for (int i = 0; i < 8; i++) x = x << 8 | small();
    }
    memcpy(to + at, &x, 8);
  }
}

static void choose(struct State *s, size_t form, size_t input) {
  seed = form * 1000003 + input;
  draw();
  memset(s, 0, sizeof *s);
  for (int i = 0; i < 16; i++) s->gpr[i] = integer();
  // Where memory operands point, the index of some, and where indirect jumps go.
  s->gpr[3] = s->gpr[5] = s->gpr[12] = s->gpr[13] = DATA + 32;
  s->gpr[9] = below(4);
  s->gpr[14] = CODE + 0x100 + below(256);
  s->gpr[4] = DATA + 240;
  // The high half of most dividends is the sign of the low one, or else every division overflows.
  if (input % 3 != 0) s->gpr[2] = input % 3 == 1 ? 0 : (uint64_t)((int64_t)s->gpr[0] >> 63);
  s->rip = START;
  s->flags = draw() & STATUS_FLAGS;
  // Every exception is masked, and denormal numbers count: what programs run under. Some inputs round
  // another way, and some find exceptions already noted.
  s->mxcsr = 0x1F80 | (input % 4 == 1 ? (uint32_t)below(4) << 13 : 0) | (below(2) ? (uint32_t)below(64) : 0);
  unsigned kind = (unsigned)(input % 4);
  for (int i = 0; i < 16; i++) fill(s->ymm[i], 32, below(8) == 0 ? (unsigned)below(4) : kind);
  // Equal lanes, for comparisons.
  for (int i = 0; i < 8; i++) {
    size_t lane = 8 * below(4);
    memcpy(s->ymm[below(16)] + lane, s->ymm[below(16)] + lane, 8);
  }
  fill(s->memory, DATA_BYTES, kind);
  // Memory that holds rax, for compare-and-swap.
  if (input % 5 == 2)
    for (int i = 0; i < DATA_BYTES; i += 8) memcpy(s->memory + i, &s->gpr[0], 8);
  uint64_t back = CODE + 0x400;
  memcpy(s->memory + 240, &back, 8);
}

// ---- the frame ----

// The layout of XSAVE's standard form, which the kernel uses for signal frames.
#define XSTATE_BV 512
static uint32_t high_halves; // where AVX's part starts, by CPUID

static void put(ucontext_t *u, const struct State *s) {
  uint8_t *area = (uint8_t *)u->uc_mcontext.fpregs;
  uint64_t parts;
  for (int i = 0; i < 16; i++) u->uc_mcontext.gregs[gpr_places[i]] = (greg_t)s->gpr[i];
  u->uc_mcontext.gregs[REG_RIP] = (greg_t)s->rip;
  greg_t *flags = &u->uc_mcontext.gregs[REG_EFL];
  *flags = (greg_t)(((uint64_t)*flags & ~(STATUS_FLAGS | 0x10400)) | s->flags);
  memcpy(area + 24, &s->mxcsr, 4);
  for (int i = 0; i < 16; i++) {
    memcpy(area + 160 + 16 * i, s->ymm[i], 16);
    memcpy(area + high_halves + 16 * i, s->ymm[i] + 16, 16);
  }
  memcpy(&parts, area + XSTATE_BV, 8);
  parts |= 6;
  memcpy(area + XSTATE_BV, &parts, 8);
  memcpy((void *)DATA, s->memory, DATA_BYTES);
}

static void get(const ucontext_t *u, struct State *s) {
  const uint8_t *area = (const uint8_t *)u->uc_mcontext.fpregs;
  uint64_t parts;
  memset(s, 0, sizeof *s);
  for (int i = 0; i < 16; i++) s->gpr[i] = (uint64_t)u->uc_mcontext.gregs[gpr_places[i]];
  s->rip = (uint64_t)u->uc_mcontext.gregs[REG_RIP];
  s->flags = (uint64_t)u->uc_mcontext.gregs[REG_EFL] & (STATUS_FLAGS | 0x400);
  memcpy(&s->mxcsr, area + 24, 4);
  // A part whose bit is clear holds zeros, whatever the area says.
  memcpy(&parts, area + XSTATE_BV, 8);
  for (int i = 0; i < 16; i++) {
    if (parts & 2) memcpy(s->ymm[i], area + 160 + 16 * i, 16);
    if (parts & 4) memcpy(s->ymm[i] + 16, area + high_halves + 16 * i, 16);
  }
  memcpy(s->memory, (void *)DATA, DATA_BYTES);
}

static void finish(const ucontext_t *u) {
  struct Record *r = &records[held];
  uint64_t trap = (uint64_t)u->uc_mcontext.gregs[REG_TRAPNO];
  get(u, &r->after);
  if (r->after.rip - CODE > CODE_BYTES) die("an instruction left its page");
  if (trap == 3) {
    r->fault = NO_FAULT;
    r->after.rip -= 1; // of INT3
  } else {
    r->fault = (uint32_t)trap;
  }
  if (++held == sizeof records / sizeof *records) {
    write_all(records, sizeof records);
    held = 0;
  }
}

static void on_signal(int number, siginfo_t *info, void *context) {
  ucontext_t *u = context;
  (void)number;
  (void)info;
  if (running) finish(u);
  running = 1;
  if (next_run == form_count * inputs) {
    write_all(records, held * sizeof *records);
    _exit(close(out) == 0 ? 0 : 2);
  }
  const struct Form *form = &forms[next_run / inputs];
  size_t input = next_run++ % inputs;
  struct Record *r = &records[held];
  if (input == 0) {
    memset((void *)START, 0xCC, 16);
    memcpy((void *)START, form->bytes, form->length);
  }
  r->line = form->line;
  choose(&r->before, form->line, input);
  put(u, &r->before);
}

// ---- setup ----

static void read_forms(const char *path) {
  static char line[4096];
  FILE *file = fopen(path, "r");
  if (!file) die("cannot open the forms");
  for (uint32_t number = 0; fgets(line, sizeof line, file); number++) {
    strtok(line, "\t");
    char *hex = strtok(NULL, "\t"), *what = strtok(NULL, "\n");
    if (!hex || !what) die("a line of the forms isn't name, bytes and what to do");
    if (strcmp(what, "compare") != 0) continue;
    if (form_count == MAX_FORMS) die("too many forms");
    struct Form *form = &forms[form_count++];
    size_t length = strlen(hex) / 2;
    if (length == 0 || length > 15) die("a form's length");
    form->line = number;
    form->length = (uint8_t)length;
    for (size_t i = 0; i < length; i++) {
      char digits[3] = {hex[2 * i], hex[2 * i + 1], 0}, *end;
      form->bytes[i] = (uint8_t)strtoul(digits, &end, 16);
      if (*end) die("a form's bytes");
    }
  }
  fclose(file);
  if (form_count == 0) die("no forms");
}

static void map(uintptr_t at, size_t bytes, int protection, int filler) {
  void *p = mmap((void *)at, bytes, PROT_READ | PROT_WRITE | protection,
                 MAP_PRIVATE | MAP_ANONYMOUS | MAP_FIXED_NOREPLACE, -1, 0);
  if (p != (void *)at) die("cannot map memory at a fixed place");
  memset(p, filler, bytes);
}

int main(int argc, char **argv) {
  static uint8_t stack[1 << 17];
  uint32_t a, b, c, d;
  struct Header header = {.magic = "x86cmp1", .record_bytes = sizeof(struct Record)};

  if (argc != 4) die("usage: record FORMS INPUTS OUT");
  read_forms(argv[1]);
  inputs = strtoul(argv[2], NULL, 10);
  if (inputs == 0) die("no inputs");
  if (!__builtin_cpu_supports("x86-64-v3")) die("this processor lacks x86-64-v3, so nothing ran");

  __cpuid(0, a, b, c, d);
  memcpy(header.vendor, &b, 4);
  memcpy(header.vendor + 4, &d, 4);
  memcpy(header.vendor + 8, &c, 4);
  __cpuid(1, header.signature, b, c, d);
  __cpuid_count(0xD, 2, a, high_halves, c, d);

  out = open(argv[3], O_WRONLY | O_CREAT | O_TRUNC, 0666);
  if (out < 0) die("cannot open the output");
  write_all(&header, sizeof header);
  map(DATA, CODE_BYTES, 0, 0);
  map(CODE, CODE_BYTES, PROT_EXEC, 0xCC);

  stack_t alternate = {.ss_sp = stack, .ss_size = sizeof stack};
  if (sigaltstack(&alternate, NULL) != 0) die("sigaltstack");
  struct sigaction action = {.sa_sigaction = on_signal, .sa_flags = SA_SIGINFO | SA_ONSTACK};
  sigfillset(&action.sa_mask);
  static const int signals[] = {SIGTRAP, SIGFPE, SIGILL, SIGSEGV, SIGBUS};
  for (size_t i = 0; i < sizeof signals / sizeof *signals; i++)
    if (sigaction(signals[i], &action, NULL) != 0) die("sigaction");
  printf("%zu forms, %zu inputs each, on %.12s %08x\n", form_count, inputs, header.vendor, header.signature);
  fflush(stdout);
  __asm__ volatile("int3");
  die("the handler came back");
}
