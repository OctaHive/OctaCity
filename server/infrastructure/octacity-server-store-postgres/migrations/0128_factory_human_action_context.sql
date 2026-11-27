-- Only derived read state is rebuilt. Original Runs, response intents and
-- immutable Flow definitions retain their identities and execution ownership.
-- Old rows can hide a human action behind its former execution deadline.
DELETE FROM factory_action_items;
DELETE FROM factory_action_projections;
