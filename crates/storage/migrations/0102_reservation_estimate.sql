-- Both funding branches return a single row or raise. Replacing reserve_funds
-- in 0057 discarded the estimate set in 0026.
ALTER FUNCTION reserve_funds(bigint,bigint,bigint,numeric,bigint,bigint) ROWS 1;
ALTER FUNCTION reserve_usage(bigint,numeric,bigint,bigint,bigint) ROWS 1;
