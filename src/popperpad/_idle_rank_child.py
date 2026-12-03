"""One-shot, closed rank kernel. The supervisor supplies a checked slice."""
import json
import os
import resource
import sys


def main():
    cpu, space, encoded = sys.argv[1:]
    os.sched_setscheduler(0, os.SCHED_IDLE, os.sched_param(0))
    if os.sched_getscheduler(0) != os.SCHED_IDLE:
        raise RuntimeError("worker did not enter idle scheduling")
    resource.setrlimit(resource.RLIMIT_CPU, (int(cpu), int(cpu)))
    resource.setrlimit(resource.RLIMIT_AS, (int(space), int(space)))
    # The admitted kernel needs no files or network. Block regular file output
    # independently of the protocol, and return only the bounded result pipe.
    resource.setrlimit(resource.RLIMIT_FSIZE, (0, 0))
    start, stop, operation, target, modulus = json.loads(encoded)
    candidate = target
    if operation == "mod-equals":
        candidate = start + (target - start) % modulus
    elif operation != "equals":
        raise ValueError("unknown rank operation")
    print(json.dumps(candidate if start <= candidate < stop else None))


if __name__ == "__main__":
    main()
