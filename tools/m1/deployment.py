"""Optional Linux smoke test with a transient system service and TLS reverse proxy."""
import asyncio
import os
import shutil
import ssl
import subprocess
import tempfile
from pathlib import Path

import aiohttp

from integrations import Providers, instance, random
from lab import HOST, port, service
from verify import Console


async def exercise():
    env = {}

    def prepare(binary, settings, _):
        # Run the second process as an unprivileged service, with its own
        # private installation and a copy of the disposable configuration.
        shutil.copy(binary, root/"nextapi")
        (root/"nextapi").chmod(0o755)
        config = root/"config"
        shutil.copyfile(settings["NEXTAPI_INTEGRATIONS"], config)
        config.chmod(0o600)
        shutil.chown(config, "nobody")
        env.update(settings, NEXTAPI_INTEGRATIONS=str(config), NEXTAPI_LISTEN=f"{HOST}:{port()}")
        return binary

    with tempfile.TemporaryDirectory(dir="/var/tmp") as directory:
        root = Path(directory)
        root.chmod(0o711)
        with instance(Providers(), before_serve=prepare) as (origin, users, _, _):
            listen = f"{HOST}:{port()}"
            subprocess.run(["openssl", "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "1",
                            "-subj", "/CN=localhost", "-addext", f"subjectAltName=IP:{HOST}",
                            "-keyout", "key", "-out", "cert"], cwd=root, check=True, stderr=subprocess.DEVNULL)
            (root/"nginx.conf").write_text(f"""
                daemon off;
                pid nginx.pid;
                error_log stderr notice;
                events {{}}
                http {{
                    access_log off;
                    client_body_temp_path body;
                    proxy_temp_path proxy;
                    fastcgi_temp_path fastcgi;
                    uwsgi_temp_path uwsgi;
                    scgi_temp_path scgi;
                    server {{
                        listen {listen} ssl;
                        ssl_certificate cert;
                        ssl_certificate_key key;
                        location / {{
                            proxy_pass http://{env["NEXTAPI_LISTEN"]};
                            proxy_http_version 1.1;
                            proxy_buffering off;
                            proxy_set_header Upgrade $http_upgrade;
                            proxy_set_header Connection upgrade;
                        }}
                    }}
                }}
            """)
            nginx = [os.getenv("NGINX", "nginx"), "-p", directory, "-c", "nginx.conf", "-e", "stderr"]
            unit = "nextapi-check-"+random()
            command = ["systemd-run", "--quiet", "--collect", "--uid=nobody", "--unit="+unit,
                       "--property=Type=exec", "--property=RuntimeMaxSec=90", *("--setenv="+k for k in env), root/"nextapi", "serve"]
            async with aiohttp.ClientSession(cookie_jar=aiohttp.DummyCookieJar()) as client:
                admin = Console(client, origin)
                await admin.login(users[0])
                tls = ssl.create_default_context(cafile=str(root/"cert"))
                subprocess.run(command, env=env, check=True, timeout=15)
                try:
                    async with asyncio.timeout(15):
                        while True:
                            try:
                                async with client.get("http://"+env["NEXTAPI_LISTEN"]+"/health/ready") as ready:
                                    if ready.status == 200:
                                        break
                            except aiohttp.ClientConnectionError:
                                pass
                            await asyncio.sleep(0.2)
                    with service(nginx, root, b"start worker process"):
                        for path, status in (("/health/ready", 200), ("/", 200), ("/v1/models", 401)):
                            headers = {"Accept": "text/html"} if path == "/" else {}
                            async with client.get("https://"+listen+path, ssl=tls, headers=headers) as response:
                                assert response.status == status, (path, response.status)
                        cookie = "; ".join(k+"="+v for k, v in admin.session.items())
                        async with client.ws_connect("wss://"+listen+"/api/v2/admin/metrics/live",
                                                     origin=origin, headers={"Cookie": cookie}, ssl=tls) as ws:
                            assert (await ws.receive_json(timeout=5))["accounts"] == 0
                finally:
                    subprocess.run(["systemctl", "stop", unit], stderr=subprocess.DEVNULL, timeout=15)


if __name__ == "__main__":
    asyncio.run(exercise())
