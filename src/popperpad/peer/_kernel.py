"""Closed child. No package imports, keys, environment, file names or network input.

The supervisor hashes this source, then runs exactly those bytes in an isolated
interpreter. After setup each input byte authorizes at most one numeric chunk.
"""
import ctypes
import json
import math
import os
import resource
import sys

CHUNK = 16384
# The first stage has period 8 because (a + 8)**2 == a**2 modulo 16.
# Each following odd modulus extends the preceding period by its own factor.
SQUARE_MODULI = (16, 9, 5, 7)


def linux():
    os.sched_setscheduler(0, os.SCHED_IDLE, os.sched_param(0))
    if os.sched_getscheduler(0) != os.SCHED_IDLE:
        raise RuntimeError("idle scheduling unavailable")
    lib = ctypes.CDLL("libseccomp.so.2")
    lib.seccomp_init.argtypes = [ctypes.c_uint32]
    lib.seccomp_init.restype = ctypes.c_void_p
    lib.seccomp_syscall_resolve_name.argtypes = [ctypes.c_char_p]
    lib.seccomp_rule_add.argtypes = [ctypes.c_void_p, ctypes.c_uint32, ctypes.c_int, ctypes.c_uint]
    lib.seccomp_load.argtypes = [ctypes.c_void_p]
    # SCMP_ACT_KILL_THREAD is sufficient for this single-thread, no-clone process.
    ctx = lib.seccomp_init(0)
    if not ctx:
        raise RuntimeError("filter initialization failed")
    allowed = (b"read write close exit exit_group brk mmap munmap mremap madvise "
               b"futex clock_gettime getrusage rt_sigreturn").split()
    for name in allowed:
        number = lib.seccomp_syscall_resolve_name(name)
        if number < 0 or lib.seccomp_rule_add(ctx, 0x7fff0000, number, 0):
            raise RuntimeError("filter setup failed")
    if lib.seccomp_load(ctx):
        raise RuntimeError("isolation refused")


def mac_address_limit(space):
    """Bound new virtual mappings after charging the interpreter's resident pages."""
    # MACH_TASK_BASIC_INFO from <mach/task_info.h>. Shared mappings can make
    # the address space much larger than the child's actual resident footprint.
    system = ctypes.CDLL(None)
    word = ctypes.c_uint32
    task = word.in_dll(system, "mach_task_self_")
    data = (ctypes.c_uint64 * 6)()
    count = word(ctypes.sizeof(data) // ctypes.sizeof(word))
    query = system.task_info
    query.argtypes = [word, ctypes.c_int, ctypes.c_void_p, ctypes.POINTER(word)]
    query.restype = ctypes.c_int
    if query(task, 20, data, ctypes.byref(count)) != 0 or count.value != 12:
        raise RuntimeError("Mach task accounting unavailable")
    virtual, resident, peak = data[:3]
    if not 0 < resident <= virtual or max(resident, peak) >= space:
        raise RuntimeError("insufficient resident memory budget")
    return virtual + space - max(resident, peak)


def set_limit(name, cap):
    kind = getattr(resource, name)
    current, maximum = resource.getrlimit(kind)
    for prior in (current, maximum):
        if prior != resource.RLIM_INFINITY:
            cap = min(cap, prior)
    try:
        resource.setrlimit(kind, (cap, cap))
    except (ValueError, OSError) as exc:
        raise RuntimeError(f"cannot enforce {name} at {cap}") from exc
    if resource.getrlimit(kind) != (cap, cap):
        raise RuntimeError(f"{name} unavailable")


def check_resident(space):
    if sys.platform == "darwin" and not 0 < resource.getrusage(resource.RUSAGE_SELF).ru_maxrss <= space:
        raise RuntimeError("resident memory budget exceeded")


def darwin():
    os.nice(19)
    sandbox = ctypes.CDLL("/usr/lib/libsandbox.dylib")
    sandbox.sandbox_init.argtypes = [ctypes.c_char_p, ctypes.c_uint64, ctypes.c_void_p]
    if sandbox.sandbox_init(b"(version 1) (deny default)", 0, None) != 0:
        raise RuntimeError("isolation refused")


def square_wheel(target, stop, moduli):
    """Build increasing offsets that can still give a square in each period."""
    period, offsets = 1, (0,)
    for modulus in moduli:
        width = modulus // 2 if modulus % 4 == 0 else modulus
        span = period * width
        if span > stop:
            break
        squares = {b * b % modulus for b in range(width)}
        lifted = []
        for base in range(0, span, period):
            for offset in offsets:
                a = base + offset
                if (target - a*a) % modulus in squares:
                    lifted.append(a)
        period, offsets = span, tuple(lifted)
        if not offsets:
            break
    return period, offsets


def square_chunk(start, stop, target, wheel):
    """Check only this permitted slice, including both partial end blocks."""
    period, offsets = wheel
    if not offsets:
        return None
    for base in range(start - start % period, stop, period):
        for offset in offsets:
            a = base + offset
            if a < start:
                continue
            if a >= stop:
                return None
            other = target - a*a
            b = math.isqrt(other)
            if b*b == other:
                return a, b
    return None


def rank_chunk(start, stop, op, target, modulus, witness):
    """Evaluate every predicate, including the suffix after the first match."""
    if op == "equals":
        for n in range(start, stop):
            if n == target and witness is None:
                witness = n
    else:
        for n in range(start, stop):
            if n % modulus == target and witness is None:
                witness = n
    return witness


def run():
    cpu, space = map(int, sys.argv[1:3])
    # Parse only trusted supervisor-generated bounded scalar parameters.
    start, stop, op, target, modulus = json.loads(sys.argv[3])
    if op not in ("equals", "mod-equals", "two-squares"):
        raise ValueError("unsupported calculation")
    set_limit("RLIMIT_CORE", 0)
    set_limit("RLIMIT_FSIZE", 0)
    set_limit("RLIMIT_CPU", cpu)
    set_limit("RLIMIT_AS", mac_address_limit(space) if sys.platform == "darwin" else space)
    if sys.platform == "linux":
        linux()
    elif sys.platform == "darwin":
        darwin()
    else:
        raise RuntimeError("unsupported host")
    check_resident(space)
    witness = wheel = None
    cursor = start
    os.write(1, b"ready\n")
    while cursor < stop:
        if os.read(0, 1) != b"+":
            return
        end = min(cursor + CHUNK, stop)
        if op == "two-squares":
            # No per-job arithmetic until the first permit. Even an empty
            # wheel advances at most one chunk for each subsequent permit.
            if wheel is None:
                wheel = square_wheel(target, stop, SQUARE_MODULI)
            witness = square_chunk(cursor, end, target, wheel)
            if witness is not None:
                end = witness[0] + 1
        else:
            witness = rank_chunk(cursor, end, op, target, modulus, witness)
        check_resident(space)
        cursor = end
        done = cursor == stop or (op == "two-squares" and witness is not None)
        message = json.dumps([cursor, done, witness if done else None])
        os.write(1, (message + "\n").encode("ascii"))
        if done:
            return


if __name__ == "__main__":
    run()
    os._exit(0)
