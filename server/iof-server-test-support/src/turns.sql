-- The tests' check that every write of the server takes its turn: design/server/decisions/
-- 2026-12-21-turns-by-project-and-refusing-overload.md, "Validation". After each statement
-- that writes a table, a trigger reads the advisory locks its transaction holds, once for
-- each project its rows name, and fails the statement when they are not its rows' turn.
--
-- Only the server's connections are checked, which say so in `application_name`: its
-- serving pool's, and the one a copy joins on once its migrations are applied. A test's own
-- connection, a migration and a restore with every copy stopped write as they please. A
-- test writes what it starts from on a connection of its own (`connection` in
-- `database.rs`), or on the server's pool under the install's turn alone (`fixture`).
-- Running it again replaces the functions and attaches the triggers a table lacks.
--
-- Its event trigger, which attaches the check to each table a migration creates, needs a
-- superuser, so `IOF_TEST_POSTGRES` names one.
--
-- `database.rs` writes in the keys of `server/iof-server/src/database/postgres.rs` for the
-- words between @ signs: `LOCKS` with `INSTALL`, and `PROJECTS` with `hashtext` of a
-- project's name, and what a serving connection calls its session.
CREATE OR REPLACE FUNCTION iof_holds(first integer, second integer, alone boolean)
RETURNS boolean LANGUAGE sql STABLE AS $$
    SELECT EXISTS (
        SELECT 1 FROM pg_locks
        WHERE locktype = 'advisory' AND pid = pg_backend_pid() AND granted
            AND classid = first::oid AND objid = second::oid AND objsubid = 2
            AND (mode = 'ExclusiveLock' OR (NOT alone AND mode = 'ShareLock')))
$$;

CREATE OR REPLACE FUNCTION iof_check_turn() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
    -- An update needs the turn of the project a row was in and of the one it is in.
    rows_tables text[] := CASE TG_OP WHEN 'DELETE' THEN ARRAY['old_rows']
                                     WHEN 'INSERT' THEN ARRAY['new_rows']
                                     ELSE ARRAY['old_rows', 'new_rows'] END;
    rows_table text;
    of_project text;
    missing text;
BEGIN
    IF current_setting('application_name') <> '@APPLICATION@' THEN
        RETURN NULL;
    END IF;
    -- Every writer holds the install's turn, shared, so that alone passes nothing.
    IF NOT iof_holds(@LOCKS@, @INSTALL@, false) THEN
        RAISE EXCEPTION 'iof: % on % takes no turn of the install', TG_OP, TG_TABLE_NAME;
    END IF;
    IF iof_holds(@LOCKS@, @INSTALL@, true) THEN
        RETURN NULL;
    END IF;
    -- What keeps each of these is named in the decision: timed work's rows, under the
    -- owner's lock, a plugin's turn, or a project's turn as a check-in queues them; a
    -- plugin's storage, under the plugin's row; and sessions and sign-ins, keyed by random
    -- values.
    IF TG_TABLE_NAME IN ('webhook_deliveries', 'plugin_events', 'plugin_timers',
                         'plugin_storage', 'sessions', 'sign_ins') THEN
        RETURN NULL;
    END IF;
    -- A sign-in's `people` row, under that row: a new person, or the name and time of the
    -- sign-in. Any other change of a person is a system admin's, under the install's turn
    -- alone.
    IF TG_TABLE_NAME = 'people' AND TG_OP = 'INSERT' THEN
        RETURN NULL;
    END IF;
    IF TG_TABLE_NAME = 'people' AND TG_OP = 'UPDATE' THEN
        SELECT o.id INTO missing FROM old_rows o JOIN new_rows n USING (id)
        WHERE to_jsonb(o) - ARRAY['name', 'last_sign_in']
           <> to_jsonb(n) - ARRAY['name', 'last_sign_in']
        LIMIT 1;
        IF missing IS NOT NULL THEN
            RAISE EXCEPTION 'iof: UPDATE on people of the person % needs the install''s turn alone',
                missing;
        END IF;
        RETURN NULL;
    END IF;
    -- A plugin's row as `fail()` (with `forget_work`), `keep_usage` and `keep_status` write
    -- it, under its `generation`: those columns and no other. Any other change of the row
    -- is a system admin's, under the install's turn alone.
    IF TG_TABLE_NAME = 'plugins' AND TG_OP = 'UPDATE' THEN
        SELECT o.id INTO missing FROM old_rows o JOIN new_rows n USING (id)
        WHERE to_jsonb(o) - ARRAY['peak_memory_bytes', 'slowest_call_ms', 'status', 'started',
                                  'failure', 'failed_at', 'forgotten']
           <> to_jsonb(n) - ARRAY['peak_memory_bytes', 'slowest_call_ms', 'status', 'started',
                                  'failure', 'failed_at', 'forgotten']
        LIMIT 1;
        IF missing IS NOT NULL THEN
            RAISE EXCEPTION 'iof: UPDATE on plugins of the plugin % needs the install''s turn alone',
                missing;
        END IF;
        RETURN NULL;
    END IF;
    IF TG_TABLE_NAME = 'projects' THEN
        of_project := 'name';
    ELSIF TG_TABLE_NAME = 'team_members' THEN
        of_project := '(SELECT t.project FROM teams t WHERE t.id = team_id)';
    ELSIF EXISTS (SELECT 1 FROM information_schema.columns
                  WHERE table_schema = TG_TABLE_SCHEMA AND table_name = TG_TABLE_NAME
                      AND column_name = 'project') THEN
        of_project := 'project';
    ELSE
        RAISE EXCEPTION 'iof: % on % needs the install''s turn alone', TG_OP, TG_TABLE_NAME;
    END IF;
    FOREACH rows_table IN ARRAY rows_tables LOOP
        EXECUTE format(
            'SELECT p FROM (SELECT DISTINCT %s AS p FROM %I) named
             WHERE p IS NOT NULL AND NOT iof_holds(@PROJECTS@, hashtext(p), false) LIMIT 1',
            of_project, rows_table)
            INTO missing;
        IF missing IS NOT NULL THEN
            RAISE EXCEPTION 'iof: % on % of the project % takes no turn of it',
                TG_OP, TG_TABLE_NAME, missing;
        END IF;
    END LOOP;
    RETURN NULL;
END
$$;

CREATE OR REPLACE FUNCTION iof_attach_turns(target regclass) RETURNS void LANGUAGE plpgsql AS $$
BEGIN
    IF target::text = '_sqlx_migrations' OR EXISTS (
        SELECT 1 FROM pg_trigger WHERE tgrelid = target AND tgname = 'iof_turn_insert') THEN
        RETURN;
    END IF;
    EXECUTE format('CREATE TRIGGER iof_turn_insert AFTER INSERT ON %s
        REFERENCING NEW TABLE AS new_rows FOR EACH STATEMENT EXECUTE FUNCTION iof_check_turn()',
        target);
    EXECUTE format('CREATE TRIGGER iof_turn_update AFTER UPDATE ON %s
        REFERENCING OLD TABLE AS old_rows NEW TABLE AS new_rows
        FOR EACH STATEMENT EXECUTE FUNCTION iof_check_turn()',
        target);
    EXECUTE format('CREATE TRIGGER iof_turn_delete AFTER DELETE ON %s
        REFERENCING OLD TABLE AS old_rows FOR EACH STATEMENT EXECUTE FUNCTION iof_check_turn()',
        target);
END
$$;

CREATE OR REPLACE FUNCTION iof_attach_created() RETURNS event_trigger LANGUAGE plpgsql AS $$
DECLARE
    created record;
BEGIN
    FOR created IN SELECT objid FROM pg_event_trigger_ddl_commands()
                   WHERE command_tag = 'CREATE TABLE' AND object_type = 'table' LOOP
        PERFORM iof_attach_turns(created.objid::regclass);
    END LOOP;
END
$$;

DO $$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM pg_event_trigger WHERE evtname = 'iof_attach_created') THEN
        CREATE EVENT TRIGGER iof_attach_created ON ddl_command_end
            WHEN TAG IN ('CREATE TABLE') EXECUTE FUNCTION iof_attach_created();
    END IF;
END
$$;

SELECT iof_attach_turns(c.oid::regclass) FROM pg_class c
JOIN pg_namespace n ON n.oid = c.relnamespace
WHERE c.relkind = 'r' AND n.nspname = current_schema();
