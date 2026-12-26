// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

#include <stdint.h>

struct Point {
    double x;
    int y;
};

int counter = 3;
const int primes[4] = {2, 3, 5, 7};
const struct Point origin = {1.5, -2};
char greeting[] = "hello";

static int twice(int value) { return 2 * value; }
static int thrice(int value) { return 3 * value; }
int (*handler)(int) = twice;

void change(void) {
    counter += 10;
    handler = thrice;
}

int is_counter(const int *it) { return it == &counter; }

// The program defines it.
extern int from_rattle(int value);

int is_from_rattle(const void *it) { return it == (const void *)(uintptr_t)from_rattle; }
