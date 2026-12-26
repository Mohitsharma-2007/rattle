# Copyright 2026 Anthropic PBC
# SPDX-License-Identifier: Apache-2.0

"""Rules for testing the compiler on whole programs."""

load("//bazel:limits.bzl", "LIMIT_ATTRIBUTES", "limit_words")
load("//bazel:proofs.bzl", "ProofInfo")
load("//bazel:rules.bzl", "CrateInfo", "rattle_binary", "rattle_join")

# The statuses that a shell reports for a program that dies of SIGILL and of SIGTRAP.
PANICKED = 132
OVERFLOWED = 133

def _script(ctx, text, files):
    script = ctx.actions.declare_file(ctx.label.name + ".sh")
    ctx.actions.write(script, "#!/bin/sh\n" + text, is_executable = True)
    return [DefaultInfo(executable = script, runfiles = ctx.runfiles(files))]

_SIGNAL = """ &
while [ ! -s $TEST_TMPDIR/output ] && kill -0 $!; do sleep 0.01; done
kill -{} $!
wait $!"""

def _run_test_impl(ctx):
    program = ctx.executable.program
    text = """
{limits}{variables}{program} {arguments} < {input} > $TEST_TMPDIR/output{signal}
status=$?
echo "exited with $status"
[ $status = {status} ] && cmp {output} $TEST_TMPDIR/output
""".format(
        limits = "".join(["ulimit %s || exit\n" % limit for limit in ctx.attr.ulimits]),
        variables = "".join(["%s='%s' " % it for it in ctx.attr.variables.items()]),
        program = program.short_path,
        arguments = " ".join(["'%s'" % word for word in ctx.attr.arguments]) or "$TEST_TMPDIR",
        input = ctx.file.input.short_path if ctx.file.input else "/dev/null",
        output = ctx.file.output.short_path if ctx.file.output else "/dev/null",
        signal = _SIGNAL.format(ctx.attr.signal) if ctx.attr.signal else "",
        status = ctx.attr.status,
    )
    return _script(ctx, text, [program] + ctx.files.input + ctx.files.output)

_run_test = rule(
    implementation = _run_test_impl,
    attrs = {
        "arguments": attr.string_list(),
        "input": attr.label(allow_single_file = True),
        "output": attr.label(allow_single_file = True),
        "program": attr.label(executable = True, cfg = "target"),
        "signal": attr.string(),
        "status": attr.int(),
        "ulimits": attr.string_list(),
        "variables": attr.string_dict(),
    },
    test = True,
)

def _interpreter_test_impl(ctx):
    rattle, mir = ctx.executable._rattle, ctx.attr.program[CrateInfo].mir.to_list()
    is_stopped = ctx.attr.status in (PANICKED, OVERFLOWED)
    text = """
{rattle} interpret --crate-name {name} --output $TEST_TMPDIR/outcome {limits} {mir} > $TEST_TMPDIR/output
status=$?
cat $TEST_TMPDIR/outcome
[ $status = {status} ] && head -n 1 $TEST_TMPDIR/outcome | grep -qx '{outcome}' && cmp {output} $TEST_TMPDIR/output
""".format(
        rattle = rattle.short_path,
        name = ctx.attr.program.label.name,
        limits = " ".join(limit_words(ctx)),
        mir = " ".join([file.short_path for file in mir]),
        outcome = "aborted.*" if is_stopped else "returned %d" % ctx.attr.status,
        status = 1 if is_stopped else 0,
        output = ctx.file.output.short_path if ctx.file.output else "/dev/null",
    )
    return _script(ctx, text, [rattle] + mir + ctx.files.output)

interpreter_test = rule(
    implementation = _interpreter_test_impl,
    attrs = LIMIT_ATTRIBUTES | {
        "output": attr.label(allow_single_file = True),
        "program": attr.label(providers = [CrateInfo]),
        "status": attr.int(),
        "_rattle": attr.label(default = "//bazel:rattle", executable = True, cfg = "target"),
    },
    test = True,
)

def _theorem_test_impl(ctx):
    proof = ctx.attr.crate[ProofInfo]
    return _script(ctx, "test -s %s\n" % proof.theorem.short_path, [proof.theorem]) + [OutputGroupInfo(_validation = proof.checks)]

_theorem_test = rule(
    doc = "Proves a crate without building its code.",
    implementation = _theorem_test_impl,
    attrs = {"crate": attr.label(providers = [ProofInfo])},
    test = True,
)

def theorem_test(name, tags = [], **kwargs):
    """Proves a crate without building its code."""
    _theorem_test(name = name, tags = tags, **kwargs)

def _verdict_test_impl(ctx):
    program = ctx.executable.program
    return _script(ctx, "test -s %s\n" % program.short_path, [program])

_verdict_test = rule(
    implementation = _verdict_test_impl,
    attrs = {"program": attr.label(executable = True, cfg = "target")},
    test = True,
)

def verdict_test(name, program, tags = [], **kwargs):
    """Gets the verdict of a program that is declared above it, without running the program."""
    declared = native.existing_rule(program.removeprefix(":"))
    if declared["kind"] == "_hosted_binary" or not declared.get("proved", True):
        fail("%s isn't proved" % program)
    _verdict_test(name = name, program = program, size = "small", tags = tags, **kwargs)

def program_test(name, status = 0, input = None, output = None, interpret = True, optimize_too = False, loopback = False, ulimits = ["-s 8192"], arguments = [], variables = {}, signal = None, **kwargs):
    """Builds the program NAME. NAME_test runs it on these arguments, or else on a scratch directory, with
    these `ulimit` options and environment variables, and checks its status and output.

    NAME_interpreter_test runs the program's MIR instead, unless it has an input.
    NAME.baseline is the same program from the baseline generator, and it has a test too.
    A program with `o3` or `baseline` has no such twin.
    With `optimize_too`, NAME.o3 and NAME.o3_crates are built at O3, as one program and crate by crate.
    A verdict, or a build at O3, fails if its first try does.
    With `loopback`, its tests need a network of their own, so they run only when named.
    So do those of a program that names a `processor`, which the machine may lack.
    With a `signal`, they send the program that one once it has printed something.
    """
    rattle_binary(name = name, **({"fallback": False} | kwargs))
    kwargs.pop("fuel", None)
    programs = [name]
    if not kwargs.get("o3") and not kwargs.get("baseline"):
        rattle_binary(name = name + ".baseline", **(kwargs | {"baseline": True}))
        programs.append(name + ".baseline")
    if optimize_too:
        for suffix, is_whole in [(".o3", True), (".o3_crates", False)]:
            rattle_binary(name = name + suffix, **(kwargs | {"fallback": False, "o3": True, "whole_program": is_whole}))
            programs.append(name + suffix)
    for program in programs:
        _run_test(
            name = program + "_test",
            program = program,
            status = status,
            input = input,
            output = output,
            ulimits = ulimits,
            arguments = arguments,
            variables = variables,
            signal = signal,
            size = "small",
            tags = ["manual", "needs_loopback", "runs_program"] if loopback else ["manual", "needs_processor", "runs_program"] if kwargs.get("processor") else kwargs.get("tags", []) + ["runs_program"],
        )
    if interpret and not input:
        interpreter_test(name = name + "_interpreter_test", program = name, status = status, output = output)

def joined_test(name, status = 0, **kwargs):
    """Joins a library to an image that has a foreign `main`. NAME_test runs that, as for a program."""
    rattle_join(name = name, **kwargs)
    _run_test(name = name + "_test", program = name, status = status, size = "small", tags = ["runs_program"])

def _imports_test_impl(ctx):
    files = [file for file in ctx.attr.crate[CrateInfo].objects.to_list() if file.owner == ctx.attr.crate.label]
    text = "grep -q '{has}' {object} && ! grep -q '{lacks}' {object}\n".format(
        has = ctx.attr.has,
        lacks = ctx.attr.lacks,
        object = files[0].short_path,
    )
    return _script(ctx, text, files)

_imports_test = rule(
    implementation = _imports_test_impl,
    attrs = {
        "crate": attr.label(providers = [CrateInfo]),
        "has": attr.string(mandatory = True),
        "lacks": attr.string(mandatory = True),
    },
    test = True,
)

def imports_test(**kwargs):
    """Checks that some symbol in a crate's object matches `has`, and none matches `lacks`."""
    _imports_test(**dict(kwargs, size = "small"))

def _errors_test_impl(ctx):
    interfaces = [dep[CrateInfo].interface for dep in ctx.attr.deps]
    layouts = [dep[CrateInfo].codegen_interface for dep in ctx.attr.deps if ctx.attr.const_eval]
    rattle, source, expected = ctx.executable._rattle, ctx.file.src, ctx.file.expected

    step = "object --baseline" if ctx.attr.const_eval else "interface"
    words = ["$root/" + rattle.short_path, step, "--crate-name app", "--output /dev/null"]
    words += [] if interfaces else ["--library-crates app"]
    words += ["--interface $root/" + interface.short_path for interface in interfaces]
    words += ["--codegen-interface $root/" + file.short_path for file in layouts]
    text = """
root=$PWD
cd "$(dirname {source})"
{command} "$(basename {source})" 2> $TEST_TMPDIR/errors
[ $? = 1 ] && diff -u $root/{expected} $TEST_TMPDIR/errors
""".format(command = " ".join(words), source = source.short_path, expected = expected.short_path)
    return _script(ctx, text, [rattle, source, expected] + interfaces + layouts)

_errors_test = rule(
    implementation = _errors_test_impl,
    attrs = {
        "const_eval": attr.bool(default = True),
        "deps": attr.label_list(providers = [CrateInfo]),
        "expected": attr.label(allow_single_file = True),
        "src": attr.label(allow_single_file = [".rs", ".rt"]),
        "_rattle": attr.label(default = "//bazel:rattle", executable = True, cfg = "target"),
    },
    test = True,
)

def errors_test(**kwargs):
    """Checks that compiling `src` fails, and prints exactly `expected`."""
    _errors_test(**dict(kwargs))
