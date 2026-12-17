"""Exercise worker cleanup using real Xray with localhost-only test listeners."""
import json
import os
import signal
import socket
import subprocess
import sys
import time
from pathlib import Path

LINK = "vless://6e648f7b-228a-4f02-a582-6b251cdfaf32@127.0.0.1:34443#Test"
BINARY = Path(sys.argv[1] if len(sys.argv) > 1 else "target/release/anemone").resolve()


def launch():
    worker = subprocess.Popen([BINARY, "--anemone-core-worker"], stdin=subprocess.PIPE,
                              stdout=subprocess.PIPE, start_new_session=True)
    worker.stdin.write(json.dumps({"Probe": {"link": LINK}}).encode() + b"\n")
    worker.stdin.flush()
    response = json.loads(worker.stdout.readline())
    assert "Ready" in response, response
    child = int(subprocess.check_output(["pgrep", "-P", str(worker.pid), "-x", "xray"]))
    return worker, child, response["Ready"]["http"]


def exists(pid):
    try:
        os.kill(pid, 0)
    except ProcessLookupError:
        return False
    return True


def assert_gone(worker, child, port):
    deadline = time.monotonic() + 5
    while time.monotonic() < deadline and (exists(child) or exists(worker)):
        time.sleep(.05)
    assert not exists(child), "Xray was not reaped"
    assert not exists(worker), "worker is still running"
    with socket.socket() as sock:
        sock.settimeout(.2)
        assert sock.connect_ex(("127.0.0.1", port)) != 0, "listener remains open"


if __name__ == "__main__":
    worker, child, port = launch()
    worker.stdin.close()
    assert worker.wait(timeout=5) == 0
    assert_gone(worker.pid, child, port)
    print("normal stop passed", flush=True)
    for freeze in (False, True):
        read_fd, write_fd = os.pipe()
        parent = os.fork()
        if parent == 0:
            os.close(read_fd)
            worker, child, port = launch()
            os.write(write_fd, f"{worker.pid} {child} {port}".encode())
            os.close(write_fd)
            signal.pause()
            os._exit(1)
        os.close(write_fd)
        worker_pid, child, port = map(int, os.read(read_fd, 256).split())
        os.close(read_fd)
        if freeze:
            os.kill(child, signal.SIGSTOP)
        os.kill(parent, signal.SIGKILL)
        os.waitpid(parent, 0)
        assert_gone(worker_pid, child, port)
        print("force quit passed, frozen Xray =", freeze, flush=True)


def replace_session():
    """No interface or system proxy changes. Substitute a local API listener."""
    import tempfile
    import shutil
    with tempfile.TemporaryDirectory() as root:
        binary = Path(root, "anemone")
        shutil.copy2(BINARY, binary)
        core = Path(root, "xray")
        core.write_text(f"#!{sys.executable}\n" + """
import json, socket, sys, time
conf = json.load(sys.stdin)
s = socket.socket()
s.bind(('127.0.0.1', int(conf['api']['listen'].split(':')[1])))
s.listen()
time.sleep(30)
""")
        core.chmod(0o700)

        def connect():
            process = subprocess.Popen([binary, "--anemone-core-worker"], stdin=subprocess.PIPE,
                                       stdout=subprocess.PIPE, env=dict(os.environ, HOME=root))
            request = {"Connect": {"link": LINK, "tun": True, "service": "", "policy": {}}}
            process.stdin.write(json.dumps(request).encode() + b"\n")
            process.stdin.flush()
            response = json.loads(process.stdout.readline())
            assert "Ready" in response, response
            return process, response["Ready"]["api"]

        first, first_port = connect()
        second, second_port = connect()
        assert first.wait(timeout=4) == 0
        if first_port != second_port:
            with socket.socket() as sock:
                assert sock.connect_ex(("127.0.0.1", first_port)) != 0
        second.stdin.close()
        assert second.wait(timeout=4) == 0
        print("previous session released before new session was ready")


if __name__ == "__main__":
    replace_session()


def legacy_orphans():
    """Only the packaged copy should be cleaned up, never the unrelated one."""
    import shutil
    import tempfile
    with tempfile.TemporaryDirectory() as temp:
        root = Path(temp).resolve()
        app = root / "Anemone.app/Contents/MacOS"
        other = root / "another-client"
        app.mkdir(parents=True)
        other.mkdir()
        shutil.copy2(BINARY, app / "anemone")
        for folder in (app, other):
            shutil.copy2(BINARY.with_name("xray"), folder / "xray")

        def orphan(folder):
            r, w = os.pipe()
            parent = os.fork()
            if not parent:
                os.close(r)
                with socket.socket() as sock:
                    sock.bind(("127.0.0.1", 0))
                    port = sock.getsockname()[1]
                config = {"inbounds":[{"listen":"127.0.0.1","port":port,"protocol":"http"}],
                          "outbounds":[{"protocol":"blackhole"}]}
                xray = subprocess.Popen([folder / "xray","run","-c","stdin:"],
                                        stdin=subprocess.PIPE,stdout=subprocess.DEVNULL,
                                        stderr=subprocess.DEVNULL,start_new_session=True)
                xray.stdin.write(json.dumps(config).encode())
                xray.stdin.close()
                os.write(w, str(xray.pid).encode())
                os._exit(0)
            os.close(w)
            pid = int(os.read(r, 100))
            os.close(r)
            os.waitpid(parent, 0)
            return pid

        owned, unrelated = orphan(app), orphan(other)
        try:
            time.sleep(.5)
            assert exists(owned) and exists(unrelated)
            # Empty service and invalid link prevent all network changes after cleanup.
            cmd = {"Connect":{"link":"invalid","service":"","tun":True,"policy":{}}}
            with subprocess.Popen([app / "anemone", "--anemone-core-worker"],
                                  stdin=subprocess.PIPE,stdout=subprocess.PIPE,text=True,
                                  env=dict(os.environ,HOME=str(root))) as worker:
                worker.stdin.write(json.dumps(cmd)+"\n")
                worker.stdin.flush()
                assert "Failed" in json.loads(worker.stdout.readline())
            assert not exists(owned) and exists(unrelated)
            print("legacy cleanup passed, unrelated Xray survived")
        finally:
            for pid in (owned, unrelated):
                if exists(pid):
                    os.kill(pid,signal.SIGTERM)


if __name__ == "__main__" and sys.platform == "darwin":
    legacy_orphans()
