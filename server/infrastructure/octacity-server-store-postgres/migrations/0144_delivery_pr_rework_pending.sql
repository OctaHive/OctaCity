-- Optional continuation preserves passive monitors and counts rounds across all PR heads.
ALTER TABLE delivery_pr_monitors
  ADD COLUMN max_rework_rounds INTEGER CHECK (max_rework_rounds BETWEEN 1 AND 65535),
  ADD COLUMN pending_rework JSONB CHECK (
    pending_rework IS NULL OR (
      max_rework_rounds IS NOT NULL AND jsonb_typeof(pending_rework)='object'
      AND octet_length(pending_rework::text)<=65536
    )
  );
