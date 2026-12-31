"""Race a replay, observe terminal notification, retrieve without a balance check."""
import asyncio
from contextlib import aclosing
from decimal import Decimal
import secrets
import aiohttp
import psycopg
from cluster import base, cluster
from lab import HOST
from verify import setup


async def exercise():
    with cluster() as (nodes, users, db, _):
        async with aiohttp.ClientSession(cookie_jar=aiohttp.DummyCookieJar()) as client:
            admin, member, visitor, grant, _ = await setup(client, nodes, users)
            group = grant["identity"]["group_ids"][0]
            other = await member.key(group)
            db.execute("insert into memberships(user_id,group_id) values(%s,%s)",
                       ((await visitor.api("me"))["id"], group))
            foreign = await visitor.key(group)
            req = dict(model="local",prompt="color swatch")
            path = "/v1/images/generations/async"
            intent = secrets.token_hex()

            async def image(url, method="GET", body=None, code=200, key=grant, node=0):
                headers = {"x-api-key": key["delivery"], "Idempotency-Key": intent}
                async with client.request(method, base(nodes[node])+url, json=body, headers=headers) as response:
                    assert response.status == code, (url,response.status,code)
                    if response.status<300:
                        if url.endswith("/content"):
                            return await response.read()
                        return await response.json()

            await image(path,"POST",req,422)
            price=dict(group_id=group, model="local",model_basis="requested",source="explicit",
                dimension="images",unit="image",denominator="1",price=dict(currency="USD",amount="8"),
                multipliers=[],units_from="0",timezone="UTC",to="2100-01-01T00:00:00Z")
            price["from"]="2020-01-01T00:00:00Z"
            await admin.api("admin/prices",dict(price,unit="token"),status=422)
            await admin.api("admin/prices",price,status=201)
            meter = [dict(dimension="images", unit="image", value="1")]
            check = dict(group_id=group, model="local", operation="images",
                         transport="json", required_features=[])
            preview = await admin.api("admin/prices/preview", dict(check, meter=meter))
            assert Decimal(preview["price"]["amount"]) == 8
            await admin.api("admin/prices/preview", dict(check, meter=[dict(meter[0], unit="token")]), status=422)
            # Fail after staging admission. The same command must still be fresh on retry.
            db.execute("ALTER TABLE image_jobs ADD CONSTRAINT reject_job CHECK(false)")
            await image(path, "POST", req, 400)
            assert db.execute("""SELECT (SELECT count(*) FROM calls), (SELECT count(*) FROM quotes),
                (SELECT count(*) FROM holds), (SELECT count(*) FROM slot), (SELECT count(*) FROM rpm_buckets),
                (SELECT sum(held) FROM wallets)""").fetchone() == (0, 0, 0, 0, 0, 0)
            db.execute("ALTER TABLE image_jobs DROP CONSTRAINT reject_job")
            db.execute("""create function image_event() returns trigger language plpgsql as $$
                begin perform pg_notify('image_event',new.state); return new; end $$;
                create trigger image_watch after update of state on image_jobs for each row execute function image_event()""")
            async with await psycopg.AsyncConnection.connect(host=HOST,port=db.info.port,
                    user="postgres",autocommit=True) as observer:
                await observer.execute("listen image_event")
                a,b=await asyncio.gather(*(image(path,"POST",req,202,node=i) for i in range(2)))
                assert a==b
                url="/v1/images/tasks/"+a["id"]
                await image(path,"POST",dict(req,prompt="other"),409)
                await image(url, key=other,code=404)
                await image(url+"/cancel","POST",key=foreign,code=404)
                await image(url+"/content",code=404)
                assert not db.execute("select 1 from slot").fetchone()
                async with aclosing(observer.notifies()) as events:
                    assert (await asyncio.wait_for(anext(events),7)).payload=="completed"
                assert (await image(url))["status"]=="completed"
                assert Decimal((await member.api("wallet"))["available"])==92
                assert (await member.api("calls/"+a["id"]))["units"] == meter
                assert db.execute("""SELECT p.dimension,c.dimension,o.dimension,o.units FROM calls c
                    JOIN quotes q USING(id) JOIN prices p ON p.id=q.price_id JOIN attempts a ON a.call_id=c.id
                    JOIN observations o ON o.attempt_id=a.id WHERE c.id=%s""", (a["id"],)).fetchall() == [
                        ("images","images","images",1)]
                for key in (other, foreign):
                    await image(url+"/content",key=key,code=404)
                    await image(url,"DELETE",key=key,code=404)
                # Even a consistent change to both sides of the current
                # route must not move an existing purchase to a new platform.
                for platform in ("compatible", "simulated"):
                    with db.transaction():
                        db.execute("update accounts set platform=%s", (platform,))
                        db.execute("update channels set platform=%s", (platform,))
                    if platform == "compatible":
                        await image(url+"/content", code=404)
                        await image(url, "DELETE", code=404)
                        await image(path, "POST", req, 404, node=1)
                original, = db.execute("select account_id from image_jobs").fetchone()
                db.execute("update image_jobs set account_id=(select id from accounts where id<>%s)", (original,))
                await image(url, code=404)
                db.execute("update image_jobs set account_id=%s", (original,))
                assert await image(path, "POST", req, 202, node=1) == a
                intent=secrets.token_hex()
                pending=await image(path,"POST",req,202)
                cancel="/v1/images/tasks/"+pending["id"]+"/cancel"
                assert (await image(cancel,"POST"))["status"]=="cancelled"
                assert (await image(cancel,"POST"))["status"]=="cancelled"
                # The producer and cleanup worker share the billing root.
                # A shortened retention horizon must erase only the bytes.
                intent=secrets.token_hex()
                expiring=await image(path,"POST",req,202)
                async with aclosing(observer.notifies()) as events:
                    async with asyncio.timeout(7):
                        while (await anext(events)).payload!="completed":
                            pass
                    db.execute("""update image_jobs set expires_at=now()-interval '2 seconds',
                        retain_until=now()-interval '1 second' where call_id=%s""",(expiring["id"],))
                    assert (await asyncio.wait_for(anext(events),5)).payload=="deleted"
                assert db.execute("select state,output from image_jobs where call_id=%s",
                                  (expiring["id"],)).fetchone()==("deleted",None)
                await image("/v1/images/tasks/"+expiring["id"]+"/content",code=404)
                owner=(await member.api("me"))["id"]
                await admin.api("admin/adjustments",dict(owner_id=owner,reason="empty",
                    change=dict(amount="-84",currency="USD")),status=201)
                db.execute("update accounts set enabled=false")
                content=await asyncio.gather(*(image(url+"/content",node=i) for i in range(2)))
                assert content[0]==content[1] and content[0].startswith(b"<svg")
                await image(url,"DELETE")
                await image(url+"/content",code=404)
                assert db.execute("select count(*) from settlements where business_kind='call'").fetchone()==(2,)
                assert Decimal((await member.api("wallet"))["held"])==0
                print("image replay, owner, platform and producing account, cancellation, retrieval and expiry passed")


if __name__=="__main__":
    asyncio.run(exercise())
