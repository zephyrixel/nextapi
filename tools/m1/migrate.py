"""Two disposable clusters. Migrate the entire synthetic partition, both ways."""
from collections import Counter, defaultdict
from contextlib import ExitStack
from decimal import Decimal
import json
import secrets
import subprocess
from tempfile import TemporaryDirectory

import psycopg

from lab import HOST, ROOT, port, postgres, replicas, redis_server
import legacy
from quota_cut import checked_quotas, flush_quotas, quota_cut, rebuild_quotas


SIZE = 128
# No secrets, authentication material, payment payloads or private URLs.
# Only identifiers and the following explicitly allowed columns cross the cut.
PROJECTIONS = [
    ("subjects", "members", "id,role,status,concurrency,rpm_limit from users where id>100"),
    ("subjects", "grants", "id,user_id,group_id,status,expires_at from api_keys where user_id>100"),
    ("subjects", "membership", """user_id||'/'||group_id id,user_id,group_id
        from user_allowed_groups where user_id>100"""),
    ("resources", "channels", "id,status from channels where name='Laboratory'"),
    ("resources", "routes", """id,channel_id,group_id from channel_groups
        where channel_id in (select id from channels where name='Laboratory')"""),
    ("resources", "prices", """id,channel_id,platform,models,input_price,output_price from channel_model_pricing
        where channel_id in (select id from channels where name='Laboratory')"""),
    ("resources", "groups", "id,platform,rpm_limit from groups where id in (select group_id from api_keys where user_id>100)"),
    ("resources", "accounts", "id,platform,concurrency,status,schedulable from accounts where name in ('even0','even1','hot0')"),
    ("resources", "links", """account_id||'/'||group_id id,account_id,group_id from account_groups
        where group_id in (select group_id from api_keys where user_id>100)"""),
    ("balances", "wallets", "id,balance,frozen_balance from users where id>100"),
    ("balances", "usage", """id,user_id,api_key_id,account_id,request_id,model,input_tokens,output_tokens,
        actual_cost,created_at from usage_logs where user_id>100"""),
    ("balances", "billing", """id,usage_log_id,user_id,api_key_id,billing_type,applied,delta_usd,created_at
        from billing_usage_entries where user_id>100"""),
    ("balances", "active", """api_key_id||'/'||request_id id,request_id,api_key_id,request_fingerprint,created_at from usage_billing_dedup
        where api_key_id in (select id from api_keys where user_id>100)"""),
    ("balances", "archive", """api_key_id||'/'||request_id id,request_id,api_key_id,request_fingerprint,created_at,archived_at
        from usage_billing_dedup_archive where api_key_id in (select id from api_keys where user_id>100)"""),
    ("limits", "quotas", """id,user_id,quota,quota_used,rate_limit_5h,rate_limit_1d,rate_limit_7d,
        usage_5h,usage_1d,usage_7d,window_5h_start,window_1d_start,window_7d_start
        from api_keys where user_id>100"""),
    ("limits", "periods", """id,user_id,group_id,starts_at,expires_at,status,daily_window_start,
        weekly_window_start,monthly_window_start,daily_usage_usd,weekly_usage_usd,monthly_usage_usd
        from user_subscriptions where user_id>100"""),
    ("limits", "platform", """id,user_id,platform,daily_limit_usd,weekly_limit_usd,monthly_limit_usd,
        daily_usage_usd,weekly_usage_usd,monthly_usage_usd,daily_window_start,weekly_window_start,
        monthly_window_start from user_platform_quotas where user_id>100 and deleted_at is null"""),
    ("orders", "payments", """id,user_id,amount,pay_amount,fee_rate,provider_instance_id,status,
        refund_amount,expires_at,paid_at,completed_at from payment_orders where user_id>100"""),
    ("orders", "audit", """id,order_id,action,created_at from payment_audit_logs
        where order_id in (select id::text from payment_orders where user_id>100)"""),
    ("orders", "referrers", """user_id id,inviter_id,aff_count,aff_quota,aff_frozen_quota,aff_history_quota
        from user_affiliates where user_id>100"""),
    ("orders", "rebates", """id,user_id,source_order_id,source_user_id,action,amount,frozen_until
        from user_affiliate_ledger where user_id>100"""),
    ("jobs", "events", """id,job_id,event_type,created_at from batch_image_events
        where job_id in (select batch_id from batch_image_jobs where user_id>100)"""),
    ("jobs", "batches", """id,batch_id,user_id,api_key_id,account_id,provider,model,status,item_count,
        hold_id,hold_amount,actual_cost,currency,output_expires_at,pricing_snapshot_version,hold_unit_price from batch_image_jobs where user_id>100"""),
    ("jobs", "items", """id,job_id,custom_id,status,billed_amount from batch_image_items
        where job_id in (select batch_id from batch_image_jobs where user_id>100)"""),
    ("operations", "settings", "id,key,value from settings where key='migration_lab_title'"),
]
EXPECTED = dict(subjects=5*SIZE, resources=17, balances=4*SIZE, limits=4*SIZE,
                orders=4*SIZE, jobs=3*SIZE, operations=1)


def seed(db):
    legacy.dataset(db, SIZE, port())
    db.execute("""
        create temporary table calls_fixture as
            select k.user_id u,k.id k,k.group_id g,a.account_id a,'usage/'||(k.user_id%4) r
            from api_keys k join account_groups a on a.group_id=k.group_id
            where k.user_id>100 and k.name='even';
        insert into user_allowed_groups(user_id,group_id)
            select user_id,group_id from api_keys where user_id>100;
        insert into channels(name) values('Laboratory');
        insert into channel_groups(channel_id,group_id)
            select distinct c.id,k.group_id from api_keys k cross join channels c
            where c.name='Laboratory' and k.user_id>100;
        insert into channel_model_pricing(channel_id,platform,models,input_price,output_price)
            select id,'openai',jsonb_build_array('local'),0.035,0.05 from channels where name='Laboratory';
        insert into usage_logs(user_id,api_key_id,account_id,request_id,model,input_tokens,output_tokens,actual_cost)
            select u,k,a,r,'local',10,8,0.75 from calls_fixture;
        insert into billing_usage_entries(usage_log_id,user_id,api_key_id,billing_type,applied,delta_usd)
            select id,user_id,api_key_id,0,true,actual_cost from usage_logs where user_id>100;
        insert into usage_billing_dedup(request_id,api_key_id,request_fingerprint)
            select r,k,'meter/'||u from calls_fixture where u%2=0;
        insert into usage_billing_dedup_archive(request_id,api_key_id,request_fingerprint,created_at)
            select r,k,'meter/'||u,now() from calls_fixture where u%2=1;
        update users set balance=balance-0.75 where id>100;
        update api_keys set quota_used=0.75,usage_5h=0.75,window_5h_start=now()
            where id in (select k from calls_fixture);
        insert into user_subscriptions(user_id,group_id,starts_at,expires_at,daily_window_start)
            select u,g,now(),now()+interval '1 week',now() from calls_fixture;
        insert into user_platform_quotas(user_id,platform,daily_limit_usd,daily_usage_usd,daily_window_start)
            select u,'openai',100,case when u%2=0 then 0.40 else 0.90 end,now() from calls_fixture;
        insert into payment_orders(user_id,amount,pay_amount,expires_at,paid_at,completed_at,
            status,out_trade_no,recharge_code,provider_instance_id)
            select u,100,100,now()+interval '1 day',now(),now(),'COMPLETED','order/'||u,'credit/'||u,'1'
            from calls_fixture;
        update payment_orders set refund_amount=10,refund_at=now(),status='PARTIALLY_REFUNDED'
            where user_id>100 and user_id%2=0;
        insert into payment_audit_logs(order_id,action)
            select id::text,'completed' from payment_orders where user_id>100
            union all select id::text,'partial_refund' from payment_orders where user_id>100 and refund_amount>0;
        update users set balance=balance-10 where id>100 and id%2=0;
        insert into user_affiliates(user_id,aff_code,inviter_id,aff_count,aff_frozen_quota,aff_history_quota)
            select u,u::text,case when u%2=0 then u-1 end,u%2,u%2,u%2 from calls_fixture;
        insert into user_affiliate_ledger(user_id,action,amount,source_user_id,source_order_id,frozen_until)
            select user_id-1,'rebate',1,user_id,id,now()+interval '1 day'
            from payment_orders where user_id>100 and user_id%2=0;
        insert into batch_image_jobs(batch_id,user_id,api_key_id,account_id,provider,model,item_count,
            status,actual_cost,output_expires_at)
            select 'batch/'||u,u,k,a,'local','image',1,'completed',0,now()+interval '1 day' from calls_fixture;
        insert into batch_image_items(job_id,custom_id,status,billed_amount)
            select batch_id,'item/'||id,'completed',0 from batch_image_jobs where user_id>100;
        update batch_image_jobs set status='running',hold_id=batch_id,hold_amount=30,hold_unit_price=30
            where user_id>100 and user_id%2=1;
        update batch_image_items set status='pending' where job_id in
            (select batch_id from batch_image_jobs where user_id>100 and status='running');
        update users set balance=balance-30,frozen_balance=30 where id>100 and id%2=1;
        insert into batch_image_events(job_id,event_type)
            select batch_id,status from batch_image_jobs where user_id>100;
        insert into settings(key,value) values('migration_lab_title','Migration lab');
    """)


def lock_legacy(old):
    # The laboratory database contains only this synthetic partition.
    relations, = old.execute("""select string_agg(format('%I.%I',schemaname,tablename),',' order by tablename)
        from pg_tables where schemaname='public'""").fetchone()
    old.execute("lock table " + relations + " in share row exclusive mode nowait")


def read_rows(db, *, appends=0):
    rows = {}
    for kind, label, projection in PROJECTIONS:
        for source, facts in db.execute(f"select id::text,to_jsonb(t)::text from (select {projection}) t order by id"):
            key = kind, f"{label}/{source}"
            assert key not in rows
            rows[key] = facts
    assert Counter(kind for kind, _ in rows) == Counter(EXPECTED) + Counter(balances=3*appends)
    return rows


def reconcile(rows):
    """Reconstruct each owner's opening position from independent facts."""
    tables = defaultdict(dict)
    for (_, source), text in rows.items():
        name, key = source.split("/", 1)
        item = json.loads(text, parse_float=Decimal)
        assert key == str(item["id"]) and item["id"] not in tables[name]
        tables[name][item["id"]] = item
    members = tables["members"].keys()
    membership = {(r["user_id"], r["group_id"]) for r in tables["membership"].values()}
    assert membership == {(r["user_id"], r["group_id"]) for r in tables["grants"].values()}
    assert all(uid in members and gid in tables["groups"] for uid, gid in membership)
    joins = {(r["group_id"], r["account_id"]) for r in tables["links"].values()}
    for gid, aid in joins:
        assert tables["accounts"][aid]["platform"] == tables["groups"][gid]["platform"]
    prices = {p["channel_id"]: p for p in tables["prices"].values()}
    routes = {r["group_id"]: r["channel_id"] for r in tables["routes"].values()}
    assert routes.keys() == tables["groups"].keys()
    assert set(routes.values()) == prices.keys() == tables["channels"].keys()

    payments = tables["payments"]
    actions = Counter((r["order_id"],r["action"]) for r in tables["audit"].values())
    received = Counter()
    for order, row in payments.items():
        refund = row["refund_amount"]
        assert row["paid_at"] and row["completed_at"] and row["provider_instance_id"]
        assert row["amount"] == row["pay_amount"] and 0 <= refund < row["amount"]
        assert actions.pop((str(order), "completed")) == 1
        if refund:
            assert row["status"] == "PARTIALLY_REFUNDED"
            assert actions.pop((str(order), "partial_refund")) == 1
        else:
            assert row["status"] == "COMPLETED"
        received[row["user_id"]] += row["amount"] - refund
    assert not actions
    frozen = Counter()
    for row in tables["rebates"].values():
        source = row["source_user_id"]
        assert payments[row["source_order_id"]]["user_id"] == source
        assert tables["referrers"][source]["inviter_id"] == row["user_id"]
        assert row["action"] == "rebate" and row["frozen_until"]
        frozen[row["user_id"]] += row["amount"]
    for uid, row in tables["referrers"].items():
        assert row["aff_frozen_quota"] == frozen[uid] == row["aff_history_quota"] - row["aff_quota"]

    charges, quotas = Counter(), Counter()
    dedup = Counter((r["request_id"], r["api_key_id"]) for t in ("active", "archive") for r in tables[t].values())
    billing = {r["usage_log_id"]: r for r in tables["billing"].values()}
    assert len(billing) == len(tables["billing"])
    for usage, row in tables["usage"].items():
        uid, identity = row["user_id"], row["api_key_id"]
        grant = tables["grants"][identity]
        assert grant["user_id"] == uid and (grant["group_id"], row["account_id"]) in joins
        assert row["model"] in prices[routes[grant["group_id"]]]["models"]
        assert dedup.pop((row["request_id"], identity)) == 1
        bill = billing.pop(usage)
        assert (bill["user_id"], bill["api_key_id"], bill["applied"], bill["delta_usd"]) == (
            uid, identity, True, row["actual_cost"])
        charges[uid] += row["actual_cost"]
        quotas[identity] += row["actual_cost"]
    assert not dedup and not billing
    for key, quota in tables["quotas"].items():
        assert quota["user_id"] == tables["grants"][key]["user_id"]
        assert quota["quota_used"] == quotas[key] == quota["usage_5h"]
    for row in tables["platform"].values():
        assert row["daily_usage_usd"] == charges[row["user_id"]] and row["daily_window_start"]
    for row in tables["periods"].values():
        assert (row["user_id"], row["group_id"]) in membership and row["starts_at"] < row["expires_at"]

    items = Counter((r["job_id"],r["status"]) for r in tables["items"].values())
    events = Counter((r["job_id"],r["event_type"]) for r in tables["events"].values())
    holds = Counter()
    for row in tables["batches"].values():
        running = row["status"] == "running"
        assert items.pop((row["batch_id"], "pending" if running else "completed")) == row["item_count"]
        assert events.pop((row["batch_id"],row["status"])) == 1
        grant = tables["grants"][row["api_key_id"]]
        assert grant["user_id"] == row["user_id"] and (grant["group_id"],row["account_id"]) in joins
        if running:
            assert row["hold_id"] and row["hold_amount"] == row["hold_unit_price"] * row["item_count"]
            holds[row["user_id"]] += row["hold_amount"]
    assert not items and not events
    assert set(received) == set(charges) == tables["wallets"].keys() == members
    for uid, wallet in tables["wallets"].items():
        # Legacy balance is available. Opening booked includes frozen jobs once.
        assert wallet["frozen_balance"] == holds[uid]
        assert wallet["balance"] + holds[uid] == received[uid] - charges[uid]


def verify(db, expected):
    actual = {(kind, key): value for kind, key, value in db.execute(
        "select kind,source_id,facts::text from id_map where partition='laboratory'")}
    assert actual == expected, "row-level mapping differs"
    reconcile(actual)
    assert not db.execute("select 1 from migration_exceptions where resolved_at is null").fetchone()
    assert not db.execute("select 1 from entries").fetchone(), "history was charged twice"


def reject(db, statement):
    try:
        with db.transaction():
            db.execute(statement)
    except psycopg.Error as err:
        assert err.sqlstate == "P1003"
        return
    raise AssertionError("accepted an unbalanced cut")


def migrate(db, old):
    # Keep the cache write fence through the commit gap and reverse check.
    with ExitStack() as stack, TemporaryDirectory() as replacement:
        with old.transaction():
            lock_legacy(old)
            cut, receipts = stack.enter_context(quota_cut(old, SIZE))
            flush_quotas(old, receipts, SIZE)
            transfer(db, old, cut, receipts)
        # Read back the committed old rows before opening legacy writes. Any
        # drift in the commit gap must fail the exact comparison under lock.
        with old.transaction():
            lock_legacy(old)
            reverse = read_rows(old)
            verify(db, reverse)
            targets = {(kind,key):(target,rev) for kind,key,target,rev in db.execute(
                "select kind,source_id,target_id,target_revision from id_map")}
            with db.cursor().copy("copy migration_reverse from stdin") as copy:
                for key, facts in reverse.items():
                    copy.write_row((1,4,*key,*targets[key],facts))
            # Even equal aggregate usage must not authorize stale per-user rows.
            with old.transaction(force_rollback=True):
                old.execute("""update user_platform_quotas set daily_usage_usd=daily_usage_usd+
                    case user_id when 101 then 1 else -1 end where user_id in (101,102)""")
                with TemporaryDirectory() as wrong:
                    rebuild_quotas(old, wrong)
                    try:
                        with checked_quotas(wrong, reverse):
                            raise AssertionError("published a mismatched cache")
                    except ValueError as err:
                        assert "replacement quota snapshot" in str(err)
            rebuild_quotas(old, replacement)
            with checked_quotas(replacement, reverse, crash=True):
                assert db.execute(ROLLBACK).fetchone() == (5,)
                # Lose the cache immediately after the durable handback,
                # before any writer has been allowed to use the replacement.

        recover_cache(db, old, replacement)
        return reverse


def charge_after_handback(old, user, amount, request):
    """Commit a real usage, debit, dedup and projections on the isolated old schema."""
    old.execute("""
        with usage as (
            insert into usage_logs(user_id,api_key_id,account_id,request_id,model,input_tokens,output_tokens,actual_cost)
            select k.user_id,k.id,a.account_id,%s,'local',3,2,%s
            from api_keys k join account_groups a on a.group_id=k.group_id
            where k.user_id=%s and k.name='even' returning *
        ), billing as (
            insert into billing_usage_entries(usage_log_id,user_id,api_key_id,billing_type,applied,delta_usd)
            select id,user_id,api_key_id,0,true,actual_cost from usage
        ), dedup as (
            insert into usage_billing_dedup(request_id,api_key_id,request_fingerprint)
            select request_id,api_key_id,'meter/'||id from usage
        ), wallet as (
            update users u set balance=balance-actual_cost from usage l where u.id=l.user_id
        ), quota as (
            update api_keys k set quota_used=quota_used+actual_cost,usage_5h=usage_5h+actual_cost
            from usage l where k.id=l.api_key_id
        )
        update user_platform_quotas q set daily_usage_usd=daily_usage_usd+actual_cost
        from usage l where q.user_id=l.user_id and q.platform='openai' and q.deleted_at is null
    """,(request,Decimal(amount),user))
    assert old.execute("select count(*) from usage_logs where request_id=%s",(request,)).fetchone()==(1,)


def quota_receipts(old, accepted):
    # Only the daily window is active in this fixture. Require complete
    # charge triplets and prove that all other pre-cut facts remain sealed.
    high = max(int(key.split('/')[1]) for _,key in accepted if key.startswith("usage/"))
    count, = old.execute("select count(*) from usage_logs where user_id>100 and id>%s",(high,)).fetchone()
    current = read_rows(old, appends=count)
    reconcile(current)
    additions = Counter(key.split('/')[0] for _,key in current.keys()-accepted.keys())
    if additions != Counter(usage=count, billing=count, active=count):
        raise ValueError("incomplete post-handback journal")
    projections = {"wallets":{"balance"}, "quotas":{"quota_used","usage_5h"}, "platform":{"daily_usage_usd"}}
    for key, previous in accepted.items():
        if current.get(key) == previous:
            continue
        allowed = projections.get(key[1].split('/')[0])
        if not allowed or key not in current:
            raise ValueError("sealed row changed")
        before, after = (json.loads(value, parse_float=Decimal) for value in (previous,current[key]))
        if any(before[k] != after[k] for k in before.keys()-allowed):
            raise ValueError("sealed projection changed")

    # Reconstruct each absolute cache value at its usage id. Subtracting
    # later debits preserves exact decimals and repeated calls by one owner.
    rows = old.execute("""select u.id,to_jsonb(t)::text from (
        select l.id,l.user_id,l.actual_cost,
            sum(l.actual_cost) over (partition by l.user_id order by l.id
                rows between 1 following and unbounded following) later
        from usage_logs l where l.id>%s and l.user_id>100
    ) u cross join lateral (
        select q.id,q.user_id,q.platform,q.daily_window_start,q.weekly_window_start,q.monthly_window_start,
            q.daily_usage_usd-coalesce(u.later,0) daily_usage_usd,q.weekly_usage_usd,q.monthly_usage_usd
        from user_platform_quotas q where q.user_id=u.user_id and q.deleted_at is null
          and q.platform='openai' and u.actual_cost>0
    ) t order by u.id""",(high,)).fetchall()
    if len(rows) != count:
        raise ValueError("missing quota for committed usage")
    return [(f"5-{usage}", {"facts": facts}) for usage,facts in rows]


def recover_cache(db, old, replacement):
    # Each pass starts with fresh connections. A lost reply must not be
    # treated as proof that either the database or cache committed.
    for stage in range(4):
        with psycopg.connect(host=HOST, port=db.info.port, user="postgres") as gate, \
                psycopg.connect(host=HOST, port=old.info.port, user="postgres") as legacy_db:
            lock_legacy(legacy_db)
            state = gate.execute("""select writer,generation from migration_partitions
                where name='laboratory' for update""").fetchone()
            if state != ("legacy",5):
                raise ValueError("unexpected writer or handback generation")
            accepted = {(kind,key):facts for kind,key,facts in gate.execute(
                "select kind,source_id,facts::text from migration_reverse where run_id=1 and generation=4")}
            verify(gate, accepted)
            receipts = quota_receipts(legacy_db, accepted)
            assert len(receipts) == (0,1,3,3)[stage]
            if stage == 2:
                with legacy_db.transaction(force_rollback=True):
                    legacy_db.execute("update user_platform_quotas set daily_window_start=now() where user_id=101")
                    try:
                        quota_receipts(legacy_db, accepted)
                    except ValueError as err:
                        assert "sealed projection" in str(err)
                    else:
                        raise AssertionError("accepted a changed quota window")
                # Swapping in another owner's amount cannot be healed by
                # appending the missing suffix.
                wrong = [(receipts[0][0],receipts[1][1]), *receipts[1:]]
                try:
                    with checked_quotas(replacement, accepted, receipts=wrong):
                        raise AssertionError("accepted a misattributed append")
                except ValueError as err:
                    assert "post-handback" in str(err)
            with checked_quotas(replacement, accepted, receipts=receipts, crash=stage in (1,2)) as cache:
                assert cache.xlen("quota") == SIZE+len(receipts)
                if stage == 3:
                    amounts = [json.loads(fields["facts"],parse_float=Decimal)["daily_usage_usd"]
                               for _,fields in cache.xrange("quota", min="5-0")]
                    assert amounts == [Decimal("2"),Decimal("1.875"),Decimal("2.375")]
            # Commit these new facts under both ownership locks. Lose the
            # cache writer before any of them can be reflected in Redis.
            if stage == 0:
                charge_after_handback(legacy_db,101,"0.25","resumed/1")
            elif stage == 1:
                charge_after_handback(legacy_db,102,"0.125","resumed/2")
                charge_after_handback(legacy_db,101,"0.375","resumed/3")


ROLLBACK = "select shadow_transfer(1,4,'legacy','read back all rows')"


def transfer(db, old, cut, receipts):
    source = read_rows(old)
    reconcile(source)
    # With equal totals and row counts, switching a billing row to its
    # neighbour's identity must still fail the per-call ownership check.
    with old.transaction(force_rollback=True):
        old.execute("""update billing_usage_entries b set api_key_id=k.id from api_keys k
            where b.user_id=101 and k.user_id=b.user_id and k.name='hot'""")
        try:
            reconcile(read_rows(old))
        except AssertionError:
            pass
        else:
            raise AssertionError("accepted a misattributed debit")
    db.execute("insert into migration_partitions(name,watermark) values('laboratory',now())")
    db.execute("""insert into migration_runs select 1,name,'isolated',watermark,2,%s,%s
                  from migration_partitions""", (sum(EXPECTED.values()),cut))
    db.execute("""insert into migration_quota_flush
        select 1,'platform/'||(value->>'id'),%s,r.user_id,r.platform,
            r.daily_window_start,r.weekly_window_start,r.monthly_window_start,
            r.daily_usage_usd,r.weekly_usage_usd,r.monthly_usage_usd
        from jsonb_array_elements(%s::jsonb) as m(value)
        cross join lateral jsonb_populate_record(null::migration_quota_flush,value) r""", (cut,receipts))
    counts = Counter()
    with db.cursor().copy("copy migration_source(run_id,kind,ordinal,source_id,revision,facts) from stdin") as copy:
        for (kind, key), facts in source.items():
            counts[kind] += 1
            copy.write_row((1,kind,counts[kind],key,1,facts))
    freeze = "select shadow_transfer(1,1,'frozen','both local writers stopped')"
    for fault in ["delete from migration_quota_flush where user_id=101",
                  "update migration_quota_flush set watermark='0-0' where user_id=101",
                  "update migration_quota_flush set weekly_window_start=now() where user_id=101",
                  "update migration_source set facts=facts-'weekly_window_start' where source_id like 'platform/%'",
                  """update migration_quota_flush set daily_usage_usd=daily_usage_usd+
                         case user_id when 101 then 0.01 else -0.01 end where user_id in (101,102)"""]:
        with db.transaction(force_rollback=True):
            db.execute(fault)
            reject(db,freeze)
    db.execute(freeze)
    for kind, count in counts.items():
        for start in range(1, count+1, 64):
            end = min(count,start+63)
            n = end-start+1
            for result in [(n,0,0),(0,n,0)]:
                assert db.execute("select * from shadow_import(1,%s,%s,%s,1)",(kind,start,end)).fetchone()==result
    verify(db,source)
    switch = "select shadow_transfer(1,2,'nextapi','verified all rows')"
    with db.transaction(force_rollback=True):
        db.execute("""update id_map set facts=jsonb_set(facts,'{balance}',to_jsonb(
            (facts->>'balance')::numeric + case source_id when 'wallets/101' then 1 else -1 end))
            where source_id in ('wallets/101','wallets/102')""")
        reject(db,switch)
    with psycopg.connect(host=HOST, port=old.info.port, user="postgres") as writer:
        try:
            writer.execute("lock table users in row exclusive mode nowait")
        except psycopg.errors.LockNotAvailable:
            pass
        else:
            raise AssertionError("legacy writer can still update balances")
    db.execute(switch)
    # Correct each owner, including several rows of the same table. A map
    # keyed by table name alone silently discards every row but the last.
    corrections = {
        "wallets": ("users", ("balance",), -1),
        "usage": ("usage_logs", ("actual_cost",), 1),
        "billing": ("billing_usage_entries", ("delta_usd",), 1),
        "platform": ("user_platform_quotas", ("daily_usage_usd",), 1),
        "quotas": ("api_keys", ("quota_used", "usage_5h"), 1),
    }
    with db.transaction():
        for name, (_, fields, delta) in corrections.items():
            changes = db.execute("""select shadow_write(1,3,target_id,1,facts || (
                select jsonb_object_agg(f,(facts->>f)::numeric + %s) from unnest(%s::text[]) f))
                from id_map where partition='laboratory' and split_part(source_id,'/',1)=%s
                and (%s<>'quotas' or (facts->>'quota_used')::numeric>0)""",
                (delta, list(fields), name, name)).fetchall()
            assert changes == [(2,)] * SIZE
    db.execute("select shadow_transfer(1,3,'frozen','new writer stopped')")
    reject(db, ROLLBACK)
    target = {(kind, key): facts for kind, key, facts in db.execute(
        "select kind,source_id,facts::text from id_map where partition='laboratory'")}
    reconcile(target)
    assert target.keys() == source.keys()
    changes = defaultdict(list)
    for key, facts in target.items():
        if source[key] != facts:
            label = key[1].split("/", 1)[0]
            _, fields, _ = corrections[label]
            row = json.loads(facts, parse_float=Decimal)
            changes[label].append((*[row[f] for f in fields], row["id"]))
    assert {k:len(v) for k,v in changes.items()} == dict.fromkeys(corrections, SIZE)

    def write_back():
        with old.transaction():
            if read_rows(old) != source:
                raise ValueError("legacy partition changed")
            with old.cursor() as cur:
                for name, rows in changes.items():
                    table, fields, _ = corrections[name]
                    update = ",".join(f"{field}=%s" for field in fields)
                    cur.executemany(f"update {table} set {update} where id=%s", rows)
                    assert cur.rowcount == len(rows)
            # An inexpressible change must roll back the entire old-side write.
            assert read_rows(old) == target


    with old.transaction(force_rollback=True):
        old.execute("update users set balance=balance+1 where id=101")
        try:
            write_back()
        except ValueError as err:
            assert str(err) == "legacy partition changed"
        else:
            raise AssertionError("overwrote a late source write")
    write_back()


def exercise():
    def restored(p):
        with psycopg.connect(host=HOST,port=p,user="postgres") as cold:
            verify(cold, result)
            assert cold.execute("select writer,generation from migration_partitions").fetchone()==("legacy",5)
            assert cold.execute("""select count(*) from migration_quota_flush f join migration_runs r
                on f.run_id=r.id and f.watermark=r.quota_watermark""").fetchone()==(SIZE,)
            assert cold.execute("select count(*) from migration_reverse").fetchone()==(len(result),)

    with postgres() as old_port, psycopg.connect(host=HOST,port=old_port,user="postgres",autocommit=True) as old:
        with replicas(old_port):
            pass
        seed(old)
        with redis_server() as cache, postgres(restore=restored) as p, psycopg.connect(host=HOST,port=p,user="postgres",autocommit=True) as db:
            subprocess.run([ROOT/"target/debug/nextapi","init"], input=json.dumps([dict(name="operator",
                password=secrets.token_urlsafe())]),text=True,check=True,stdout=subprocess.DEVNULL,
                env=dict(NEXTAPI_MODE="simulation",NEXTAPI_DATABASE=f"postgresql://{HOST}:{p}/postgres?user=postgres",
                         NEXTAPI_REDIS=f"redis://{HOST}:{cache}"))
            result = migrate(db,old)
        print("Forward, replay, reverse and cold restore",len(result),EXPECTED)


if __name__=="__main__":
    exercise()
