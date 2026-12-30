ALTER TABLE probe_samples ADD COLUMN quota_unit text, ADD COLUMN quota_value text,
  ADD CHECK ((quota_unit IS NULL)=(quota_value IS NULL));
