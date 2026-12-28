CREATE TABLE _sqlx_migrations(version bigint);
INSERT INTO _sqlx_migrations VALUES(168);
CREATE TABLE factory_runs(id uuid PRIMARY KEY,state text,factory_configuration_id text,factory_configuration_version bigint,work_envelope_id int);
CREATE TABLE factory_configurations(id text PRIMARY KEY,current_version bigint);
CREATE TABLE factory_configuration_versions(factory_configuration_id text,version bigint,definition jsonb);
CREATE TABLE factory_flow_definition_versions(id int,version bigint,definition jsonb);
CREATE TABLE factory_configuration_flow_definitions(factory_configuration_id text,factory_configuration_version bigint,flow_definition_id int,flow_definition_version bigint);
CREATE TABLE factory_flow_definitions(id int,current_version bigint);
CREATE TABLE factory_flow_runs(factory_run_id uuid,flow_definition_id int,flow_definition_version bigint);
CREATE TABLE factory_flow_publications(id int,version bigint,publication jsonb);
CREATE TABLE factory_work_envelopes(id int,envelope jsonb);
CREATE TABLE delivery_pr_monitors(origin_run_id uuid,status text);
CREATE TABLE delivery_pr_rework_intents(run_id uuid,active boolean,intent jsonb);
CREATE TABLE triggers(id int,version bigint,enabled boolean,build_configuration_id text,build_configuration_version bigint);
CREATE TABLE issue_workflow_defaults(project_id int,workflow_id int,workflow_version bigint);
CREATE TABLE issue_workflow_versions(project_id int,workflow_id int,version bigint,definition jsonb);
CREATE TABLE factory_flow_inputs(run_id uuid,document bytea);
CREATE TABLE factory_flow_build_intents(run_id uuid,document bytea);
CREATE TABLE factory_flow_profile_selections(run_id uuid,document bytea);
CREATE TABLE factory_flow_build_executions(run_id uuid,build_id int);
CREATE TABLE build_configuration_versions(build_configuration_id text,version bigint,configuration_snapshot jsonb);
CREATE TABLE factory_role_profile_versions(id text,version bigint,definition jsonb);
CREATE TABLE builds(id int PRIMARY KEY,state text,factory_origin jsonb);
CREATE TABLE attempts(id int PRIMARY KEY,build_id int,state text);
CREATE TABLE jobs(id int PRIMARY KEY,attempt_id int,state text,job_spec_template jsonb,signed_job_spec jsonb);
INSERT INTO factory_configurations VALUES ('delivery',2);
INSERT INTO factory_configuration_versions VALUES ('delivery',1,'{}'),('delivery',2,'{}');
INSERT INTO factory_flow_definition_versions VALUES (1,1,'{}'),(1,2,'{"node":{"build_configuration":{"id":"b","version":1}}}');
INSERT INTO factory_flow_definitions VALUES (1,2);
INSERT INTO factory_configuration_flow_definitions VALUES ('delivery',1,1,1),('delivery',2,1,2);
INSERT INTO factory_runs
 SELECT ('00000000-0000-0000-0000-00000000000'||g)::uuid,
   CASE WHEN g=3 THEN 'stopped' ELSE 'completed' END,'delivery',1,NULL FROM generate_series(1,7) g;
INSERT INTO delivery_pr_monitors VALUES ('00000000-0000-0000-0000-000000000005','waiting');
INSERT INTO factory_flow_inputs VALUES ('00000000-0000-0000-0000-000000000003',convert_to('{"deferred":{"build_configuration":{"id":"f","version":1}}}','UTF8'));
INSERT INTO build_configuration_versions
 SELECT chr(g),1,jsonb_build_object('immutable_image','local.octacity/factory-delivery@sha256:'||repeat(chr(g),64)) FROM generate_series(97,103) g;
INSERT INTO builds
 SELECT g,'succeeded',CASE WHEN g=7 THEN '{"run_id":"00000000-0000-0000-0000-000000000003"}'::jsonb END FROM generate_series(1,7) g;
INSERT INTO attempts SELECT g,g,'succeeded' FROM generate_series(1,7) g;
INSERT INTO factory_flow_build_executions
 SELECT ('00000000-0000-0000-0000-00000000000'||g)::uuid,g FROM generate_series(1,7) g WHERE g<>4;
INSERT INTO jobs
 SELECT g,g,'succeeded',
   CASE WHEN g=1 THEN '{}'::jsonb ELSE jsonb_build_object('image','local.octacity/factory-delivery@sha256:'||repeat(CASE WHEN g=7 THEN '1' ELSE chr(96+g) END,64)) END,
   CASE WHEN g=1 THEN jsonb_build_object('payload',encode(convert_to('{"image":"local.octacity/factory-delivery@sha256:'||repeat('a',64)||'"}','UTF8'),'base64')) END
 FROM generate_series(1,7) g;
