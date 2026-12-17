-- Retention already removes checkpoints in its bounded metadata cleanup.
ALTER TABLE factory_review_publication_checkpoints
    DROP CONSTRAINT factory_review_publication_checkpoints_run_id_fkey,
    ADD CONSTRAINT factory_review_publication_checkpoints_run_id_fkey
        FOREIGN KEY (run_id) REFERENCES factory_runs(id);
