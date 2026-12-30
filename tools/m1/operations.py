"""Scoped projections, immutable selection and cross-replica settings."""
import asyncio
import secrets
from decimal import Decimal
import aiohttp
from cluster import cluster
from verify import setup, chat


async def delegated_batch(db, admin, clerk, login, accounts, group):
    subject = await clerk.api("me")
    path = "admin/users/"+subject["id"]+"/permissions"
    rev = subject["authority_revision"]
    await admin.api(path, dict(actions=["batch"]), method="PUT", rev=rev, status=400)
    grant = dict(actions=["batch"], batch_group_ids=[group])
    scope = await admin.api(path, grant, method="PUT", rev=rev)
    await clerk.login(login)
    assert (await clerk.api("me"))["batch_group_ids"] == [group]
    selection = dict(kind="explicit", items=[dict(id=a["id"], revision="2") for a in accounts])
    change = dict(capacity=3)
    preview = "admin/accounts/batch-preview"
    apply = "admin/accounts/batches"
    body = dict(selection=selection, changes=change)
    snap = await clerk.api(preview, body)
    cmd = dict(snapshot=snap["snapshot"], revision=snap["revision"], changes=change)

    # Isolate the resource check from revision checks. Only one member
    # of this batch gains a second association after the preview.
    extra, = db.execute("insert into groups(name) values('shared') returning id").fetchone()
    db.execute("insert into channels values(%s,'simulated')", (extra,))
    db.execute("insert into account_groups values(%s,%s)", (accounts[1]["id"], extra))
    await clerk.api(apply, cmd, status=412)
    await clerk.api(preview, body, status=412)
    assert db.execute("select count(*) from accounts where revision=2").fetchone() == (2,)
    assert db.execute("select count(*) from account_batches where actor=%s and applied_by is null",
                      (subject["id"],)).fetchone() == (1,)
    grant["batch_group_ids"].append(str(extra))
    await admin.api(path, grant, method="PUT", rev=scope["revision"])
    await clerk.api(apply, cmd, status=401)
    await clerk.login(login)
    await clerk.api(apply, cmd, status=412)
    snap = await clerk.api(preview, body)
    result = await clerk.api(apply, dict(snapshot=snap["snapshot"],revision=snap["revision"],changes=change))
    assert len(result) == 2 and all(row["revision"] == "3" for row in result)
    assert db.execute("select count(*) from batch_groups where subject=%s", (subject["id"],)).fetchone() == (3,)


async def exercise():
    with cluster() as (nodes, users, db, _):
        async with aiohttp.ClientSession(cookie_jar=aiohttp.DummyCookieJar()) as client:
            admin, member, clerk, grant, accounts = await setup(client,nodes,users)
            for path in ["settings/site","orders"]:
                await member.api("admin/"+path,status=403)
            async def patch(section, name, value, rev="1",status=200,operation=None):
                body=dict(fields=[dict(name=name,change=dict(mode="set",value=value))])
                return await admin.api("admin/settings/"+section,body,method="PATCH",rev=rev,status=status,operation=operation)
            # Change the role after HTTP authentication, inside the write transaction.
            db.execute("""create function withdraw_role() returns trigger language plpgsql as $$
                begin update users set admin=false where id=new.principal_id; return new; end $$;
                create trigger simulate_revocation before insert on operations for each row execute function withdraw_role()""")
            await patch("site","title","blocked",status=412)
            db.execute("drop trigger simulate_revocation on operations")
            intent=secrets.token_hex()
            for _ in range(2):
                await patch("site","title","Lab",operation=intent)
            await patch("site","title","Lab",rev="2",status=409,operation=intent)
            assert db.execute("""select c.previous_title,c.title,c.revision from setting_changes c
                join audit a on a.subject=c.id and a.action='settings' where section='site'""").fetchall()==[("NextAPI","Lab",2)]
            await patch("site","title","Old",status=412)
            assert (await member.api("public/site"))["title"]=="Lab"
            await patch("billing","orders_open",False)
            await member.api("orders",dict(product_id="balance",product_revision="1",method="simulated"),status=422)
            await patch("gateway","admission_open",False)
            async with chat(client,member.origin,grant) as res:
                # active_grant filters a closed gateway before planning.
                assert res.status==401
            assert db.execute("select count(*) from calls").fetchone()==(0,)
            assert db.execute("select count(*) from holds").fetchone()==(0,)
            assert Decimal((await member.api("wallet"))["held"])==0
            orders = (await admin.api("admin/orders?status=paid"))["items"]
            path="admin/orders/"+orders[0]["id"]+"/fulfill"
            db.execute("delete from fulfillments")
            for _ in range(2):
                await admin.api(path,{},status=202)
            assert Decimal((await member.api("wallet"))["booked"])==100
            assert db.execute("select count(*) from fulfillments").fetchone()==(1,)
            selection=dict(kind="explicit",items=[dict(id=a["id"],revision=a["revision"]) for a in accounts])
            change=dict(capacity=2)
            snap=await admin.api("admin/accounts/batch-preview",dict(selection=selection,changes=change))
            cmd=dict(snapshot=snap["snapshot"],revision=snap["revision"],changes=change)
            await admin.api("admin/accounts/batches",dict(cmd,changes=dict(capacity=3)),status=412)
            stale=await admin.api("admin/accounts/batch-preview",dict(selection=selection,changes=change))
            intent=secrets.token_hex()
            results=await admin.api("admin/accounts/batches",cmd,operation=intent)
            assert await admin.api("admin/accounts/batches",cmd,operation=intent)==results
            await admin.api("admin/accounts/batches",dict(cmd,snapshot=stale["snapshot"]),status=412)
            assert len(results)==2 and all(r["revision"]=="2" for r in results)
            await admin.api("admin/accounts/batch-preview",dict(selection=selection,changes=change),status=412)
            assert db.execute("select count(*) from capacity where kind='account' and ceiling=2").fetchone()==(2,)
            await delegated_batch(db, admin, clerk, users[2], accounts, grant["identity"]["group_ids"][0])
            print("settings, order repair, delegated shared accounts and batch revision passed")


if __name__=="__main__":
    asyncio.run(exercise())
