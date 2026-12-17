"""Loopback smoke test for a TiDB test database seeded with the repo's alice fixture."""
import json
import os
from pathlib import Path
import secrets
import socket
import subprocess
import time

import requests


def run():
    if os.environ.get("APP_STORAGE") != "tidb":
        raise RuntimeError("APP_STORAGE=tidb required")
    binary = Path("target/debug") / ("ims.exe" if os.name == "nt" else "ims")
    session = requests.Session()
    session.trust_env = False
    session.headers["Accept-Encoding"] = "identity"
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        addr = "127.0.0.1:" + str(s.getsockname()[1])
    base = "http://" + addr
    proc = subprocess.Popen([binary], env=dict(os.environ, APP_LISTEN_ADDR=addr),
                            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    try:
        for _ in range(100):
            if proc.poll() is not None:
                raise RuntimeError("server stopped during startup")
            try:
                if session.get(base + "/", timeout=1).ok:
                    break
            except requests.ConnectionError:
                pass
            time.sleep(0.1)
        else:
            raise TimeoutError("startup")
        account = {"username": "alice", "password": "alice123"}
        login = session.post(base + "/auth/login", json=account, timeout=10).json()
        session.headers["Authorization"] = "Bearer " + login["data"]["token"]
        user = session.get(base + "/user/status", timeout=5).json()["data"]
        assert user["username"] == "alice" and "password" not in user
        with session.get(base + "/chat", stream=True, timeout=8) as a, \
             session.get(base + "/chat", stream=True, timeout=8) as b:
            msg = {"conversation_id": "d4d4d4d4-d4d4-d4d4-d4d4-d4d4d4d4d4d4",
                   "type": "text", "content": {"text": "中文🦀" + secrets.token_hex(6)}}
            assert session.post(base + "/chat", json=msg, timeout=5).json()["code"] == 200
            for response in (a, b):
                line = next(x for x in response.iter_lines(chunk_size=1) if x.startswith(b"data:"))
                event = json.loads(line[5:])
                assert event["content"] == msg["content"] and event["sender_id"] == user["id"]
        print("PASS login, public profile, HTTP POST -> two SSE subscribers")
    finally:
        if proc.poll() is None:
            proc.terminate()
        proc.wait(timeout=10)
        session.close()


if __name__ == "__main__":
    run()
