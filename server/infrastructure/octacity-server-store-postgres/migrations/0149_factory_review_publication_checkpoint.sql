-- Only the verified destination and provider cooldown are needed for push replay.
CREATE TABLE factory_review_publication_checkpoints (
    run_id uuid NOT NULL REFERENCES factory_runs(id) ON DELETE CASCADE,
    operation_id bytea NOT NULL CHECK (octet_length(operation_id) = 32),
    review_identity text NOT NULL CHECK (octet_length(review_identity) BETWEEN 1 AND 2048),
    retry_at_millis bigint,
    PRIMARY KEY (run_id, operation_id)
);
