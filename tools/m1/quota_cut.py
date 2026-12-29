"""Quiesced synthetic quota cache. The stream is a lab fixture, not a legacy key format."""
from contextlib import contextmanager
from decimal import Decimal
import json
from pathlib import Path
from tempfile import TemporaryDirectory

import redis

from lab import HOST, redis_server


def assert_fenced(writer):
    try:
        writer.xadd("quota", {"facts": "{}"})
    except redis.exceptions.NoPermissionError:
        return
    raise AssertionError("cached writer crossed quota cut")


def freeze(old, directory):
    # Construct the authoritative daily amount from independent usage. Half
    # the persisted values are higher, half lower, so neither sum nor max works.
    with redis_server(directory=directory) as endpoint, redis.Redis(
            host=HOST, port=endpoint, decode_responses=True) as cache:
        with cache.pipeline() as batch:
            for (facts,) in old.execute("""select to_jsonb(t)::text from (
                select q.id,q.user_id,q.platform,q.daily_window_start,q.weekly_window_start,q.monthly_window_start,
                       u.amount daily_usage_usd,q.weekly_usage_usd,q.monthly_usage_usd
                from user_platform_quotas q join
                    (select user_id,sum(actual_cost) amount from usage_logs where user_id>100 group by user_id) u
                    using(user_id) where q.deleted_at is null order by q.id) t"""):
                batch.xadd("quota", {"facts": facts})
            cut = batch.execute()[-1]
        # This instance is disposable and dedicated to this partition. Put
        # the fence on the server so a client cannot race a local stop flag.
        with redis.Redis(host=HOST, port=endpoint, single_connection_client=True) as writer:
            writer.execute_command("MULTI")
            writer.xadd("quota", {"facts": "{}"})
            cache.acl_setuser("default", enabled=True, categories=["-@write"])
            late, = writer.execute_command("EXEC")
            assert isinstance(late, redis.exceptions.NoPermissionError)
            assert_fenced(writer)
        # Persist the server policy as well as the stream. An RDB alone
        # would reopen writes as soon as the cache process came back.
        cache.config_rewrite()
        cache.save()
        return cut, cache.xrange("quota")


@contextmanager
def quota_cut(old, expected):
    with TemporaryDirectory() as directory:
        cut, rows = freeze(old, directory)
        if len(rows) != expected or rows[-1][0] != cut:
            raise ValueError("incomplete quota stream")
        with redis_server(directory=directory) as endpoint, redis.Redis(
                host=HOST, port=endpoint, decode_responses=True) as cache:
            assert_fenced(cache)
            recovered = cache.xrange("quota")
            if recovered != rows:
                raise ValueError("quota stream changed on restart")
            yield cut, "[" + ",".join(row["facts"] for _, row in recovered) + "]"
            assert_fenced(cache)
            assert cache.xrange("quota") == rows


def rebuild_quotas(old, directory):
    """Persist the replacement while it is private and write-fenced."""
    # The replacement must preserve acknowledged appends through SIGKILL.
    Path(directory, "redis.conf").write_text("appendonly yes\nappendfsync always\n")
    with redis_server(directory=directory) as endpoint, redis.Redis(
            host=HOST, port=endpoint, decode_responses=True) as cache:
        # A write-fenced Redis can discard MULTI/EXEC during AOF replay.
        # Load independent entries privately and verify the full set on reopen.
        with cache.pipeline(transaction=False) as batch:
            for seq, (facts,) in enumerate(old.execute("""select to_jsonb(t)::text from (
                select id,user_id,platform,daily_window_start,weekly_window_start,monthly_window_start,
                       daily_usage_usd,weekly_usage_usd,monthly_usage_usd
                from user_platform_quotas where user_id>100 and deleted_at is null order by id) t"""), start=1):
                batch.xadd("quota", {"facts": facts}, id=f"4-{seq}")
            batch.execute()
        cache.acl_setuser("default", enabled=True, categories=["-@write"])
        cache.config_rewrite()
        cache.save()


@contextmanager
def checked_quotas(directory, verified, *, receipts=(), crash=False):
    """Every reopen must attest the fence and the complete per-owner snapshot."""
    source = [json.loads(facts, parse_float=Decimal) for (kind, key), facts in verified.items()
              if kind == "limits" and key.startswith("platform/")]
    expected = [{k: v for k, v in row.items() if not k.endswith("_limit_usd")}
                for row in sorted(source, key=lambda row: row["id"])]

    with redis_server(directory=directory, crash=crash) as endpoint, redis.Redis(
            host=HOST, port=endpoint, decode_responses=True) as cache:
        assert_fenced(cache)
        rows = cache.xrange("quota")
        # Stream IDs encode generation and position in this synthetic lab.
        # Validate the sealed prefix and every subsequent receipt separately.
        snapshot = [(f"4-{seq}", facts) for seq, facts in enumerate(expected, start=1)]
        actual = [(key, json.loads(row["facts"], parse_float=Decimal))
                  for key, row in rows[:len(expected)]]
        if not snapshot or actual != snapshot:
            raise ValueError("replacement quota snapshot differs from verified rows")
        # Only a missing suffix may be restored. A hole, wrong subject or
        # unaccounted write must leave the replacement fenced.
        tail = rows[len(expected):]
        if tail != list(receipts[:len(tail)]):
            raise ValueError("unexpected post-handback quota receipt")
        if receipts:
            cache.acl_setuser("default", enabled=True, categories=["+@write"])
            for key, fields in receipts[len(tail):]:
                assert cache.xadd("quota", fields, id=key) == key
            assert cache.xrange("quota", min="5-0") == receipts
        yield cache


def flush_quotas(old, receipts, expected):
    def flush():
        with old.transaction():
            applied = old.execute("""update user_platform_quotas q set
                daily_usage_usd=f.daily_usage_usd,weekly_usage_usd=f.weekly_usage_usd,
                monthly_usage_usd=f.monthly_usage_usd
                from jsonb_populate_recordset(null::user_platform_quotas,%s::jsonb) f
                where q.id=f.id and q.user_id=f.user_id and q.platform=f.platform and q.deleted_at is null
                  and (q.daily_window_start,q.weekly_window_start,q.monthly_window_start) is not distinct from
                      (f.daily_window_start,f.weekly_window_start,f.monthly_window_start)""", (receipts,))
            if applied.rowcount != expected:
                raise ValueError("partial quota write")

    for fault in ["deleted_at=now()", "daily_window_start=daily_window_start-interval '1 day'"]:
        with old.transaction(force_rollback=True):
            old.execute(f"update user_platform_quotas set {fault} where user_id=101")
            try:
                flush()
            except ValueError:
                assert not old.execute("""select 1 from user_platform_quotas
                    where user_id>100 and daily_usage_usd=0.75""").fetchone()
            else:
                raise AssertionError("accepted stale quota window")
    flush()
    flush()  # Replaying absolute values must preserve every amount.
