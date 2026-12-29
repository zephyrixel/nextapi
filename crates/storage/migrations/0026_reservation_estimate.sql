-- Admission returns a single funding decision, or no row on denial.
-- Avoid multiplying the hold-line join estimates by the default 1000.
ALTER FUNCTION reserve_funds(bigint,bigint,bigint,numeric,bigint,bigint) ROWS 1;
