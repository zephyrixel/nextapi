CREATE TABLE search_limits(
    provider text NOT NULL, group_id bigint NOT NULL REFERENCES groups,
    generation bigint NOT NULL DEFAULT 1, PRIMARY KEY(provider,group_id)
);
CREATE TABLE search_calls(
    call_id bigint PRIMARY KEY REFERENCES calls,
    provider text NOT NULL, group_id bigint NOT NULL REFERENCES groups,
    kind text NOT NULL CHECK(kind IN ('web_search','alpha_search','x_search')),
    native_tool boolean NOT NULL, connector_generation bigint
);
CREATE INDEX connector_usage ON search_calls(provider,group_id,connector_generation) WHERE connector_generation IS NOT NULL;
