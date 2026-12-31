"""Check a locally built OCI release on Linux with disposable loopback services."""
import asyncio
import json
import os
import shutil
import subprocess
import tempfile
from pathlib import Path

import aiohttp

from integrations import Providers, instance
from lab import HOST, port


async def exercise():
    engine = os.getenv("CONTAINER_ENGINE", "docker")
    image = os.getenv("NEXTAPI_IMAGE", "nextapi:local")
    run = [engine, "run", "--pull=never", "--rm", "--network=host", "--read-only"]
    release = json.loads(subprocess.check_output([*run, image, "version"]))
    assert release["embedded_web"]
    config = {}

    def capture(binary, settings, db):
        assert release == json.loads(subprocess.check_output([binary, "version"]))
        config.update(settings, NEXTAPI_LISTEN=f"{HOST}:{port()}")
        return binary

    with instance(Providers(), before_serve=capture), tempfile.TemporaryDirectory() as directory:
        path = Path(directory, "config")
        shutil.copyfile(config["NEXTAPI_INTEGRATIONS"], path)
        path.chmod(0o400)
        os.chown(path, 65532, 65532)
        config["NEXTAPI_INTEGRATIONS"] = "/config"
        env = dict(os.environ, **config)
        args = [*run, "-v", f"{path}:/config:ro", *("--env="+name for name in config)]
        assert subprocess.check_output([*args, image, "preflight"], env=env).strip() == b"initialized"
        container = subprocess.check_output([*args, "--detach", image], env=env, text=True).strip()
        try:
            async with aiohttp.ClientSession() as client, asyncio.timeout(25):
                origin = "http://"+config["NEXTAPI_LISTEN"]
                while True:
                    try:
                        async with client.get(origin+"/health/ready") as reply:
                            if reply.status == 200:
                                break
                    except aiohttp.ClientConnectionError:
                        pass
                    await asyncio.sleep(0.2)
                async with client.get(origin+"/", headers={"Accept": "text/html"}) as reply:
                    assert reply.status == 200 and reply.content_type == "text/html"
                async with client.get(origin+"/v1/models") as reply:
                    assert reply.status == 401
        finally:
            subprocess.run([engine, "stop", container], check=True, stdout=subprocess.DEVNULL, timeout=30)


if __name__ == "__main__":
    asyncio.run(exercise())
    print("OCI version, read-only config, preflight, readiness, embedded web and access checks passed")
