-- Delivery authority can be established after an operator attaches the same PR.
-- The original Issue association and its observations keep their original provenance.
ALTER TABLE delivery_pr_monitors
  ADD COLUMN publication JSONB CHECK (
    jsonb_typeof(publication)='object' AND octet_length(publication::text)<=16384
  );

-- Match the existing pending JSON budget when the same bounded intent is accepted.
ALTER TABLE delivery_pr_rework_intents
  DROP CONSTRAINT delivery_pr_rework_intents_intent_check,
  ADD CONSTRAINT delivery_pr_rework_intent_shape
    CHECK (jsonb_typeof(intent)='object' AND octet_length(intent::text)<=65536);

-- A completed non-publication is immutable under the same reviewed policy.
-- Temporary read failures remain eligible for rediscovery.
CREATE TABLE delivery_pr_monitor_ineligible (
  origin_run_id UUID NOT NULL REFERENCES factory_runs(id) ON DELETE CASCADE,
  security_scope TEXT NOT NULL,
  policy BYTEA NOT NULL CHECK (octet_length(policy)=32),
  PRIMARY KEY (origin_run_id,security_scope,policy)
);
