"""Local processor facts, independent confirmation, and scoped administration."""
import asyncio
import secrets
from decimal import Decimal

import aiohttp

from cluster import base, cluster
from verify import Console


async def exercise():
    with cluster() as (nodes, users, db, _):
        async with aiohttp.ClientSession(cookie_jar=aiohttp.DummyCookieJar()) as client:
            admin, buyer, clerk = [Console(client, base(nodes[i % 2])) for i in range(3)]
            await admin.login(users[0])
            owner = await buyer.login(users[1])
            subject = await clerk.login(users[2])
            path = f"admin/users/{subject}/permissions"
            revision = (await clerk.api("me"))["authority_revision"]
            await buyer.api(path, {"actions":["read_orders"]}, method="PUT", rev=revision, status=403)
            await admin.api(path, {"actions":["delegate"]}, method="PUT", rev=revision, status=400)
            scope = [str(i) for i, in db.execute(
                "select id from simulated_instances where method in ('alipay','stripe') order by id")]
            for invalid in [dict(actions=["read_orders"]), dict(actions=["approve_refund"], order_instance_ids=scope),
                            dict(actions=["read_settings"], order_instance_ids=scope),
                            dict(actions=["read_settings"]),
                            dict(actions=["settings"], setting_sections=["site"]),
                            dict(actions=["read_settings"], setting_sections=["other"])]:
                await admin.api(path, invalid, method="PUT", rev=revision, status=400)
            rights = dict(actions=["read_orders","read_settings"], order_instance_ids=scope, setting_sections=["site"])
            grant = await admin.api(path, rights,method="PUT",rev=revision)
            await clerk.api("admin/orders",status=401)
            await clerk.login(users[2])
            assert (await clerk.api("me"))["setting_sections"] == ["site"]
            await clerk.api("admin/settings/site")
            await clerk.api("admin/settings/gateway", status=403)
            await clerk.api("admin/reconciliation",status=403)
            await clerk.api("admin/settings/site",dict(fields=[]),method="PATCH",rev="1",status=403)
            await clerk.api(path,{"actions":[]},method="PUT",rev=grant["revision"],status=403)

            # Grant only the extra write action, then simulate revocation
            # between HTTP extraction and acquisition of the authority lock.
            rights["actions"].append("settings")
            grant = await admin.api(path,rights,
                                    method="PUT",rev=grant["revision"])
            await clerk.login(users[2])
            edit=dict(fields=[dict(name="title",change=dict(mode="set",value="Delegated"))])
            db.execute("""create function revoke_during_write() returns trigger language plpgsql as $$
                begin update users set scopes='{}',revision=revision+1 where id=new.principal_id; return new; end $$;
                create trigger revoke_scope before insert on operations
                for each row execute function revoke_during_write()""")
            await clerk.api("admin/settings/site",edit,method="PATCH",rev="1",status=412)
            db.execute("drop trigger revoke_scope on operations")
            assert not db.execute("select 1 from setting_changes").fetchone()
            close = dict(fields=[dict(name="orders_open",change=dict(mode="set",value=False))])
            await clerk.api("admin/settings/billing",close,method="PATCH",rev="1",status=403)
            setting_op = secrets.token_hex()
            await clerk.api("admin/settings/site",edit,method="PATCH",rev="1",operation=setting_op)
            assert (await buyer.api("public/site"))["title"]=="Delegated"

            async def notify(payload,status=204):
                async with client.post(base(nodes[0])+"/payments/simulated/notify",json=payload) as res:
                    assert res.status == status,(status,res.status)

            methods = ["easypay","alipay","wxpay_native","wxpay_jsapi","stripe","airwallex"]
            numbers = {}
            for index, method in enumerate(methods):
                order = await buyer.api("orders",dict(product_id="balance", product_revision="1", method=method),status=201)
                number = order["id"]
                numbers[method] = number
                url = f"orders/{number}"
                assert (await buyer.api(url+"/confirm",{}))["status"]=="pending"
                assert not db.execute("select 1 from simulated_captures where order_id=%s",(number,)).fetchone()
                await clerk.api(url+"/notice",{},status=404)
                if index==0:
                    assert (await buyer.api(url+"/cancel",{}))["status"]=="cancelled"
                if index==1:
                    db.execute("update orders set expires_at=now()-interval '1 hour' where id=%s",(number,))
                    assert (await buyer.api(url))["status"]=="expired"
                notice = await buyer.api(url+"/notice",{})
                assert notice == await buyer.api(url+"/notice",{})
                for field in ["minor_units","instance_id","transaction_id"]:
                    await notify(dict(notice,**{field:str(int(notice[field])+1)}),403)
                await notify(dict(notice,currency="EUR"),403)
                if index==2:
                    # Simulate a failed ledger write after the external fact
                    # has committed. The notification must not be acknowledged.
                    db.execute("alter table entries add constraint interrupt_posting check(false) not valid")
                    await notify(notice,400)
                    db.execute("alter table entries drop constraint interrupt_posting")
                    assert not db.execute("select 1 from receipts where order_id=%s",(number,)).fetchone()
                    assert (await buyer.api(url))["status"]=="pending"
                await asyncio.gather(notify(notice),buyer.api(url+"/confirm",{}),notify(notice))
                confirmed = await buyer.api(url)
                assert confirmed["status"]==("late" if index<2 else "paid")
                assert confirmed["fulfillment"]=="granted"
                assert Decimal((await buyer.api("wallet"))["booked"])==(index+1)*100
            assert len((await admin.api("admin/orders"))["items"]) == len(methods)
            assert (await clerk.api("me"))["order_instance_ids"] == scope
            page = await clerk.api("admin/orders?limit=1")
            assert [r["id"] for r in page["items"]] == [numbers["stripe"]]
            assert [r["id"] for r in (await clerk.api("admin/orders"))["items"]] == [numbers["stripe"],numbers["alipay"]]

            async def request(method):
                order = numbers[method]
                row = await buyer.api(f"orders/{order}/refund-requests",
                    dict(amount=dict(minor_units="25",currency="USD",scale=2),reason="return"),status=201)
                return dict(order_id=order, request_id=row["id"], reason="verified")

            inside, outside = await request("stripe"), await request("airwallex")
            queue = "admin/orders/"+inside["order_id"]+"/refunds"
            await clerk.api(queue, status=403)
            await clerk.api("admin/refunds",inside,status=403)
            rights["setting_sections"] = ["billing"]
            rights["actions"].append("approve_refund")
            grant = await admin.api(path,rights,method="PUT",rev=grant["revision"])
            await clerk.login(users[2])
            await clerk.api("admin/settings/site",edit,method="PATCH",rev="1",operation=setting_op,status=403)
            assert (await clerk.api("admin/settings/billing"))["revision"] == "1"
            assert db.execute("select section,revision from setting_changes").fetchall() == [("site",2)]
            pending, = await clerk.api(queue)
            assert pending["id"] == inside["request_id"] and pending["amount"]["minor_units"] == "25"
            assert await clerk.api("admin/orders/"+outside["order_id"]+"/refunds") == []
            await clerk.api("admin/refunds",outside,status=404)
            assert db.execute("select count(*) from refunds where action_id is not null").fetchone()==(0,)
            assert db.execute("select sum(held) from wallets").fetchone()==(0,)
            op = secrets.token_hex()
            await clerk.api("admin/refunds",inside,operation=op,status=202)
            assert await clerk.api(queue) == []
            rights["order_instance_ids"] = scope[:1]
            grant = await admin.api(path,rights,method="PUT",rev=grant["revision"])
            await clerk.api("admin/orders",status=401)
            await clerk.login(users[2])
            await clerk.api("admin/refunds",inside,operation=op,status=404)
            assert db.execute("select count(*) from refunds where action_id is not null").fetchone()==(1,)
            await admin.api(path,{"actions":[]},method="PUT",rev=grant["revision"])
            await clerk.api("admin/orders",status=401)
            await clerk.login(users[2])
            await clerk.api("admin/orders",status=403)
            assert db.execute("select count(*) from authority_changes").fetchone()==(5,)
            assert db.execute("""select count(distinct r.instance_id),count(*),sum(e.change)
                from simulated_captures c join receipts r using(order_id,instance_id,transaction_id,minor_units)
                join fulfillments f using(order_id) join entries e using(settlement_id)
                where e.owner_id=%s""",(owner,)).fetchone()==(len(methods),len(methods),600)
            print("Scoped order reads, refund replay after revocation, six checkout modes, late payment and duplicate confirmation passed")


if __name__=="__main__":
    asyncio.run(exercise())
