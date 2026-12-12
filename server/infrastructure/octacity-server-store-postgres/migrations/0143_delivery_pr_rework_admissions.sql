-- An accepted event is scoped to the same native PR as its ordinary Work.
CREATE TABLE delivery_pr_rework_intents (
  monitor_id BIGINT NOT NULL REFERENCES delivery_pr_monitors(id),
  digest BYTEA NOT NULL CHECK (octet_length(digest)=32),
  run_id UUID NOT NULL UNIQUE REFERENCES factory_runs(id),
  intent JSONB NOT NULL CHECK (jsonb_typeof(intent)='object' AND octet_length(intent::text)<=32768),
  active BOOLEAN NOT NULL DEFAULT TRUE,
  PRIMARY KEY (monitor_id,digest)
);
CREATE UNIQUE INDEX delivery_pr_rework_one_active ON delivery_pr_rework_intents(monitor_id) WHERE active;

CREATE TABLE delivery_pr_rework_triggers (
  monitor_id BIGINT NOT NULL,
  digest BYTEA NOT NULL CHECK (octet_length(digest)=32),
  intent_digest BYTEA NOT NULL,
  PRIMARY KEY (monitor_id,digest),
  FOREIGN KEY (monitor_id,intent_digest) REFERENCES delivery_pr_rework_intents(monitor_id,digest)
);
