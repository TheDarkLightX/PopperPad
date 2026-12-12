"""Exercise the installed command boundary over loopback without enabling work."""
import json
import select
import subprocess
import sys
from contextlib import contextmanager

from popperpad.cli import main


@contextmanager
def service(home, *extra):
    argv = [sys.executable, "-B", "-m", "popperpad", "peer", "--home", str(home), "serve", *extra]
    with subprocess.Popen(argv, stdout=subprocess.PIPE, text=True) as process:
        try:
            assert select.select([process.stdout], [], [], 120)[0], "server did not start"
            yield json.loads(process.stdout.readline())["peer"]
        finally:
            if process.poll() is None:
                process.terminate()
                process.wait(timeout=30)


def test_cli_separate_service_allocation_plan_and_recovery(tmp_path, capsys):
    def run(who, *args):
        result = main(["peer", "--home", str(tmp_path / who), *args])
        output = capsys.readouterr()
        assert result == 0, output.err
        return json.loads(output.out)

    owner = run("owner", "init", "--client-only")["key"]
    worker = run("device", "init", "--client-only")["key"]
    issuer = run("service", "init", "--owner", owner, "--credits", "10")["issuer"]
    with service(tmp_path / "service") as link:
        assert link.startswith("pp://" + issuer + "@127.0.0.1:")
        run("owner", "allow", link, worker, "both")
        run("owner", "allocate", link, worker, "--amount", "2")
        job = run("owner", "post", link, "math", "--squares", "65", "--worker", worker,
                  "--mode", "credit", "--amount", "5")["job"]
        assert run("reader", "find", link, "math")["offers"] == [{"peer": link, "job": job}]
        assert run("reader", "show", link, job)["publisher"] == owner
        plan = run("reader", "plan", link, "math", "--publisher", owner, "--mode", "credit",
                   "--minimum", "5", "--kind", "squares", "--device", worker, "32")
        assert plan["assignments"] == [{"worker": worker, "job": job}]
        assert run("device", "worker", "status") == {"state": "disabled", "last": None}
        assert run("owner", "balance", link)["credit"] == 3
        request = run("owner", "requests", "--limit", "1")["requests"][0]["request"]
    path = str(tmp_path / "receipt.json")
    ack = run("owner", "receipt", request, "--export", path)
    assert ack == run("reader", "check-receipt", path, "--issuer", issuer, "--request", request)
    with service(tmp_path / "service", "--expected-head", ack["head"]) as restored:
        assert run("owner", "retry", restored, request) == ack["receipt"]
        run("owner", "cancel", restored, job)
        assert run("owner", "balance", restored)["credit"] == 8
        assert run("device", "balance", restored)["credit"] == 2
    assert not (tmp_path / "reader").exists()
