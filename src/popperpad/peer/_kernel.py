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


def darwin():
    os.nice(19)
    sandbox = ctypes.CDLL("/usr/lib/libsandbox.dylib")
    sandbox.sandbox_init.argtypes = [ctypes.c_char_p, ctypes.c_uint64, ctypes.c_void_p]
    if sandbox.sandbox_init(b"(version 1) (deny default)", 0, None) != 0:
        raise RuntimeError("isolation refused")


def run():
    cpu, space = map(int, sys.argv[1:3])
    # Parse only trusted supervisor-generated bounded scalar parameters.
    start, stop, op, target, modulus = json.loads(sys.argv[3])
    if op not in ("equals", "mod-equals", "two-squares"):
        raise ValueError("unsupported calculation")
    for kind, cap in ((resource.RLIMIT_CORE, 0), (resource.RLIMIT_FSIZE, 0),
                      (resource.RLIMIT_CPU, cpu), (resource.RLIMIT_AS, space)):
        resource.setrlimit(kind, (cap, cap))
        if resource.getrlimit(kind) != (cap, cap):
            raise RuntimeError("resource limit unavailable")
    if sys.platform == "linux":
        linux()
    elif sys.platform == "darwin":
        darwin()
    else:
        raise RuntimeError("unsupported host")
    witness = None
    cursor = start
    os.write(1, b"ready\n")
    while cursor < stop:
        if os.read(0, 1) != b"+":
            return
        end = min(cursor + CHUNK, stop)
        for n in range(cursor, end):
            if op == "two-squares":
                other = target - n*n
                root = math.isqrt(other)
                if root*root == other:
                    witness = [n, root]
                    end = n + 1
                    break
            elif (n == target if op == "equals" else n % modulus == target) and witness is None:
                witness = n
        cursor = end
        done = cursor == stop or (op == "two-squares" and witness is not None)
        message = json.dumps([cursor, done, witness if done else None])
        os.write(1, (message + "\n").encode("ascii"))
        if done:
            return


if __name__ == "__main__":
    run()
    os._exit(0)
