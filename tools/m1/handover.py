"""One artificial partition only. Exercise fences and a cold physical restore."""
from concurrent.futures import ThreadPoolExecutor
import json
import secrets
import subprocess
from time import perf_counter
import psycopg
from psycopg.types.json import Jsonb
from lab import HOST, ROOT, postgres, redis_server


def connect(port):
    return psycopg.connect(host=HOST, port=port, user="postgres", autocommit=True)


def verify(port):
    with connect(port) as db:
        assert db.execute("select writer,generation from migration_partitions").fetchall()==[("legacy",5)]
        assert db.execute("select count(*) from migration_handover").fetchone()==(4,)
        rows=dict(db.execute("select kind,facts from id_map"))
        assert rows["balances"]==dict(booked=82,held=0,currency="USD")
        assert db.execute("select count(*) from migration_reverse").fetchone()==(2,)
        assert db.execute("select changed from migration_partitions").fetchone()==(False,)
        assert rows["limits"]["used"]==65
        assert db.execute("select count(*) from settlements").fetchone()==(0,)
        assert db.execute("select count(*) from migration_exceptions where resolved_at is null").fetchone()==(0,)


def transfer(port):
    with connect(port) as db:
        try:
            return db.execute("select shadow_transfer(1,2,'nextapi','isolated writer')").fetchone()[0]
        except psycopg.Error as e:
            assert e.sqlstate=="P1001"
            return None


def reject(statement, code, params=()):
    try:
        db.execute(statement,params)
    except psycopg.Error as e:
        assert e.sqlstate==code
        return
    raise AssertionError("unexpected authorization")


with redis_server() as cache, postgres(restore=verify) as port, connect(port) as db:
    subprocess.run([ROOT/"target/debug/nextapi","init"],input=json.dumps([dict(name="operator",
        password=secrets.token_urlsafe())]),text=True,check=True,stdout=subprocess.DEVNULL,
        env=dict(NEXTAPI_MODE="simulation",NEXTAPI_DATABASE=f"postgresql://{HOST}:{port}/postgres?user=postgres",
                 NEXTAPI_REDIS=f"redis://{HOST}:{cache}"))
    db.execute("""insert into migration_partitions(name,watermark) values('sample',now());
        insert into migration_runs select 1,name,'fixture',watermark,2,2 from migration_partitions""")
    freeze="select shadow_transfer(1,1,'frozen','old isolated')"
    reject(freeze,"P1002")
    for kind, facts in [("balances",dict(booked=100,held=30,currency="USD")),("limits",dict(used=65))]:
        db.execute("insert into migration_source values(1,%s,1,'member',1,%s)",(kind,Jsonb(facts)))
    batch="select * from shadow_import(1,'balances',1,1,1)"
    reject(batch,"P1001")
    with db.transaction(force_rollback=True):
        db.execute("update migration_source set ordinal=2 where kind='limits'")
        reject(freeze,"P1002")
    db.execute(freeze)
    reject("delete from migration_source","P1001")
    reject("update migration_runs set expected_rows=1","P1001")
    reject(freeze,"P1001")
    assert db.execute(batch).fetchone()==(1,0,0)
    assert db.execute(batch).fetchone()==(0,1,0)
    reject("select shadow_transfer(1,2,'nextapi','missing row')","P1003")
    assert db.execute("select * from shadow_import(1,'limits',1,1,1)").fetchone()==(1,0,0)
    with db.transaction(force_rollback=True):
        db.execute("update id_map set target_revision=2 where kind='balances'")
        assert db.execute(batch).fetchone()==(0,0,1)
        with db.transaction(force_rollback=True):
            reject("select shadow_transfer(1,2,'nextapi','conflict')","P1003")
    with ThreadPoolExecutor(2) as pool:
        assert list(pool.map(transfer,[port,port])).count(3)==1
    reject(batch,"P1001")
    # The no-change path requires no reverse batch.
    freeze_new="select shadow_transfer(1,3,'frozen','new isolated')"
    rollback="select shadow_transfer(1,4,'legacy','legacy readback')"
    with db.transaction(force_rollback=True):
        db.execute(freeze_new)
        assert db.execute(rollback).fetchone()==(5,)
    targets=dict(db.execute("select kind,target_id from id_map"))
    balance=Jsonb(dict(booked=82,held=0,currency="USD"))
    change="select shadow_write(1,%s,%s,1,%s)"
    params=(3,targets["balances"],balance)
    reject(change,"P1001",(2,*params[1:]))
    assert db.execute(change,params).fetchone()==(2,)
    reject(change,"P1003",params)
    db.execute(freeze_new)
    reject(change,"P1001",params)
    reject(rollback,"P1003")
    # Matching counts alone cannot authorize rollback.
    db.execute("insert into migration_reverse values(1,4,'balances','member',%s,2,%s)",
               (targets["balances"],balance))
    reject(rollback,"P1003")
    db.execute("insert into migration_reverse values(1,4,'limits','member',%s,1,%s)",
               (targets["limits"],Jsonb(dict(used=64))))
    reject(rollback,"P1003")
    db.execute("update migration_reverse set facts=%s where kind='limits'",(Jsonb(dict(used=65)),))
    assert db.execute(rollback).fetchone()==(5,)
    reject("delete from migration_reverse","P1001")
    reject(change,"P1001",params)
    started=perf_counter()
print(f"shadow replay, writer fence, reverse reconciliation and cold copy restore passed in {perf_counter()-started:.3f}s")
