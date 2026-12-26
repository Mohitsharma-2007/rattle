// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

extern char **environ;

static char *entries[] = {"TWICE=first", "OTHER=1", "TWICE=second", "nameless", "A=B=c", 0};

__attribute__((constructor)) static void before_main(void) { environ = entries; }
