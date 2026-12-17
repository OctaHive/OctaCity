-- Route bounded claims by their stable kind before selecting the latest state.
CREATE INDEX factory_outbox_kind_history_idx ON factory_outbox_records (kind, operation_id);
