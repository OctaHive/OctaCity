-- Keep exact versions and admitted Runs; remove identities from future authoring/intake.
ALTER TABLE factory_flow_definitions ADD COLUMN deleted BOOLEAN NOT NULL DEFAULT FALSE;
ALTER TABLE factory_configurations ADD COLUMN deleted BOOLEAN NOT NULL DEFAULT FALSE;
