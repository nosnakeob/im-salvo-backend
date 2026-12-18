"""Run in a disposable seeded test database only, with IM_PREPARE and STRATA_BIN set."""
import json
import os
import socket
import subprocess
import time
from pathlib import Path
import requests

def events(res):
    res.raise_for_status()
    event = None
    for line in res.iter_lines(chunk_size=1):
        if line.startswith(b"event:"):
            event = line[6:].strip().decode()
        if line.startswith(b"data:"):
            yield event, json.loads(line[5:])

def smoke(enabled):
    with socket.socket() as s:
        s.bind(("127.0.0.1",0))
        addr="127.0.0.1:"+str(s.getsockname()[1])
    url="http://"+addr
    env=dict(os.environ,APP_LISTEN_ADDR=addr)
    if not enabled: env.pop("IM_PREPARE",None)
    binary=Path("target/debug")/("ims.exe" if os.name=="nt" else "ims")
    proc=subprocess.Popen([binary],env=env,stdout=subprocess.DEVNULL)
    client=requests.Session()
    client.trust_env=False
    try:
        for _ in range(100):
            if proc.poll() is not None: raise RuntimeError("early exit")
            try:
                if client.get(url,timeout=1).ok: break
            except requests.ConnectionError:time.sleep(.1)
        assert client.get(url+"/assistant",timeout=4).status_code==401
        data=client.post(url+"/auth/login",json={"username":"alice","password":"alice123"},timeout=10).json()
        client.headers["Authorization"]="Bearer "+data["data"]["token"]
        def ask(text):
            return client.post(url+"/assistant",json={"text":text,"public":False},stream=True,timeout=330)
        def history():
            return client.get(url+"/assistant",timeout=5).json()["data"]
        before=history()
        assert list(events(ask("   ")))[0][0]=="error"
        if not enabled:
            assert "未配置" in list(events(ask("你好")))[0][1]
            assert before==history()
            print("PASS disabled, validation, unauthenticated",flush=True)
            return
        with ask("写一篇长文章介绍长江流域。") as running:
            live=events(running)
            assert next(live)[0]=="question"
            assert "忙" in list(events(ask("另一请求")))[0][1]
        time.sleep(1)
        assert len(history())==len(before)+1
        print("PASS busy and disconnect, question preserved",flush=True)
        t=time.monotonic()
        parts=[]
        with ask("请用一句中文解释什么是向量数据库。") as response:
            for event,item in events(response):
                if event=="error":raise RuntimeError(item)
                if event=="delta":
                    parts.append(item)
                    if len(parts)==1: print("first delta seconds",round(time.monotonic()-t,2),flush=True)
                if event=="done":
                    assert "".join(parts).strip()==item["content"]["text"]
                    assert history()[-1]==item
                    print("PASS persisted response",len(parts),"deltas",round(time.monotonic()-t,2),"seconds",flush=True)
                    return
        raise AssertionError("missing done")
    finally:
        client.close()
        proc.terminate()
        proc.wait(8)

if __name__=="__main__":
    assert os.environ.get("APP_STORAGE")=="tidb"
    smoke(False)
    smoke(True)
