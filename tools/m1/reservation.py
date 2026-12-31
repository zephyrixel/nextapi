"""Isolate the admission INSERT on disposable PG. No HTTP or capacity claims."""
from collections import defaultdict
import json
from statistics import median
from time import perf_counter

from psycopg import ClientCursor

from bench import dataset, install_limits
from cluster import cluster
from lab import ROOT
from legacy import quantiles


def funding_scans(node):
    if node.get("Function Name") == "reserve_funds":
        yield node
    for child in node.get("Plans", ()):
        yield from funding_scans(child)


def profile(db, scenario):
    with db.transaction(force_rollback=True), ClientCursor(db) as cursor:
        limits = scenario != "baseline"
        if limits:
            install_limits(db)
            db.execute("analyze hard_limits")
        db.execute("prepare reserve as " + (ROOT/"crates/storage/src/pg/reserve.sql").read_text())
        rows = db.execute("""select k.user_id,k.id,k.group_id,k.window_id,p.id,r.id,ag.account_id,p.model,
                   exists(select from subscriptions s where s.user_id=k.user_id and s.group_id=k.group_id)
            from grants k join groups g on g.id=k.group_id join prices p on p.group_id=g.id
              join routes r on r.group_id=g.id join account_groups ag on ag.group_id=g.id
            where g.name like 'hot%' order by k.user_id limit 512""").fetchall()
        # The same account and platform serve all 512 grants. Create those
        # six shared windows outside both timed paths, using the real policy.
        if limits:
            _, _, group, _, _, _, account, *_ = rows[0]
            db.execute("select hard_windows(null,%s,%s)", (group, account))
            if scenario == "reuse":
                db.execute("select hard_windows(id,null,null) from unnest(%s::bigint[]) id",
                           ([row[1] for row in rows],))
        count_windows = "select count(*) from quota_windows where dimension in ('5h','day','week')"
        before, = db.execute(count_windows).fetchone()
        shared = 6 if limits else 0
        assert before == shared + (3 * len(rows) if scenario == "reuse" else 0)
        db.execute("set local track_functions='pl'")
        samples = defaultdict(list)
        for user, grant, group, window, price, route, account, model, sub in rows:
            started = perf_counter()
            cursor.execute("select 1").fetchone()
            rtt = perf_counter() - started
            root = cursor.execute("""explain (analyze, buffers, wal, format json) execute reserve(
                nextval('entity_id'),%s,0.00003,%s,1,'{}',%s,%s,%s,%s,true,
                now()+interval '30 seconds',%s,'total_tokens',%s,'1',1,NULL,false,0,true)""",
                (price,route,user,grant,group,model,window,account)).fetchone()[0][0]
            plan = root["Plan"]
            scan, = funding_scans(plan)
            assert scan["Actual Rows"] == scan["Plan Rows"] == 1
            samples["subscription" if sub else "wallet"].append(dict(
                roundtrip=rtt, planning=root["Planning Time"]/1000, execution=root["Execution Time"]/1000,
                funding=scan["Actual Total Time"]/1000, triggers=sum(t["Time"] for t in root["Triggers"])/1000,
                wal=plan["WAL Bytes"]))
        after, = db.execute(count_windows).fetchone()
        assert after == (shared + 3 * len(rows) if limits else 0)
        # Check each hold, all original scopes, and every window's held sum.
        checked = db.execute("""select count(*),bool_and(complete) from (
            select q.id, count(*)=case when q.subscription_id is null then 2 else 4 end + %s
                   and bool_and(l.amount=q.reserved)
                   and count(l.owner_id)=(q.subscription_id is null)::int as complete
            from quotes q left join hold_lines l on l.hold_id=q.id group by q.id) h""", (9 if limits else 0,)).fetchone()
        assert checked == (len(rows), True)
        assert not db.execute("""select 1 from quota_windows w left join (
            select window_id,sum(amount) held from hold_lines group by window_id
            ) l on l.window_id=w.id where w.held<>coalesce(l.held,0)""").fetchone()
        assert not db.execute("""select 1 from wallets w left join (
            select owner_id,sum(amount) held from hold_lines group by owner_id
            ) l on l.owner_id=w.owner_id where w.held<>coalesce(l.held,0)""").fetchone()
        functions = db.execute("""select funcname,calls,total_time,self_time from pg_stat_xact_user_functions
            where funcname in ('reserve_funds','hard_windows') order by funcname""").fetchall()
        assert [n for _, n, _, _ in functions] == [len(rows)] * 2
        db.execute("deallocate reserve")
        for path, records in samples.items():
            assert len(records) == 256
            summary = {name:quantiles([r[name] for r in records]) for name in records[0] if name != "wal"}
            print(json.dumps(dict(scenario=scenario, funding_path=path, n=len(records), ms=summary,
                                  median_wal_bytes=median(r["wal"] for r in records))))
        print(json.dumps(dict(scenario=scenario, calls=len(rows), created=after-before,
              mean_self_ms={name:round(own/n,3) for name,n,_,own in functions})))


if __name__ == "__main__":
    with cluster() as (_, _, db, _):
        dataset(db, 2000, subscriptions=True)
        db.execute("analyze")
        for scenario in ("baseline", "create", "reuse"):
            profile(db, scenario)
            assert not db.execute("select from calls").fetchone()
