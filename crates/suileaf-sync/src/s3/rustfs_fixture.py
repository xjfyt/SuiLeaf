"""Disposable offline RustFS. Only launched by the explicit Rust integration test."""
import base64
import json
import os
import pathlib
import secrets
import socketserver
import subprocess as sp
import sys
import tempfile
import threading
import time

# Pinned RustFS 1.0.7. Never pull images from within the test.
IMAGE = "rustfs/rustfs@sha256:69bd3c4d8d79b74723bfd68c9fbd9085155d4d4b44a5a136d87502f3075cc68c"
LOOPBACK = "127.0.0.1"
START = """
set -eu
umask 077
mkdir /tmp/test-tls
IFS= read -r RUSTFS_ACCESS_KEY
IFS= read -r RUSTFS_SECRET_KEY
export RUSTFS_ACCESS_KEY RUSTFS_SECRET_KEY
IFS= read -r cert
IFS= read -r key
printf '%s' "$cert" | base64 -d > /tmp/test-tls/rustfs_cert.pem
printf '%s' "$key" | base64 -d > /tmp/test-tls/rustfs_key.pem
unset cert key
exec /usr/bin/rustfs server --address 127.0.0.1:9000 --tls-path /tmp/test-tls /data
"""


def certificates(path):
    def openssl(*args):
        sp.run(["openssl", *args], cwd=path, stdin=sp.DEVNULL, stdout=sp.DEVNULL,
               stderr=sp.DEVNULL, check=True, timeout=20)

    openssl("req", "-new", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "1",
            "-subj", "/CN=SuiLeaf ephemeral test CA", "-addext", "basicConstraints=critical,CA:TRUE",
            "-keyout", "ca.key", "-out", "ca.pem")
    openssl("req", "-new", "-newkey", "rsa:2048", "-nodes", "-subj", "/CN=" + LOOPBACK,
            "-keyout", "leaf.key", "-out", "leaf.csr")
    (path / "extensions").write_text("subjectAltName=IP:" + LOOPBACK +
                                     "\nbasicConstraints=critical,CA:FALSE\nextendedKeyUsage=serverAuth\n")
    openssl("x509", "-req", "-in", "leaf.csr", "-CA", "ca.pem", "-CAkey", "ca.key",
            "-CAcreateserial", "-days", "1", "-extfile", "extensions", "-out", "leaf.pem")
    return ((path / "ca.pem").read_text(), (path / "leaf.pem").read_bytes(),
            (path / "leaf.key").read_bytes())


class Tunnel(socketserver.BaseRequestHandler):
    """Bridge only to loopback inside the container's isolated network namespace."""

    def handle(self):
        sp.run(["docker", "exec", "-i", self.server.container, "nc", "-n", LOOPBACK, "9000"],
               stdin=self.request, stdout=self.request, stderr=sp.DEVNULL, timeout=120)


def serve(container):
    with tempfile.TemporaryDirectory() as tmp:
        ca, cert, key = certificates(pathlib.Path(tmp))
    access, secret = secrets.token_hex(10), secrets.token_hex(20)
    with sp.Popen(["docker", "start", "-ai", container], stdin=sp.PIPE, stdout=sp.DEVNULL,
                  stderr=sp.DEVNULL) as process:
        try:
            process.stdin.write(b"\n".join([access.encode(), secret.encode(), base64.b64encode(cert),
                                            base64.b64encode(key), b""]))
            process.stdin.close()
            for _ in range(40):
                if process.poll() is not None:
                    raise RuntimeError("isolated storage stopped")
                ready = sp.run(["docker", "exec", container, "nc", "-zn", LOOPBACK, "9000"],
                               stdin=sp.DEVNULL, stdout=sp.DEVNULL, stderr=sp.DEVNULL, timeout=5)
                if ready.returncode == 0:
                    break
                time.sleep(0.25)
            else:
                raise RuntimeError("isolated storage did not start")
            with socketserver.ThreadingTCPServer((LOOPBACK, 0), Tunnel) as server:
                server.daemon_threads = True
                server.container = container
                threading.Thread(target=server.serve_forever, daemon=True).start()
                # Private pipe to the test process. Never print credentials on a terminal.
                print(json.dumps(dict(ca=ca, access=access, secret=secret,
                                      port=server.server_address[1])), flush=True)
                sys.stdin.read(1)
                server.shutdown()
        finally:
            remove(container)


def remove(container):
    sp.run(["docker", "rm", "-fv", container], stdin=sp.DEVNULL, stdout=sp.DEVNULL,
           stderr=sp.DEVNULL, timeout=20, check=True)


def main():
    if sys.stdout.isatty() or sys.stdin.readline().strip() != "suileaf-isolated-test":
        raise RuntimeError("run via cargo test")
    endpoint = os.environ.get("DOCKER_HOST") or sp.check_output([
        "docker", "context", "inspect", "--format", "{{.Endpoints.docker.Host}}"
    ], stdin=sp.DEVNULL, timeout=10).decode().strip()
    if not endpoint.startswith(("unix:///", "npipe:////./pipe/")):
        raise RuntimeError("only a local Docker socket is allowed")
    # Pin the verified local engine even if the selected context later changes.
    os.environ.pop("DOCKER_CONTEXT", None)
    os.environ["DOCKER_HOST"] = endpoint
    container = sp.check_output([
        "docker", "create", "--pull", "never", "--network", "none", "--log-driver", "none",
        "--cpus", "1", "--memory", "512m", "--tmpfs", "/data:uid=10001,gid=10001,size=64m",
        "--tmpfs", "/logs:uid=10001,gid=10001,size=16m", "--env", "RUSTFS_CONSOLE_ENABLE=false",
        "--entrypoint", "/bin/sh", "-i", IMAGE, "-c", START
    ], stdin=sp.DEVNULL, timeout=20).decode().strip()
    try:
        serve(container)
    except BaseException:
        # Also cover failure to generate certificates or start the Docker CLI.
        try:
            remove(container)
        except sp.CalledProcessError:
            pass
        raise


if __name__ == "__main__":
    main()
