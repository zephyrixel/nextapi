-- Each cut has an independently supplied row count. An old, unsealed run
-- cannot release a writer until a fresh snapshot has been staged.
ALTER TABLE migration_runs ADD COLUMN expected_rows bigint CHECK (expected_rows>0);
CREATE UNIQUE INDEX migration_cut ON migration_runs(partition,generation);

CREATE FUNCTION guard_snapshot() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
    scope migration_runs%ROWTYPE;
    gate migration_partitions%ROWTYPE;
BEGIN
    IF TG_TABLE_NAME='migration_runs' THEN
        RAISE EXCEPTION 'create a new run for a revised manifest' USING ERRCODE='P1001';
    END IF;
    IF TG_OP='UPDATE' AND NEW.run_id<>OLD.run_id THEN
        RAISE EXCEPTION 'cannot move source' USING ERRCODE='P1001';
    END IF;
    SELECT * INTO STRICT scope FROM migration_runs WHERE id=coalesce(NEW.run_id,OLD.run_id);
    SELECT * INTO STRICT gate FROM migration_partitions WHERE name=scope.partition FOR SHARE;
    IF TG_TABLE_NAME='migration_reverse' THEN
        IF gate.writer<>'frozen' OR gate.generation<>scope.generation+2 OR
            (TG_OP<>'INSERT' AND OLD.generation<>gate.generation) OR
            (TG_OP<>'DELETE' AND NEW.generation<>gate.generation) THEN
            RAISE EXCEPTION 'wrong reverse cut' USING ERRCODE='P1001';
        END IF;
    ELSIF gate.writer<>'legacy' OR scope.generation<>gate.generation+1 THEN
        RAISE EXCEPTION 'sealed snapshot' USING ERRCODE='P1001';
    END IF;
    IF TG_OP='DELETE' THEN RETURN OLD; END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER guard_snapshot BEFORE INSERT OR UPDATE OR DELETE ON migration_source
    FOR EACH ROW EXECUTE FUNCTION guard_snapshot();

-- Synthetic target writes must own the current generation. A late writer
-- cannot clear the reverse requirement or overwrite another revision.
CREATE FUNCTION shadow_write(p_run bigint, expected bigint, target bigint,
    revision bigint, value jsonb) RETURNS bigint LANGUAGE plpgsql AS $$
DECLARE
    gate migration_partitions%ROWTYPE;
    written bigint;
BEGIN
    SELECT p.* INTO gate FROM migration_partitions p JOIN migration_runs r ON r.partition=p.name
        WHERE r.id=p_run AND r.generation+1=p.generation FOR UPDATE OF p;
    IF NOT FOUND OR gate.writer<>'nextapi' OR gate.generation IS DISTINCT FROM expected THEN
        RAISE EXCEPTION 'writer fenced' USING ERRCODE='P1001';
    END IF;
    UPDATE id_map SET facts=value,target_revision=target_revision+1
        WHERE partition=gate.name AND target_id=target AND target_revision=revision
        AND jsonb_typeof(value)='object' RETURNING target_revision INTO written;
    IF NOT FOUND THEN RAISE EXCEPTION 'changed target' USING ERRCODE='P1003'; END IF;
    UPDATE migration_partitions SET changed=true WHERE name=gate.name;
    RETURN written;
END $$;

-- Facts read back from the isolated legacy copy, keyed by the reverse cut.
CREATE TABLE migration_reverse (
    run_id bigint REFERENCES migration_runs, generation bigint,
    kind text, source_id text, target_id bigint NOT NULL, target_revision bigint NOT NULL,
    facts jsonb NOT NULL CHECK(jsonb_typeof(facts)='object'),
    PRIMARY KEY(run_id,generation,kind,source_id), UNIQUE(run_id,generation,target_id)
);

CREATE TRIGGER immutable_run BEFORE UPDATE OR DELETE ON migration_runs
    FOR EACH ROW EXECUTE FUNCTION guard_snapshot();
CREATE TRIGGER guard_reverse BEFORE INSERT OR UPDATE OR DELETE ON migration_reverse
    FOR EACH ROW EXECUTE FUNCTION guard_snapshot();

CREATE OR REPLACE FUNCTION shadow_transfer(p_run bigint, expected bigint, destination text, proof text)
RETURNS bigint LANGUAGE plpgsql AS $$
DECLARE
    scope migration_runs%ROWTYPE;
    gate migration_partitions%ROWTYPE;
BEGIN
    SELECT * INTO STRICT scope FROM migration_runs WHERE id=p_run FOR SHARE;
    SELECT * INTO STRICT gate FROM migration_partitions WHERE name=scope.partition FOR UPDATE;
    IF gate.generation IS DISTINCT FROM expected OR scope.snapshot_at<>gate.watermark OR
       (gate.writer='frozen' AND NOT EXISTS (SELECT FROM migration_handover
            WHERE partition=gate.name AND generation=expected AND run_id=p_run)) OR
       destination IS NULL OR NOT (
         (gate.writer='legacy' AND destination='frozen' AND scope.generation=expected+1) OR
         (gate.writer='nextapi' AND destination='frozen' AND scope.generation=expected-1) OR
         (gate.writer='frozen' AND destination='nextapi' AND scope.generation=expected) OR
         (gate.writer='frozen' AND destination='legacy' AND scope.generation IN (expected,expected-2)))
    THEN RAISE EXCEPTION 'stale or direct switch' USING ERRCODE='P1001'; END IF;

    IF gate.writer='legacy' AND (
        scope.expected_rows IS DISTINCT FROM (SELECT count(*) FROM migration_source WHERE run_id=p_run)
        OR EXISTS (SELECT FROM migration_source WHERE run_id=p_run GROUP BY kind HAVING max(ordinal)<>count(*)))
    THEN RAISE EXCEPTION 'incomplete snapshot' USING ERRCODE='P1002'; END IF;

    IF destination='nextapi' AND (
        scope.expected_rows IS DISTINCT FROM (SELECT count(*) FROM id_map WHERE partition=gate.name)
        OR EXISTS (SELECT FROM migration_source s LEFT JOIN id_map m
            ON (m.partition,m.kind,m.source_id)=(gate.name,s.kind,s.source_id)
            WHERE s.run_id=p_run AND (m.target_id IS NULL OR m.source_revision<>s.revision
                OR m.target_revision<>1 OR m.facts<>s.facts))
        OR EXISTS (SELECT FROM migration_exceptions e JOIN migration_runs r ON r.id=e.run_id
            WHERE r.partition=gate.name AND e.resolved_at IS NULL))
    THEN RAISE EXCEPTION 'not reconciled' USING ERRCODE='P1003'; END IF;

    IF destination='legacy' AND gate.changed AND (
        scope.expected_rows IS DISTINCT FROM (SELECT count(*) FROM migration_reverse
            WHERE run_id=p_run AND generation=expected)
        OR EXISTS (SELECT FROM id_map m LEFT JOIN migration_reverse r
            ON (r.run_id,r.generation,r.kind,r.source_id)=(p_run,expected,m.kind,m.source_id)
            WHERE m.partition=gate.name AND (r.target_id IS NULL OR r.target_id<>m.target_id
                OR r.target_revision<>m.target_revision OR r.facts<>m.facts)))
    THEN RAISE EXCEPTION 'reverse reconciliation required' USING ERRCODE='P1003'; END IF;

    INSERT INTO migration_handover(partition,generation,previous_writer,next_writer,watermark,run_id,evidence)
        VALUES(gate.name,expected+1,gate.writer,destination,gate.watermark,p_run,proof);
    UPDATE migration_partitions SET generation=expected+1,writer=destination,
        changed=changed AND destination<>'legacy' WHERE name=gate.name;
    RETURN expected+1;
END $$;
