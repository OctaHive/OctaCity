-- The original index could not be built over valid JSON containing escaped
-- NUL. Migration 0168 builds it for new and existing databases.
SELECT 1;
