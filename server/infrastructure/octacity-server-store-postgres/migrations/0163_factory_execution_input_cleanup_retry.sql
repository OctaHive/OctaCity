-- Defer only the failed object. The manifest's due time indexes the next
-- eligible object, including old objects with no retry recorded.
ALTER TABLE factory_execution_inputs ADD COLUMN cleanup_retry_at_millis BIGINT;
