"""Registration policy, lifecycle and authenticator checks against an isolated installation."""
import asyncio
import base64
import hmac
import struct
import time
import hashlib
import aiohttp
from integrations import Providers,instance,random
from verify import Console


class Site(Providers):
    admin_only=False
    def config(self,origin):
        cfg=super().config(origin)
        cfg["publication"]=dict(admin_only=self.admin_only,login_terms="Published agreement",contact="Help desk",
            icon=origin.replace("http:","https:")+"/icon.png",documents=[
              dict(title="Public",body="Welcome",published=True),dict(title="Draft",body="private",published=False)])
        return cfg


async def exercise(mock):
    with instance(mock) as (origin,users,db,_):
        async with aiohttp.ClientSession(cookie_jar=aiohttp.DummyCookieJar()) as client:
            admin,member=Console(client,origin),Console(client,origin)
            public=await admin.api("public/content")
            assert "private" not in str(public)
            terms=hashlib.sha256(public["login_terms"].encode()).hexdigest()
            assert terms==public["login_revision"]
            await admin.api("sessions",users[0],status=400)
            await admin.api("sessions", dict(users[0], terms_revision=hashlib.sha256(b"old").hexdigest()), status=400)
            await admin.login(dict(users[0],terms_revision=terms))
            if mock.admin_only:
                assert not public["documents"] and not public["prices"]
                await member.api("sessions",dict(users[1],terms_revision=terms),status=403)
                assert not (await member.api("public/site"))["registration_open"]
                return
            assert public["icon"] and public["contact"] and public["documents"][0]["title"]=="Public"
            account=dict(name=random()[:14],password=random())
            ref=await admin.api("admin/users",account,status=201)
            path="admin/users/"+ref["id"]
            assert await admin.api(path+"/identities")==[]
            await admin.api(path,"Updated",method="PATCH",rev="1",status=204)
            group=(await admin.api("admin/groups",dict(name="group",platform="openai",models=["public"],
                   member_ids=[ref["id"]],mixed=False),status=201))["id"]
            data=dict(account,terms_revision=terms)
            await member.login(data)
            assert (await member.api("me"))["display_name"]=="Updated"
            grant=await member.key(group)
            batch=dict(members=[dict(ref,revision="2")],groups=[],capacity=7,rpm=10)
            await member.api("admin/users/batch",batch,method="PUT",status=403)
            await admin.api("admin/users/batch",dict(batch,groups=["9999999"]),method="PUT",status=422)
            await admin.api("admin/users/batch",batch,method="PUT",status=204)
            await admin.api("admin/users/batch",batch,method="PUT",status=412)
            await member.login(data)
            for route in ("me","me/overview"):
                assert not (await member.api(route))["groups"]
            await member.api("capabilities?group_id="+group,status=403)
            async with client.get(origin+"/v1/usage",headers={"x-api-key":grant["delivery"]}) as r:
                assert r.status==401
            assert db.execute("SELECT ceiling,rpm FROM capacity WHERE kind='user' AND resource_id=%s",(ref["id"],)).fetchone()==(7,10)
            assert db.execute("SELECT count(*) FROM login_consents WHERE user_id=%s",(ref["id"],)).fetchone()==(1,)
            avatar="https://example.org/profile.png"
            await member.api("me",dict(display_name="Member",avatar=avatar),method="PATCH",status=204)
            assert (await member.api("me"))["avatar"]==avatar
            factor="me/authenticator"
            enrollment=await member.api(factor,dict(action="enroll",password=account["password"]))
            seed=base64.b32decode(enrollment["setup"]+"="*(-len(enrollment["setup"])%8))

            def otp():
                mac=hmac.digest(seed,struct.pack(">Q",int(time.time())//30),"sha1")
                i=mac[-1]&15
                return str((int.from_bytes(mac[i:i+4],"big")&0x7fffffff)%1000000).zfill(6)
            if time.time()%30>27:
                await asyncio.sleep(30-time.time()%30+0.1)
            code=otp()
            assert (await member.api(factor,dict(action="enable",code=code)))["enabled"]
            await member.api("me",status=401)
            challenge=await member.api("sessions",data,status=201)
            assert challenge["step"]=="challenge" and not challenge.get("user")
            verify=dict(flow_id=challenge["flow_id"],code=code)
            await member.api("sessions/verify",verify,status=401)
            db.execute("UPDATE login_factors SET expires_at=now() WHERE user_id=%s", (ref["id"],))
            fresh = await member.api("sessions", data, status=201)
            await asyncio.sleep(30-time.time()%30+0.1)
            verify["code"]=otp()
            await member.api("sessions/verify",verify,status=401)
            verify["flow_id"] = fresh["flow_id"]
            await member.api("sessions/verify",verify,status=201)
            await member.api("sessions/verify",verify,status=401)
            await member.api("me/password",dict(current_password=data["password"],new_password=random()),status=401)
            await asyncio.sleep(30-time.time()%30+0.1)
            assert not (await member.api(factor,dict(action="disable",code=otp())))["enabled"]
            await member.login(data)
            await admin.api(path,method="DELETE",rev="3",status=204)
            await member.api("me",status=401)
            await member.api("sessions",data,status=401)
            await admin.api(path+"/status",dict(enabled=True),method="PUT",rev="4",status=412)


async def main():
    site=Site()
    await exercise(site)
    site.admin_only=True
    await exercise(site)
    print("Public content, legal consent, admin mode, membership removal, avatar and TOTP passed")


if __name__=="__main__":
    asyncio.run(main())
