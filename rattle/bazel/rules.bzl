# Copyright 2026 Anthropic PBC
# SPDX-License-Identifier: Apache-2.0

"""Rules for the crates that this compiler builds.

Each step is its own action, so no crate waits for another's object or proofs. Compiling reads only the
crate's source and its direct dependencies' interfaces, so an edit stops at the first crate whose
interfaces stay the same. Proving also reads those dependencies' contracts, and the standard library's.

An unproved binary links the standard library's code at O3, whatever the level of its own.

A binary gets a dev build, or with `o3 = True` the fastest code (compiler/backend). A proved one is compiled whole,
by its verdict. In an unproved dev build, each object also reads the generic and inline bodies of every crate below.

NAME.tests is the same crate as a library, with its tests. Building a proved crate proves that too, and every crate below.
Building an unproved one proves nothing, and nor does building a library with `--output_groups=code`.

A crate is identified by its target's name alone, so two crates in one program can't share one.
TODO(crate-ids): give each crate an id apart from its name.
"""

load("@rules_cc//cc:cc_binary.bzl", "cc_binary")
load(":dev.bzl", "dev_script")
load(":foreign.bzl", "FOREIGN_ATTRIBUTES", "ForeignInfo", "compile_shims", "foreign_info", "image_library", "link_image")
load(":limits.bzl", "LIMIT_ATTRIBUTES", "limit_words")
load(":malloc.bzl", "MALLOC_TUNING")
load(":proofs.bzl", "PROOF_ATTRIBUTES", "ProofInfo", "crate_name", "crate_words", "if_io_tests", "is_io_harness", "is_library", "prove_and_compile", "prove_crate")

CrateInfo = provider(
    doc = "A compiled crate.",
    fields = {
        "interface": "The File of its signatures and types, which its dependents are checked against.",
        "codegen_interface": "The File of its layouts and inline functions, for its dependents' code.",
        "mir": "A depset of the File of its MIR and those of all the crates below it, for the interpreter.",
        "objects": "A depset of its baseline object File and those of all the crates below it. The library's are at O3.",
        "unoptimized_objects": "The same, with the library's baseline objects too.",
        "bodies": "A depset of the File of its bodies, and those of all the crates below it.",
        "named_interfaces": "A depset of its name with its interface, and those of all the crates below it.",
        "exports": "A depset of the File of its generic and inline bodies, and those of all the crates below it.",
        "dev_objects": "Like objects, for a dev build.",
        "o3_objects": "Like objects, at O3.",
        "whole_program_object": "The File of one object at O3, for it and all the crates below it.",
        "test_list": "The File that lists its tests.",
    },
)

# This leaves the amount to the compiler.
_DEFAULT_FUEL = -1

# Every unproved program waits for the library's code at O3.
_LIBRARY_THREADS = 8

def _run_step(ctx, step, extension, arguments, inputs, other_outputs = [], least_threads = 1):
    threads = max(ctx.attr.threads, least_threads)
    output = ctx.actions.declare_file("%s.%s" % (ctx.label.name, extension))

    common = ctx.actions.args()
    common.add(step)
    common.add_all(crate_words(ctx))
    common.add("--threads", threads)
    common.add("--output", output)
    if output.extension == "unproved":
        common.add("--unproved")
    common.add_all(limit_words(ctx))

    ctx.actions.run(
        executable = ctx.executable._rattle,
        arguments = [common, arguments],
        inputs = inputs,
        outputs = [output] + other_outputs,
        env = MALLOC_TUNING,
        execution_requirements = {"cpu:%d" % threads: ""},
        mnemonic = "Rattle" + step.title().replace("-", ""),
        progress_message = "Running the %s step of %%{label}" % step,
    )
    return output

def _run_source_step(ctx, step, extension, codegen_interfaces = [], other_outputs = {}, options = []):
    interfaces = [dep[CrateInfo].interface for dep in ctx.attr.deps]

    arguments = ctx.actions.args().add_all(options)
    arguments.add_all(interfaces, before_each = "--interface")
    arguments.add_all(codegen_interfaces, before_each = "--codegen-interface")
    for option, file in other_outputs.items():
        arguments.add(option, file)
    arguments.add(ctx.file.root)
    return _run_step(ctx, step, extension, arguments, ctx.files.srcs + interfaces + codegen_interfaces, other_outputs.values())

def _for_constants(ctx):
    """The codegen interfaces that every step of the crate takes. Most crates need none, and wait for none."""
    return [dep[CrateInfo].codegen_interface for dep in ctx.attr.deps] if ctx.attr.const_eval else []

def _optimize(ctx, extension, options, bodies, below, least_threads = 1):
    arguments = ctx.actions.args().add(bodies).add_all(below).add_all(options)
    return _run_step(ctx, "object", extension, arguments, depset([bodies], transitive = [below]), least_threads = least_threads)

def _fuel_options(ctx):
    return [] if ctx.attr.fuel == _DEFAULT_FUEL else ["--fuel", str(ctx.attr.fuel)]

def _above(file, below):
    return depset([file], transitive = below, order = "postorder")

def _check_names(named_interfaces):
    targets = {}
    for name, interface in named_interfaces.to_list():
        first = targets.setdefault(name, interface.owner)
        if first != interface.owner:
            fail("%s and %s are both crates named `%s`, so rename one" % (first, interface.owner, name))

def _compile(ctx):
    deps = [dep[CrateInfo] for dep in ctx.attr.deps]
    below = [dep.codegen_interface for dep in deps]

    layouts = ctx.actions.declare_file(ctx.label.name + ".rtc")
    export = ctx.actions.declare_file(ctx.label.name + ".rtg")
    bodies = _run_source_step(ctx, "bodies", "rtb", below, {"--export-output": export})
    exports_below = depset(transitive = [dep.exports for dep in deps])
    bodies_below = depset(transitive = [dep.bodies for dep in deps])

    # `rattle build` links the .rts that lies beside a crate's interface, or with `--baseline` the .rto. At O3 it reads the .rtb.
    ships_optimized = is_library(ctx) and not ctx.attr.keeps_tests
    plain, optimized, threads = ("baseline.rto", "rto", _LIBRARY_THREADS) if ships_optimized else ("rto", "crates.rts", 1)
    baseline = _run_source_step(ctx, "object", plain, below, options = ["--baseline"])
    at_o3 = _optimize(ctx, optimized, ["-O3"], bodies, bodies_below, threads)
    if ships_optimized:
        dev = ctx.actions.declare_file(ctx.label.name + ".rts")
        ctx.actions.symlink(output = dev, target_file = at_o3)
    else:
        dev = _optimize(ctx, "rts", _fuel_options(ctx), bodies, exports_below)

    interface = _run_source_step(ctx, "interface", "rti", below, {"--codegen-output": layouts})
    named_interfaces = depset([(crate_name(ctx), interface)], transitive = [dep.named_interfaces for dep in deps])
    _check_names(named_interfaces)

    return CrateInfo(
        interface = interface,
        codegen_interface = layouts,
        mir = depset([_run_source_step(ctx, "mir", "rtm", _for_constants(ctx))], transitive = [dep.mir for dep in deps]),
        objects = _above(at_o3 if ships_optimized else baseline, [dep.objects for dep in deps]),
        unoptimized_objects = _above(baseline, [dep.unoptimized_objects for dep in deps]),
        bodies = depset([bodies], transitive = [bodies_below]),
        named_interfaces = named_interfaces,
        exports = depset([export], transitive = [exports_below]),
        dev_objects = _above(dev, [dep.dev_objects for dep in deps]),
        o3_objects = _above(at_o3, [dep.o3_objects for dep in deps]),
        whole_program_object = _optimize(ctx, "program.rts", ["-O3", "--whole-program"], bodies, bodies_below),
        test_list = _run_source_step(ctx, "test-list", "test-list", below),
    )

def _runtime_options(ctx):
    words = []
    for name in _RUNTIME_CONFIG:
        if getattr(ctx.attr, name, 0):
            words += ["--" + name.replace("_", "-"), str(getattr(ctx.attr, name))]
    return words

def _link(ctx, step, extension, objects, images = []):
    arguments = ctx.actions.args().add_all(images, before_each = "--image").add_all(objects)
    arguments.add_all(_runtime_options(ctx))
    return _run_step(ctx, step, extension, arguments, depset(images, transitive = [objects]))

def _check_level(ctx):
    if ctx.attr.o3 and ctx.attr.baseline:
        fail("a program has only one of `o3` and `baseline`")
    if ctx.attr.fuel != _DEFAULT_FUEL and (ctx.attr.o3 or ctx.attr.baseline):
        fail("only a dev build takes `fuel`")
    if ctx.attr.whole_program and not ctx.attr.o3:
        fail("`whole_program` needs `o3`")
    if _profile(ctx) and not ctx.attr.o3:
        fail("`profile` needs `o3`")

def _profile(ctx):
    return getattr(ctx.files, "profile", [])

def _level_options(ctx):
    _check_level(ctx)
    if ctx.attr.baseline:
        return ["--baseline"]

    words = ["-O3"] if ctx.attr.o3 else _fuel_options(ctx)
    if ctx.attr.whole_program:
        words.append("--whole-program")
    if not getattr(ctx.attr, "fallback", True):
        words.append("--no-fallback")
    return words + [word for file in _profile(ctx) for word in ["--profile", file.path]]

def _hints(ctx, crate):
    """The bodies that guide a verdict."""
    return [] if ctx.attr.baseline else crate.bodies.to_list()

def _unproved_objects(ctx, crate):
    _check_level(ctx)
    if ctx.attr.o3:
        return depset([crate.whole_program_object]) if ctx.attr.whole_program else crate.o3_objects
    return crate.objects if ctx.attr.baseline else crate.dev_objects

def _prove(ctx, is_program):
    is_shared = not (is_program or ctx.attr.keeps_tests)
    return prove_crate(ctx, [dep[CrateInfo].interface for dep in ctx.attr.deps], _for_constants(ctx), is_shared)

def _verdict(ctx, options, bodies, listed):
    interfaces = [dep[CrateInfo].interface for dep in ctx.attr.deps] if is_io_harness(ctx) else []
    return prove_and_compile(ctx, _prove(ctx, is_program = True), options + if_io_tests(ctx, interfaces), bodies, interfaces + _profile(ctx), listed)

def _publish(ctx, linked, name = None):
    executable = ctx.actions.declare_file(name or ctx.label.name)
    ctx.actions.run_shell(
        # A symbolic link would lead to the next build's file before that one is proved.
        command = 'cp "$1" "$2"',
        arguments = [linked.path, executable.path],
        inputs = [linked],
        outputs = [executable],
        mnemonic = "RattlePublish",
    )
    return executable

def _library_impl(ctx):
    crate = _compile(ctx)
    beside = [crate.bodies, crate.dev_objects, crate.exports, crate.objects]
    code = depset([crate.interface, crate.codegen_interface], transitive = beside)
    common = [crate, foreign_info(ctx), OutputGroupInfo(code = code)]
    if not ctx.attr.proved:
        return common + [DefaultInfo(files = code)]

    # These can't be validations, which Bazel would run for an unproved dependent too.
    proof = _prove(ctx, is_program = False)
    return common + [proof, DefaultInfo(files = depset(transitive = [code, proof.checks]))]

def _build_whole(ctx, crate):
    """Compiles every crate's bodies in one step, as a verdict would."""
    crates = crate.named_interfaces.to_list()
    words = _level_options(ctx) + _runtime_options(ctx) + ["%s=%s" % (name, interface.path) for name, interface in crates]
    inputs = depset([interface for _, interface in crates] + _profile(ctx), transitive = [crate.bodies])
    return _run_step(ctx, "build", "unproved", ctx.actions.args().add_all(words), inputs)

def _binary_impl(ctx):
    if foreign_info(ctx).shims:
        fail("a crate below this program calls foreign code, so the program needs `cc_deps = []`")

    crate, listed, checks = _compile(ctx), [], []
    if ctx.attr.proved:
        checks = ctx.attr.with_tests[ProofInfo].checks

        # An IO harness with no test writes no list, so only the plain harness declares one. The two would be equal.
        if ctx.attr.axioms and not is_io_harness(ctx):
            listed.append(ctx.actions.declare_file(ctx.label.name + ".verdict.axioms"))
        executable = _verdict(ctx, _level_options(ctx) + _runtime_options(ctx), _hints(ctx, crate), listed)
    elif ctx.attr.o3:
        executable = _build_whole(ctx, crate)
    else:
        executable = _link(ctx, "link", "unproved", _unproved_objects(ctx, crate))
    published = _publish(ctx, executable)
    return [crate, DefaultInfo(executable = published, files = depset([published] + listed)), OutputGroupInfo(_validation = checks)]

def _test_impl(ctx):
    files = [ctx.file._runner, ctx.executable.harness, ctx.executable.io_harness, ctx.attr.crate[CrateInfo].test_list]

    script = ctx.actions.declare_file(ctx.label.name + ".sh")
    command = " ".join([file.short_path for file in files])
    ctx.actions.write(script, '#!/bin/sh\nexec %s "$@"\n' % command, is_executable = True)
    return [DefaultInfo(executable = script, runfiles = ctx.runfiles(files))]

def _dev_impl(ctx):
    return [dev_script(ctx, [dep[CrateInfo].interface for dep in ctx.attr.deps], _for_constants(ctx))]

def _shims_impl(ctx):
    return [DefaultInfo(files = depset([_run_source_step(ctx, "shims", "rs", _for_constants(ctx))]))]

def _imports_impl(ctx):
    objects = _unproved_objects(ctx, ctx.attr.crate[CrateInfo])
    return [DefaultInfo(files = depset([_run_step(ctx, "imports", "o", ctx.actions.args().add_all(objects), objects)]))]

def _hosted_binary_impl(ctx):
    crate = ctx.attr.crate[CrateInfo]
    executable = _link(ctx, "link", "unproved", _unproved_objects(ctx, crate), [ctx.executable.image])
    return [crate, DefaultInfo(executable = _publish(ctx, executable))]

def _static_library_impl(ctx):
    crate = ctx.attr.crate[CrateInfo]
    archive = _link(ctx, "archive", "unproved", _unproved_objects(ctx, crate))
    return [DefaultInfo(files = depset([_publish(ctx, archive, "lib%s.a" % ctx.label.name)]))]

def _check_axioms(ctx):
    """Foreign code can run with no import, as a constructor does."""
    listed = [crate_name(ctx)] + [path.partition("::")[0] for path in ctx.attr.axioms]
    for name in ctx.attr.crate[ForeignInfo].crates.to_list():
        if name not in listed:
            fail("the crate `%s` adds foreign code to this program, so `axioms` needs a path in it" % name)

def _conditional_binary_impl(ctx):
    _check_axioms(ctx)
    crate, proof, image = ctx.attr.crate[CrateInfo], ctx.attr.crate[ProofInfo], ctx.executable.image
    options = ["--image", image.path] + _level_options(ctx) + _runtime_options(ctx)

    listed = ctx.actions.declare_file(ctx.label.name + ".verdict.axioms")
    executable = prove_and_compile(ctx, proof, options, _hints(ctx, crate), [image] + _profile(ctx), [listed])
    published = _publish(ctx, executable)
    return [crate, DefaultInfo(executable = published, files = depset([published, listed])), OutputGroupInfo(_validation = proof.checks)]

_STEP_ATTRIBUTES = LIMIT_ATTRIBUTES | {
    "large": attr.bool(doc = "Its proving steps reserve more memory. Outside the library and the compiler, its theorem also has fewer threads."),
    "proof_megabytes": attr.int(doc = "The memory that each step of proving reserves, or only the theorem of a large crate, if that needs more than most."),
    "threads": attr.int(doc = "Threads for each step, though proving uses at least 12. Raise it for a large crate.", default = 1),
    # With cfg = "exec", Bazel would build and prove the compiler a second time.
    "_rattle": attr.label(default = "//bazel:rattle", executable = True, cfg = "target"),
}

_FUEL = {
    "fuel": attr.int(
        doc = "A dev build's budget. A verdict gives every crate the binary's, and otherwise each crate has its own.",
        default = _DEFAULT_FUEL,
    ),
}

_LEVEL = {
    "baseline": attr.bool(doc = "Whether to use only the baseline generator, for testing the compiler."),
    "o3": attr.bool(doc = "Whether to run every pass, for a release."),
    "whole_program": attr.bool(doc = "Whether O3 optimizes all the crates as one."),
}

_FALLBACK = {
    "fallback": attr.bool(doc = "Whether O3 or a verdict may try again with fewer optimizations if its first try fails.", default = True),
    "profile": attr.label(doc = "What ran when it was last measured, which guides O3.", allow_single_file = [".txt"]),
}

_LINK_ATTRIBUTES = _STEP_ATTRIBUTES | _FUEL | _LEVEL | {"crate": attr.label(providers = [CrateInfo])}

_ATTRIBUTES = _STEP_ATTRIBUTES | _FUEL | FOREIGN_ATTRIBUTES | PROOF_ATTRIBUTES | {
    "const_eval": attr.bool(doc = "Its constants run another crate's `const fn`, or need the layout of another crate's type."),
    "crate_edition": attr.string(doc = "The edition that its `.rs` files were written for. The Rust dialect's README lists what an older one changes.", values = ["", "2015", "2018", "2021", "2024"]),
    "crate_env": attr.string_dict(doc = "What `env!` and `option_env!` find."),
    "crate_features": attr.string_list(doc = "The features for `cfg` in its `.rs` files."),
    "debug_assertions": attr.bool(doc = "Whether its `.rs` files have them.", default = True),
    "deps": attr.label_list(doc = "The crates that it names.", providers = [CrateInfo]),
    "keeps_tests": attr.bool(doc = "Whether it is another target's NAME.tests."),
    "proves_on_build": attr.bool(doc = "If False, only a theorem_test or a verdict checks its proofs.", default = True),
    "root": attr.label(doc = "The file of its root module.", allow_single_file = [".rs", ".rt"], mandatory = True),
    "srcs": attr.label_list(doc = "All its source files, and those that they include.", allow_files = True),
    "with_tests": attr.label(doc = "Its NAME.tests, which is proved with it."),
}

# The executable's default sizes in bytes. They are strings, since Bazel's integer attributes have 32 bits.
_RUNTIME_CONFIG = {
    "foreign_stack": attr.string(doc = "How much stack foreign code can count on."),
    "stack_size": attr.string(doc = "The stack size to use when `ulimit -s` is too large."),
    "table_space": attr.string(doc = "Room for the tables that generic code builds."),
}

_library = rule(implementation = _library_impl, attrs = _ATTRIBUTES)
_binary = rule(
    implementation = _binary_impl,
    attrs = _ATTRIBUTES | _RUNTIME_CONFIG | _LEVEL | _FALLBACK,
    executable = True,
)
_crate_test = rule(
    implementation = _test_impl,
    attrs = {
        "crate": attr.label(providers = [CrateInfo]),
        "harness": attr.label(executable = True, cfg = "target"),
        "io_harness": attr.label(executable = True, cfg = "target"),
        "_runner": attr.label(default = "//bazel:run_tests.sh", allow_single_file = True),
    },
    test = True,
)

_dev = rule(implementation = _dev_impl, attrs = _ATTRIBUTES, executable = True)
_shims = rule(implementation = _shims_impl, attrs = _ATTRIBUTES)
_imports = rule(implementation = _imports_impl, attrs = _LINK_ATTRIBUTES)
_hosted_binary = rule(
    implementation = _hosted_binary_impl,
    attrs = _LINK_ATTRIBUTES | _RUNTIME_CONFIG | {"image": attr.label(executable = True, cfg = "target")},
    executable = True,
)
_static_library = rule(implementation = _static_library_impl, attrs = _LINK_ATTRIBUTES | _RUNTIME_CONFIG)
_conditional_binary = rule(
    implementation = _conditional_binary_impl,
    attrs = _LINK_ATTRIBUTES | _FALLBACK | _RUNTIME_CONFIG | PROOF_ATTRIBUTES | {"image": attr.label(executable = True, cfg = "target")},
    executable = True,
)

def _root(stem, kwargs):
    if "root" in kwargs:
        return kwargs["root"]

    found = native.glob([stem + ".rs", stem + ".rt"], allow_empty = True)
    if len(found) > 1:
        fail("there is both a %s and a %s, so remove one or set `root`" % tuple(found))
    return found[0] if found else stem + ".rt"

def _check_proofs_folder():
    """A review may skip proofs/ and most of lemmas/, so they may hold nothing that a build would run."""
    others = native.glob(["lemmas/**", "proofs/**"], exclude = ["**/*.antt"], allow_empty = True)
    others += native.subpackages(include = ["lemmas", "lemmas/**", "proofs", "proofs/**"], allow_empty = True)
    if others:
        fail("proofs/ and lemmas/ may have only .antt files, and no package, but there is %s" % others[0])

def _defaults(root, deps, uses_core):
    _check_proofs_folder()
    return {
        "deps": ([Label("//library/core")] if uses_core else []) + deps,
        "proofs": native.glob(["proofs/**/*.antt"], allow_empty = True),
        "root": root,
        "specs": native.glob(["specs/**/*.antt", "lemmas/**/*.antt"], allow_empty = True),
        "srcs": native.glob(["src/**"], allow_empty = True),
        "visibility": ["//visibility:public"],
    }

def _export_files(name):
    """NAME_files is the crate's own files, for a test that builds an edited copy."""
    native.filegroup(
        name = name + "_files",
        srcs = native.glob(["BUILD.bazel", "src/**", "specs/**", "lemmas/**", "proofs/**"], allow_empty = True),
        visibility = ["//visibility:public"],
    )

def _add_dev(name, attributes):
    """NAME.dev rechecks a proved crate as it is edited."""
    if attributes.get("proved", True) and "." not in name.removesuffix(".tests"):
        _dev(name = name + ".dev", tags = ["manual"], **_among(attributes, _ATTRIBUTES))

def _among(attributes, keys):
    return {key: it for key, it in attributes.items() if key in keys}

def _with_tests(name, test_deps, unproved_tests, attributes):
    """Declares NAME.tests, and returns the crate's attributes with it."""
    own = _among(attributes, _ATTRIBUTES.keys() + ["testonly", "visibility"]) | {
        "deps": attributes["deps"] + test_deps,
        "keeps_tests": True,
        "sliced": False,
        "tags": ["manual"],
        "unproved": attributes.get("unproved", []) + unproved_tests,
    }
    _library(name = name + ".tests", **own)
    _add_dev(name + ".tests", own)
    return attributes | {"keeps_tests": False, "with_tests": name + ".tests"}

def _identifier(name):
    """A foreign crate is named after its target, so that can't have a dot."""
    return name.replace(".", "_")

def _with_shims(name, cc_deps, rust_deps, attributes):
    if cc_deps == None and rust_deps == None:
        return attributes

    _shims(name = name + ".shims", **attributes)
    shims = _identifier(name) + "_shims"
    compile_shims(shims, name + ".shims", cc_deps, rust_deps)
    return attributes | {"shims": shims}

def _sizes(stack_size, table_space, foreign_stack):
    return {
        "foreign_stack": str(foreign_stack) if foreign_stack else None,
        "stack_size": str(stack_size) if stack_size else None,
        "table_space": str(table_space) if table_space else None,
    }

def rattle_library(name, deps = [], cc_deps = None, rust_deps = None, uses_core = True, test_deps = [], unproved_tests = [], **kwargs):
    """A crate that others can depend on, made of its package's src/, specs/, lemmas/ and proofs/.

    A crate with `extern` blocks gives the libraries that define their items, in `cc_deps` or `rust_deps`.
    An empty list is enough for libc, and for a `rust_path` in `std`.

    `test_deps` has the crates that only its tests name, and `unproved_tests` is like `unproved`, for modules that only tests have.
    """
    _export_files(name)
    attributes = _defaults(_root("src/lib", kwargs), deps, uses_core) | kwargs
    _add_dev(name, attributes)
    _library(name = name, **_with_tests(name, test_deps, unproved_tests, _with_shims(name, cc_deps, rust_deps, attributes)))

def rattle_binary(name, deps = [], cc_deps = None, rust_deps = None, axioms = [], stack_size = 0, table_space = 0, foreign_stack = 0, test_deps = [], unproved_tests = [], **kwargs):
    """A crate with a `main`, linked into a Linux executable.

    The sizes are in bytes, and 0 means the compiler's default.

    With `cc_deps` or `rust_deps`, libc starts it, and its verdict is conditional. `axioms` has the crates, functions or
    modules, as `app::ffi::*`, whose foreign contracts that may assume, and NAME.verdict.axioms lists each one.
    Any program's `axioms` may also have the logic's, like `Prim.Axiom.lem`, which that file lists too.
    """
    _export_files(name)
    of_logic, foreign = [it for it in axioms if "." in it], [it for it in axioms if "." not in it]
    attributes = _defaults(_root("src/main", kwargs), deps, True) | kwargs | {"axioms": of_logic}
    _add_dev(name, attributes)
    config = _sizes(stack_size, table_space, foreign_stack)
    if cc_deps == None and rust_deps == None:
        if foreign_stack or foreign:
            fail("%s calls no foreign code, so it has no use for `foreign_stack` or foreign `axioms`" % name)
        _binary(name = name, **(_with_tests(name, test_deps, unproved_tests, attributes) | config))
        return

    if attributes.get("proved", True) != bool(foreign):
        fail("%s calls foreign code, so it needs either foreign `axioms` or `proved = False`" % name)

    crate = name + ".crate"
    level = {key: attributes.pop(key) for key in _LEVEL if key in attributes} | _among(attributes, _FUEL)

    # Each crate builds its own objects, so only a verdict can take these.
    fallback, profile = attributes.pop("fallback", True), attributes.pop("profile", None)
    if profile and not foreign:
        fail("%s calls foreign code and isn't proved, so nothing would read its `profile`" % name)
    common = {key: attributes[key] for key in ["tags", "threads", "visibility"] if key in attributes}

    _library(name = crate, **_with_tests(name, test_deps, unproved_tests, _with_shims(name, cc_deps, rust_deps, attributes)))

    # A verdict does its own optimizing.
    _imports(name = name + ".imports", crate = crate, **(common | ({} if foreign else level)))
    image = _identifier(name) + "_image"
    link_image(image, crate, name + ".imports")
    if foreign:
        proving = _among(attributes, ["large", "logic", "proof_megabytes"])
        _conditional_binary(name = name, axioms = axioms, crate = crate, fallback = fallback, image = image, profile = profile, **(common | level | config | proving))
    else:
        _hosted_binary(name = name, crate = crate, image = image, **(common | level | config))

def rattle_exports(name, crate, tags = [], **kwargs):
    """A C library with the functions that `crate` and the crates below it export.

    It has only their names. An executable or a shared object that links it is an image for `rattle_join`.
    """
    _imports(name = name + ".imports", crate = crate, tags = tags)
    image_library(name, crate, name + ".imports", tags = tags, **kwargs)

def rattle_join(name, crate, image, stack_size = 0, table_space = 0, foreign_stack = 0, tags = [], **kwargs):
    """Adds a crate's code to an image that links its `rattle_exports`. No verdict covers the result."""
    _hosted_binary(name = name, crate = crate, image = image, tags = tags, **(_sizes(stack_size, table_space, foreign_stack) | kwargs))

def rattle_shared_library(name, crate, linkopts = [], tags = [], **kwargs):
    """A shared object with `crate` and all the foreign code below it, for C to link or load. No verdict covers it.

    The file is called NAME, as `libparser.so`. The rest is as in `rattle_join`.
    """
    exports, image = _identifier(name) + "_exports", _identifier(name) + "_image"
    rattle_exports(exports, crate, tags = ["manual"])
    cc_binary(name = image, linkopts = linkopts, linkshared = True, tags = ["manual"], deps = [exports])
    rattle_join(name, crate, image, tags = tags, **kwargs)

def rattle_static_library(name, crate, stack_size = 0, table_space = 0, foreign_stack = 0, tags = [], **kwargs):
    """The archive libNAME.a with `crate`'s code, which any linker takes with nothing to join. No verdict covers it.

    It lacks the crate's foreign code, so the program that links it links the crate's `cc_deps` too.
    """
    _static_library(name = name, crate = crate, tags = tags, **(_sizes(stack_size, table_space, foreign_stack) | kwargs))

def _harness(name, root, with_tests, proofs, attributes):
    sources = [root, Label("//bazel/harness:protocol.rt")]
    rattle_binary(name, [with_tests, Label("//library/std")], root = root, srcs = sources, specs = [], proofs = proofs, **attributes)

def rattle_test(name, crate, **kwargs):
    """Runs a crate's #[test] functions.

    NAME_harness is their executable, a `rattle_binary` that takes all but a test's own arguments. It gets a
    verdict, so if a test or the crate is unproved, this has to say `proved = False`. It needs the crate's
    `processor` and `axioms` too.
    NAME_io_harness is the same, for the tests that have `io` clauses. With none, it may be an empty file.
    """
    label = native.package_relative_label(crate)
    with_tests = label.same_package_label(label.name + ".tests")

    own = {key: kwargs.pop(key) for key in ["args", "flaky", "size", "timeout"] if key in kwargs}
    harness, io_harness = _identifier(name) + "_harness", _identifier(name) + "_io_harness"
    _harness(harness, Label("//bazel/harness:plain.rt"), with_tests, [], kwargs)
    _harness(io_harness, Label("//bazel/harness:with_io.rt"), with_tests, [Label("//bazel/harness:proofs/Lib.antt")], kwargs)
    tags = {it: None for it in ["runs_program"] + kwargs.get("tags", [])}.keys()
    _crate_test(name = name, crate = with_tests, harness = harness, io_harness = io_harness, tags = tags, **own)
