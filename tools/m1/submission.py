"""Exercise the administrator's implicit-TLS SMTP probe on loopback."""
import asyncio
import ssl
import subprocess
import tempfile
from email import message_from_bytes
from pathlib import Path

import aiohttp
from aiosmtpd.controller import Controller

from integrations import Providers, instance, random
from lab import HOST, port
from verify import Console


class Mailbox:
    def __init__(self):
        self.login = random()
        self.password = random()
        self.delivered = []

    def authenticate(self, mechanism, login, password):
        return login == self.login.encode() and password == self.password.encode()

    async def handle_DATA(self, server, session, envelope):
        assert session.authenticated
        self.delivered.append(envelope)
        return "250 OK"


async def exercise():
    mailbox = Mailbox()
    with tempfile.TemporaryDirectory() as tmp:
        cert, key = Path(tmp, "certificate"), Path(tmp, "key")
        subprocess.run(["openssl", "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "1",
                        "-subj", "/CN=localhost", "-addext", f"subjectAltName=IP:{HOST}",
                        "-addext", "basicConstraints=critical,CA:FALSE", "-keyout", key, "-out", cert],
                       check=True, stderr=subprocess.DEVNULL)
        tls = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        tls.load_cert_chain(cert, key)
        server = Controller(mailbox, hostname=HOST, port=port(), ssl_context=tls,
                            # The socket is already encrypted. This flag only gates STARTTLS.
                            auth_required=True, auth_require_tls=False, auth_callback=mailbox.authenticate)
        provider = Providers()
        sender, recipient = "ops@example.org", "monitor@example.org"
        provider.email_policy["smtp"] = dict(host=HOST, port=server.port, ca_certificate=cert.read_text(),
            username=mailbox.login, password=mailbox.password, **{"from": sender}, recipient=recipient)
        server.start()
        try:
            with instance(provider) as (origin, users, _, _):
                async with aiohttp.ClientSession() as client:
                    admin = Console(client, origin)
                    await admin.login(users[0])
                    path = "admin/mail/probe"
                    await admin.api(path, dict(deliver=False), status=204)
                    assert not mailbox.delivered
                    await admin.api(path, dict(deliver=True), status=204)
                    message, = mailbox.delivered
                    assert message.mail_from == sender and message.rcpt_tos == [recipient]
                    assert message_from_bytes(message.content)["Subject"] == "NextAPI mail delivery check"
                    mailbox.password = random()
                    await admin.api(path, dict(deliver=True), status=502)
                    assert len(mailbox.delivered) == 1
        finally:
            server.stop()


if __name__ == "__main__":
    asyncio.run(exercise())
    print("SMTP TLS, connection, delivery and authentication refusal passed")
