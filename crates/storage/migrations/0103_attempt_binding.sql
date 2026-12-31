-- Keep the physical upstream identity even if a binding changes before settlement.
-- Old histories have no proof of ownership and expire under the ordinary TTL.
ALTER TABLE attempts ADD COLUMN binding_id bigint;
