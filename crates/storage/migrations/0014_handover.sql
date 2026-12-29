-- An isolated shadow namespace. Import never calls a payment, sends a
-- notification or creates a production grant.
CREATE TABLE migration_partitions (
    name text PRIMARY KEY CHECK(length(name)>0),
    writer text NOT NULL DEFAULT 'legacy' CHECK(writer IN ('legacy','frozen','nextapi')),
    generation bigint NOT NULL DEFAULT 1, watermark timestamptz NOT NULL,
    changed boolean NOT NULL DEFAULT false
);
CREATE TABLE migration_runs (
    id bigint PRIMARY KEY, partition text NOT NULL REFERENCES migration_partitions,
    source_revision text NOT NULL, snapshot_at timestamptz NOT NULL, generation bigint NOT NULL,
    UNIQUE(partition,source_revision,snapshot_at)
);
CREATE TABLE migration_source (
    run_id bigint REFERENCES migration_runs, kind text CHECK(kind IN
        ('subjects','resources','balances','limits','orders','jobs','operations')),
    ordinal bigint CHECK(ordinal>0), source_id text NOT NULL, revision bigint NOT NULL CHECK(revision>0),
    facts jsonb NOT NULL CHECK(jsonb_typeof(facts)='object'),
    PRIMARY KEY(run_id,kind,ordinal), UNIQUE(run_id,kind,source_id)
);
CREATE TABLE id_map (
    partition text REFERENCES migration_partitions, kind text, source_id text,
    target_id bigint NOT NULL UNIQUE DEFAULT nextval('entity_id'),
    source_revision bigint NOT NULL, target_revision bigint NOT NULL DEFAULT 1,
    facts jsonb NOT NULL, PRIMARY KEY(partition,kind,source_id)
);
CREATE TABLE migration_exceptions (
    run_id bigint, kind text, ordinal bigint, reason text NOT NULL, owner_name text NOT NULL,
    due timestamptz NOT NULL, resolved_at timestamptz,
    FOREIGN KEY(run_id,kind,ordinal) REFERENCES migration_source,
    PRIMARY KEY(run_id,kind,ordinal)
);
CREATE TABLE migration_handover (
    partition text REFERENCES migration_partitions, generation bigint,
    previous_writer text NOT NULL, next_writer text NOT NULL, watermark timestamptz NOT NULL,
    run_id bigint NOT NULL REFERENCES migration_runs, evidence text NOT NULL CHECK(length(trim(evidence))>0),
    occurred_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY(partition,generation)
);

CREATE FUNCTION shadow_import(p_run bigint, p_kind text, p_first bigint, p_last bigint, p_revision bigint)
RETURNS TABLE(imported bigint,existing bigint,exceptions bigint) LANGUAGE plpgsql AS $$
DECLARE
    scope migration_runs%ROWTYPE;
    gate migration_partitions%ROWTYPE;
BEGIN
    SELECT * INTO STRICT scope FROM migration_runs WHERE id=p_run;
    SELECT * INTO STRICT gate FROM migration_partitions WHERE name=scope.partition FOR UPDATE;
    IF gate.writer<>'frozen' OR scope.generation<>gate.generation OR scope.snapshot_at<>gate.watermark
    THEN RAISE EXCEPTION 'partition not frozen at snapshot' USING ERRCODE='P1001'; END IF;
    IF p_first<1 OR p_last<p_first OR p_last-p_first>=10000 OR p_revision<1 OR
        (SELECT count(*) FROM migration_source WHERE run_id=p_run AND kind=p_kind
            AND ordinal BETWEEN p_first AND p_last AND revision=p_revision)<>p_last-p_first+1
    THEN RAISE EXCEPTION 'noncontiguous batch or revision' USING ERRCODE='P1002'; END IF;

    INSERT INTO id_map(partition,kind,source_id,source_revision,facts)
        SELECT scope.partition,kind,source_id,revision,facts FROM migration_source
        WHERE run_id=p_run AND kind=p_kind AND ordinal BETWEEN p_first AND p_last
        ORDER BY ordinal ON CONFLICT DO NOTHING;
    GET DIAGNOSTICS imported=ROW_COUNT;
    SELECT count(*) INTO exceptions FROM migration_source s JOIN id_map m
      ON (m.partition,m.kind,m.source_id)=(scope.partition,s.kind,s.source_id)
      WHERE s.run_id=p_run AND s.kind=p_kind AND s.ordinal BETWEEN p_first AND p_last
        AND (m.source_revision<>s.revision OR m.facts<>s.facts OR m.target_revision<>1);
    IF exceptions>0 THEN
        INSERT INTO migration_exceptions(run_id,kind,ordinal,reason,owner_name,due)
            SELECT p_run,s.kind,s.ordinal,'source or target changed','migration',clock_timestamp()+interval '1 day'
            FROM migration_source s JOIN id_map m
              ON (m.partition,m.kind,m.source_id)=(scope.partition,s.kind,s.source_id)
            WHERE s.run_id=p_run AND s.kind=p_kind AND s.ordinal BETWEEN p_first AND p_last
              AND (m.source_revision<>s.revision OR m.facts<>s.facts OR m.target_revision<>1)
            ON CONFLICT(run_id,kind,ordinal) DO UPDATE SET resolved_at=NULL;
    END IF;
    existing=p_last-p_first+1-imported-exceptions;
    RETURN NEXT;
END $$;

-- One compare-and-swap per transition. The freeze and release steps
-- are distinct. The caller must fence the external writer before release.
CREATE FUNCTION shadow_transfer(p_run bigint, expected bigint, destination text, proof text)
RETURNS bigint LANGUAGE plpgsql AS $$
DECLARE
    scope migration_runs%ROWTYPE;
    gate migration_partitions%ROWTYPE;
BEGIN
    SELECT * INTO STRICT scope FROM migration_runs WHERE id=p_run;
    SELECT * INTO STRICT gate FROM migration_partitions WHERE name=scope.partition FOR UPDATE;
    IF gate.generation<>expected OR destination IS NULL OR
       NOT ((gate.writer IN ('legacy','nextapi') AND destination='frozen')
        OR (gate.writer='frozen' AND destination IN ('legacy','nextapi')))
    THEN RAISE EXCEPTION 'stale or direct switch' USING ERRCODE='P1001'; END IF;
    IF destination='nextapi' AND (
        scope.generation<>expected OR scope.snapshot_at<>gate.watermark
        OR NOT EXISTS (SELECT FROM migration_source WHERE run_id=p_run)
        OR EXISTS (SELECT FROM migration_source s LEFT JOIN id_map m
            ON (m.partition,m.kind,m.source_id)=(scope.partition,s.kind,s.source_id)
            WHERE s.run_id=p_run AND (m.target_id IS NULL OR m.source_revision<>s.revision
                OR m.target_revision<>1 OR m.facts<>s.facts))
        OR EXISTS (SELECT FROM migration_exceptions e JOIN migration_runs r ON r.id=e.run_id
            WHERE r.partition=scope.partition AND e.resolved_at IS NULL))
    THEN RAISE EXCEPTION 'not reconciled' USING ERRCODE='P1003'; END IF;
    IF destination='legacy' AND gate.changed
    THEN RAISE EXCEPTION 'reverse reconciliation required' USING ERRCODE='P1003'; END IF;
    INSERT INTO migration_handover(partition,generation,previous_writer,next_writer,watermark,run_id,evidence)
        VALUES(gate.name,expected+1,gate.writer,destination,gate.watermark,p_run,proof);
    UPDATE migration_partitions SET generation=expected+1,writer=destination WHERE name=gate.name;
    RETURN expected+1;
END $$;
