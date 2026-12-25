#!/usr/bin/env python3
# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0

"""Checks what `src/os/windows/` says about Windows against Windows itself.

    python3 check.py cpp OUT.cpp   write a C++ program that compares the declarations with the SDK's headers
    python3 check.py run           the same, then build it with MSVC and run it (Windows, Visual Studio Build Tools)
    python3 check.py errno         compare the `E...` numbers of `error.rt` with the host's (Linux)
    python3 check.py list          print what is read from the .rt files, and exit

The program checks, for the Windows SDK that the compiler finds:
  * every function of an `unsafe extern "win64"` block: that the DLL of its module exports it, and that its
    parameters and result agree with the header's (their number; for each one pointer, signed or unsigned
    integer, or other; its size; for a pointer, the size of what it points to, unless that is `*mut u8`);
  * every `pub const` of consts.rt: its value (cut to the size of its type, which must not be smaller than the header's
    when that is 8 bytes);
  * every struct of types.rt: its size, its alignment, and the offset and size of each field;
  * that a handle that Windows gives is a multiple of 4 below 2^32 (handle.rt depends on it), and so is a socket
    (the descriptors of the network part depend on it).
Exit status 0 means that nothing differed. What it does not see is listed in `README.md`.
"""
import os, re, subprocess, sys

HERE = os.path.dirname(os.path.abspath(__file__))
SRC = os.path.join(HERE, "..", "src", "os", "windows")

# Rust's type to (size, alignment) of a repr(C) field. A struct's own entry is added when it is read.
SCALARS = {"u8": 1, "i8": 1, "u16": 2, "i16": 2, "u32": 4, "i32": 4, "u64": 8, "i64": 8, "usize": 8, "isize": 8}
ALIASES = {"Handle": "usize", "Bool": "i32", "Socket": "usize"}

# For each struct of types.rt: the SDK's name for it, and the SDK's name for each field, in order.
STRUCTS = {
    "FileTime": ("FILETIME", ["dwLowDateTime", "dwHighDateTime"]),
    "Overlapped": ("OVERLAPPED", ["Internal", "InternalHigh", "Offset", "OffsetHigh", "hEvent"]),
    "ByHandleFileInformation": (
        "BY_HANDLE_FILE_INFORMATION",
        ["dwFileAttributes", "ftCreationTime", "ftLastAccessTime", "ftLastWriteTime", "dwVolumeSerialNumber",
         "nFileSizeHigh", "nFileSizeLow", "nNumberOfLinks", "nFileIndexHigh", "nFileIndexLow"],
    ),
    "FileBasicInfo": ("FILE_BASIC_INFO", ["CreationTime", "LastAccessTime", "LastWriteTime", "ChangeTime", "FileAttributes"]),
    "FileAttributeTagInfo": ("FILE_ATTRIBUTE_TAG_INFO", ["FileAttributes", "ReparseTag"]),
    "FileStandardInfo": (
        "FILE_STANDARD_INFO",
        ["AllocationSize", "EndOfFile", "NumberOfLinks", "DeletePending", "Directory"],
    ),
    "SecurityAttributes": ("SECURITY_ATTRIBUTES", ["nLength", "lpSecurityDescriptor", "bInheritHandle"]),
    "FileDispositionInfo": ("FILE_DISPOSITION_INFO", ["DeleteFile"]),
    "FileDispositionInfoEx": ("FILE_DISPOSITION_INFO_EX", ["Flags"]),
    "FileRenameInfo": ("FILE_RENAME_INFO", ["Flags", "RootDirectory", "FileNameLength", "FileName"]),
    "FileIdBothDirInfo": (
        "FILE_ID_BOTH_DIR_INFO",
        ["NextEntryOffset", "FileIndex", "CreationTime", "LastAccessTime", "LastWriteTime", "ChangeTime", "EndOfFile",
         "AllocationSize", "FileAttributes", "FileNameLength", "EaSize", "ShortNameLength", "ShortName", "FileId",
         "FileName"],
    ),
    "WsaData": (
        "WSADATA",
        ["wVersion", "wHighVersion", "iMaxSockets", "iMaxUdpDg", "lpVendorInfo", "szDescription", "szSystemStatus"],
    ),
    "Linger": ("LINGER", ["l_onoff", "l_linger"]),
    "PollFd": ("WSAPOLLFD", ["fd", "events", "revents"]),
    "SockAddrIn": ("SOCKADDR_IN", ["sin_family", "sin_port", "sin_addr", "sin_zero"]),
    "SockAddrIn6": ("SOCKADDR_IN6", ["sin6_family", "sin6_port", "sin6_flowinfo", "sin6_addr", "sin6_scope_id"]),
    "SockAddrStorage": ("SOCKADDR_STORAGE", ["ss_family", "__ss_pad1", "__ss_align", "__ss_pad2"]),
    "IpMreq": ("IP_MREQ", ["imr_multiaddr", "imr_interface"]),
    "Ipv6Mreq": ("IPV6_MREQ", ["ipv6mr_multiaddr", "ipv6mr_interface"]),
    "IpAddrString": ("IP_ADDR_STRING", ["Next", "IpAddress", "IpMask", "Context"]),
    "SocketAddress": ("SOCKET_ADDRESS", ["lpSockaddr", "iSockaddrLength"]),
    "IpAdapterDnsServerAddress": ("IP_ADAPTER_DNS_SERVER_ADDRESS", ["Length", "Reserved", "Next", "Address"]),
    "IpAdapterAddresses": (
        "IP_ADAPTER_ADDRESSES",
        ["Length", "IfIndex", "Next", "AdapterName", "FirstUnicastAddress", "FirstAnycastAddress",
         "FirstMulticastAddress", "FirstDnsServerAddress", "DnsSuffix", "Description", "FriendlyName", "PhysicalAddress",
         "PhysicalAddressLength", "Flags", "Mtu", "IfType", "OperStatus", "Ipv6IfIndex"],
    ),
    "FixedInfo": (
        "FIXED_INFO",
        ["HostName", "DomainName", "CurrentDnsServer", "DnsServerList", "NodeType", "ScopeId", "EnableRouting",
         "EnableProxy", "EnableDns"],
    ),
}

# Structs of types.rt that are only the first fields of the SDK's (read through a pointer, never made here): the check
# wants every field they have at the SDK's offset and the SDK's struct to be at least as long, not equal in size.
PREFIXES = {"IpAdapterAddresses"}

# Functions that the SDK has no header for. Microsoft's page gives the signature, written here in the notation of
# `classes` below, and the check compares the Rust declaration with that (the page is the only authority).
NO_HEADER = {"ProcessPrng": "i4(p:*,u8)"}  # win32/seccng/processprng: BOOL ProcessPrng(PBYTE pbData, SIZE_T cbData)


def read(name):
    with open(os.path.join(SRC, name), encoding="utf-8") as f:
        return f.read()


def split_top(text):
    parts, depth, current = [], 0, ""
    for ch in text:
        if ch in "([<":
            depth += 1
        elif ch in ")]" or (ch == ">" and not current.endswith("-")):  # the `>` of `->` closes nothing
            depth -= 1
        if ch == "," and depth == 0:
            parts.append(current)
            current = ""
        else:
            current += ch
    if current.strip():
        parts.append(current)
    return [p.strip() for p in parts]


def parse_structs():
    """{name: [(field, type)]} for the `pub struct`s of types.rt, in order."""
    found = {}
    for m in re.finditer(r"pub struct (\w+) \{(.*?)\n\}", read("types.rt"), re.S):
        fields = []
        for line in m.group(2).strip().split("\n"):
            line = line.strip().rstrip(",")
            if line and not line.startswith("//"):
                name, kind = line.replace("pub ", "", 1).split(":", 1)
                fields.append((name.strip(), kind.strip()))
        found[m.group(1)] = fields
    return found


def layout(kind, structs, cache):
    """(size, alignment) of a Rust type, as `repr(C)` lays it out."""
    kind = ALIASES.get(kind, kind)
    if kind in SCALARS:
        return SCALARS[kind], SCALARS[kind]
    if kind.startswith("*"):
        return 8, 8
    m = re.fullmatch(r"\[(.+);\s*(\d+)\]", kind)
    if m:
        size, align = layout(m.group(1).strip(), structs, cache)
        return size * int(m.group(2)), align
    if kind not in cache:
        offset, align, offsets = 0, 1, []
        for _, field in structs[kind]:
            size, a = layout(field, structs, cache)
            offset = (offset + a - 1) // a * a
            offsets.append((offset, size))
            offset += size
            align = max(align, a)
        cache[kind] = ((offset + align - 1) // align * align, align, offsets)
    return cache[kind][0], cache[kind][1]


def parse_consts():
    """[(name, type, value)] of consts.rt."""
    return [
        (m.group(1), m.group(2), int(m.group(3).replace("_", ""), 0))
        for m in re.finditer(r"^pub const (\w+): (\w+) = (-?[0-9A-Fa-fx_]+);", read("consts.rt"), re.M)
    ]


def parse_rows():
    """[(name, number)] of the arms of `errno_of`: the comment lines above an arm name its codes, in order."""
    text = read("error.rt")
    rows, named = [], 0
    for m in re.finditer(r"((?:^ +// (?:ERROR_|WSAE)[^\n]*\n)+) +([0-9 |]+) => E[A-Z]+,", text, re.M):
        names = [n.strip() for n in re.sub(r"^ +// ", "", m.group(1), flags=re.M).replace("\n", " ").split(",") if n.strip()]
        numbers = [int(n) for n in m.group(2).split("|")]
        if len(names) != len(numbers):
            raise SystemExit(f"check.py: error.rt names {len(names)} codes above the arm {m.group(2).strip()}")
        rows += list(zip(names, numbers))
        named += 1
    if named != len(re.findall(r"^ +[0-9][0-9 |]* => E[A-Z]+,", text, re.M)):
        raise SystemExit("check.py: an arm of errno_of has no names above it")
    if len({number for _, number in rows}) != len(rows):
        raise SystemExit("check.py: a code appears twice in errno_of")
    return rows


def rust_class(kind, structs, cache):
    """The notation of the C++ side: v, u4, i8, or p:SIZE (p:* for a pointer to bytes or to what the header hides)."""
    kind = kind.strip()
    if kind in ("", "!"):
        return "v"
    if kind == "Handle":
        return "p:*"
    kind = ALIASES.get(kind, kind)
    if kind in SCALARS:
        return ("i" if kind[0] == "i" else "u") + str(SCALARS[kind])
    if kind.startswith("extern"):
        return "p:f"
    m = re.fullmatch(r"\*(?:const|mut) (.+)", kind)
    if m:
        target = m.group(1).strip()
        return "p:*" if target == "u8" else "p:" + str(layout(target, structs, cache)[0])
    raise SystemExit("check.py: a type that it does not know: " + kind)


# A function's name, its parameters (the type of one may be a function, with parentheses of its own) and its result.
FUNCTION = r"pub (?:safe )?fn (\w+)\(((?:[^()]|\([^()]*\))*)\)\s*(?:->\s*([^;]+))?;"


def parse_functions(structs, cache):
    """[(dll, name, [parameter class], result class)] of the extern blocks, which are one per DLL module."""
    found = []
    for module in sorted(f for f in os.listdir(SRC) if f.endswith(".rt")):
        text = read(module)
        for block in re.finditer(r'unsafe extern "win64" \{(.*?)\n\}', text, re.S):
            body = re.sub(r"^\s*//.*$", "", block.group(1), flags=re.M)
            body = re.sub(r"#\[[^\]]*\]", "", body)
            for m in re.finditer(FUNCTION, body, re.S):
                parameters = [rust_class(p.split(":", 1)[1], structs, cache) for p in split_top(m.group(2))]
                found.append((module[:-3] + ".dll", m.group(1), parameters, rust_class(m.group(3) or "", structs, cache)))
    return found


CPP_HEAD = r"""// Written by check.py. Do not edit.
#define WIN32_LEAN_AND_MEAN
#define NOMINMAX
#define _WIN32_WINNT 0x0A00
#include <winsock2.h>
#include <ws2tcpip.h>
#include <windows.h>
#include <iphlpapi.h>
#include <mstcpip.h>
#include <mswsock.h>
#include <winioctl.h>
#include <stddef.h>
#include <stdio.h>
#include <stdlib.h>
#include <string>
#include <type_traits>

#pragma comment(lib, "ws2_32.lib")

static int checks = 0, failures = 0;
static void report(bool ok, const std::string& what) {
    checks++;
    if (!ok) { failures++; printf("FAIL %s\n", what.c_str()); }
}

// The notation of check.py: v (void), u4 or i8 (unsigned or signed integer of that many bytes), e4 (an enum), o8 (a
// struct or union by value), p:SIZE (a pointer to what is SIZE bytes), p:v (to void), p:f (to a function).
template <class T> std::string cls() {
    if constexpr (std::is_void_v<T>) return "v";
    else if constexpr (std::is_pointer_v<T>) {
        using P = std::remove_cv_t<std::remove_pointer_t<T>>;
        if constexpr (std::is_void_v<P>) return "p:v";
        else if constexpr (std::is_function_v<P>) return "p:f";
        else return "p:" + std::to_string(sizeof(P));
    }
    else if constexpr (std::is_enum_v<T>) return "e" + std::to_string(sizeof(T));
    else if constexpr (std::is_integral_v<T>) return std::string(std::is_signed_v<T> ? "i" : "u") + std::to_string(sizeof(T));
    else return "o" + std::to_string(sizeof(T));
}

// Whether the Rust side's class `r` says what the header's class `c` says. The loosenings, each on purpose:
//  * `p:*` (a `Handle`, or `*mut u8`) is any pointer, since the Rust side writes bytes for what the header hides;
//  * a pointer to void or to a function is any pointer, whatever the Rust side says it points to;
//  * a `usize` may stand for a pointer (a callback that is passed as 0);
//  * an enum is any integer of its size, and a LARGE_INTEGER is an `i64`.
static bool agrees(const std::string& r, const std::string& c) {
    if (r == c) return true;
    if (r[0] == 'p' && c[0] == 'p') return r == "p:*" || c == "p:v" || c == "p:f" || r == "p:f" || c == "p:" + r.substr(2);
    if (c[0] == 'e') return (r[0] == 'u' || r[0] == 'i') && r.substr(1) == c.substr(1);
    if (c == "o8") return r == "i8";
    if (c[0] == 'p') return r == "u8";
    return false;
}

template <class F> struct sig;
template <class R, class... A> struct sig<R (*)(A...)> {
    static std::string result() { return cls<R>(); }
    static std::vector<std::string> parameters() { return {cls<A>()...}; }
};

template <class F> static void function(const char* name, const char* result, std::vector<std::string> parameters) {
    std::string who = std::string("function ") + name;
    bool ok = agrees(result, sig<F>::result()) ;
    if (!ok) printf("  %s: result is %s, the header says %s\n", name, result, sig<F>::result().c_str());
    auto actual = sig<F>::parameters();
    bool same = actual.size() == parameters.size();
    if (!same) printf("  %s: %zu parameters, the header says %zu\n", name, parameters.size(), actual.size());
    for (size_t i = 0; same && i < actual.size(); i++)
        if (!agrees(parameters[i], actual[i])) {
            same = false;
            printf("  %s: parameter %zu is %s, the header says %s\n", name, i + 1, parameters[i].c_str(), actual[i].c_str());
        }
    report(ok && same, who);
}

static void page(const char* name, const std::string& header_says, const std::string& result, const std::vector<std::string>& parameters) {
    std::string mine = result + "(";
    for (size_t i = 0; i < parameters.size(); i++) mine += (i ? "," : "") + parameters[i];
    report(mine + ")" == header_says, std::string("function ") + name + " (Microsoft's page, no header): the declaration is " + mine + "), the page says " + header_says);
}

static void exported(const char* dll, const char* name) {
    HMODULE module = LoadLibraryA(dll);
    report(module && GetProcAddress(module, name), std::string(dll) + " exports " + name);
}

// `header_bytes` is the size of the header's own type for the number (0: not asked). A number that is 8 bytes there and
// narrower here is cut, and cut it can look the same (`INVALID_SOCKET` as a `u32` is 0xFFFFFFFF), so it fails.
static void value(const char* name, unsigned long long actual, unsigned long long wanted, int bytes,
                  size_t header_bytes = 0) {
    unsigned long long mask = bytes == 8 ? ~0ULL : (1ULL << (8 * bytes)) - 1;
    bool ok = (actual & mask) == wanted;
    if (!ok) printf("  %s: the header says %llu, consts.rt says %llu\n", name, actual & mask, wanted);
    if (header_bytes == 8 && bytes < 8) {
        ok = false;
        printf("  %s: the header's type is 8 bytes, consts.rt's is %d\n", name, bytes);
    }
    report(ok, std::string("constant ") + name);
}

static void shape(const char* name, size_t size, size_t wanted_size, size_t align, size_t wanted_align) {
    report(size == wanted_size && align == wanted_align, std::string("struct ") + name + " size/alignment " + std::to_string(size) + "/" + std::to_string(align) + ", wanted " + std::to_string(wanted_size) + "/" + std::to_string(wanted_align));
}

// A struct of which `std` has only the first fields: the SDK's is at least as long, and aligned the same.
static void prefix(const char* name, size_t size, size_t wanted_size, size_t align, size_t wanted_align) {
    report(size >= wanted_size && align == wanted_align, std::string("struct ") + name + " (a prefix) size/alignment " + std::to_string(size) + "/" + std::to_string(align) + ", wanted at least " + std::to_string(wanted_size) + "/" + std::to_string(wanted_align));
}

static void field(const char* name, size_t offset, size_t wanted_offset, size_t size, size_t wanted_size) {
    report(offset == wanted_offset && size == wanted_size, std::string("field ") + name + " offset/size " + std::to_string(offset) + "/" + std::to_string(size) + ", wanted " + std::to_string(wanted_offset) + "/" + std::to_string(wanted_size));
}

// handle.rt: a handle that Windows gives is a multiple of 4 below 2^32, so it is never 0, 1 or 2.
static void handles() {
    int count = 0, odd = 0, high = 0;
    for (int i = 0; i < 2000; i++) {
        HANDLE h = (i % 3 == 0) ? CreateEventW(0, 0, 0, 0)
                 : (i % 3 == 1) ? CreateFileW(L"NUL", GENERIC_READ, 7, 0, OPEN_EXISTING, 0, 0)
                                : CreateWaitableTimerW(0, 0, 0);
        if (!h || h == INVALID_HANDLE_VALUE) continue;
        count++;
        unsigned long long v = (unsigned long long)h;
        if (v & 3) odd++;
        if (v >> 32) high++;
    }
    HANDLE read_end, write_end;
    if (CreatePipe(&read_end, &write_end, 0, 0)) { count += 2; odd += ((unsigned long long)read_end & 3) != 0; odd += ((unsigned long long)write_end & 3) != 0; }
    printf("handles: %d made, %d not a multiple of 4, %d above 2^32\n", count, odd, high);
    report(count >= 1000 && odd == 0 && high == 0, "handles are multiples of 4 below 2^32");
}

// ws2_32.rt: a SOCKET that Windows gives is a multiple of 4 below 2^32 (so is a handle), and is not INVALID_SOCKET.
static void sockets() {
    WSADATA data;
    int started = WSAStartup(MAKEWORD(2, 2), &data);
    report(started == 0 && data.wVersion == MAKEWORD(2, 2), "WSAStartup(2.2) answers 2.2");
    if (started != 0) return;
    int count = 0, odd = 0, high = 0, invalid = 0;
    for (int i = 0; i < 600; i++) {
        SOCKET s = (i % 3 == 0) ? socket(AF_INET, SOCK_STREAM, 0)
                 : (i % 3 == 1) ? socket(AF_INET, SOCK_DGRAM, 0)
                                : WSASocketW(AF_INET6, SOCK_STREAM, 0, 0, 0,
                                             WSA_FLAG_OVERLAPPED | WSA_FLAG_NO_HANDLE_INHERIT);
        if (s == INVALID_SOCKET) { if (i % 3 != 2) invalid++; continue; }
        count++;
        if (s & 3) odd++;
        if (s >> 32) high++;
        closesocket(s);
    }
    printf("sockets: %d made, %d not a multiple of 4, %d above 2^32, %d refused\n", count, odd, high, invalid);
    report(count >= 400 && odd == 0 && high == 0 && invalid == 0, "sockets are multiples of 4 below 2^32");
    WSACleanup();
}

int main() {
    const char* sdk = getenv("WindowsSDKVersion");
    printf("MSVC %d, Windows SDK %s\n", _MSC_FULL_VER, sdk ? sdk : "(WindowsSDKVersion is not set)");
"""

CPP_TAIL = r"""    handles();
    sockets();
    printf("%d checks, %d failed\n", checks, failures);
    return failures != 0;
}
"""


def generate():
    structs = parse_structs()
    cache = {}
    lines = ["#include <vector>"]
    out = []
    functions = parse_functions(structs, cache)
    for dll, name, parameters, result in functions:
        out.append(f'    exported("{dll}", "{name}");')
        plist = "{" + ", ".join(f'"{p}"' for p in parameters) + "}"
        if name in NO_HEADER:
            out.append(f'    page("{name}", "{NO_HEADER[name]}", "{result}", {plist});')
        else:
            out.append(f'    function<decltype(&{name})>("{name}", "{result}", {plist});')
    for name, kind, number in parse_consts():
        size = layout(kind, structs, cache)[0]
        wanted = number % (1 << (8 * size))  # a negative number as the header's cast to the type gives it
        out.append(f'    value("{name}", (unsigned long long)({name}), {wanted}ULL, {size}, sizeof({name}));')
    for name, number in parse_rows():
        out.append(f'    value("errno_of row {name}", (unsigned long long)({name}), {number}ULL, 4);')
    for name, (c_name, c_fields) in STRUCTS.items():
        if name not in structs:
            raise SystemExit(f"check.py: types.rt has no struct {name}")
        fields = structs[name]
        if len(fields) != len(c_fields):
            raise SystemExit(f"check.py: {name} has {len(fields)} fields, the table says {len(c_fields)}")
        size, align = layout(name, structs, cache)
        shape = "prefix" if name in PREFIXES else "shape"
        out.append(f'    {shape}("{name}", sizeof({c_name}), {size}, alignof({c_name}), {align});')
        for (field_name, kind), c_field, (offset, field_size) in zip(fields, c_fields, cache[name][2]):
            out.append(f'    field("{name}.{field_name}", offsetof({c_name}, {c_field}), {offset}, sizeof((({c_name}*)0)->{c_field}), {field_size});')
    for name in structs:
        if name not in STRUCTS:
            raise SystemExit(f"check.py: struct {name} of types.rt has no entry in STRUCTS")
    return "\n".join(lines) + "\n" + CPP_HEAD + "\n".join(out) + "\n" + CPP_TAIL


def check_errno():
    import errno
    numbers = [(m.group(1), int(m.group(2))) for m in re.finditer(r"^pub const (E[A-Z0-9]+): u16 = (\d+);", read("error.rt"), re.M)]
    bad = 0
    for name, number in numbers:
        if getattr(errno, name, None) != number:
            bad += 1
            print(f"FAIL {name}: error.rt says {number}, this host says {getattr(errno, name, None)}")
    print(f"{len(numbers)} errno numbers checked, {bad} differ")
    return bad != 0 or not numbers


def main():
    command = sys.argv[1] if len(sys.argv) > 1 else ""
    if command == "cpp" and len(sys.argv) == 3:
        with open(sys.argv[2], "w", encoding="utf-8", newline="\n") as f:
            f.write(generate())
    elif command == "run":
        vcvars = os.environ.get(
            "VCVARS", r"C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\VC\Auxiliary\Build\vcvars64.bat")
        with open("sdk_check.cpp", "w", encoding="utf-8", newline="\n") as f:
            f.write(generate())
        build = f'call "{vcvars}" >nul && cl /nologo /EHsc /std:c++17 /utf-8 sdk_check.cpp /Fe:sdk_check.exe && sdk_check.exe'
        # One string and not a list: a list would write the quotes inside as \", which cmd does not know. With /s, cmd
        # takes off the outer pair of quotes and leaves the rest as it is.
        sys.exit(subprocess.run(f'cmd /s /c "{build}"').returncode)
    elif command == "errno":
        sys.exit(check_errno())
    elif command == "list":
        structs = parse_structs()
        cache = {}
        print(len(parse_functions(structs, cache)), "functions,", len(parse_consts()), "constants,", len(structs), "structs")
    else:
        sys.exit(__doc__)


if __name__ == "__main__":
    main()
