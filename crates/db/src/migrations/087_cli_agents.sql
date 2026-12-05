-- CLI-backed agent engine configuration.
-- `engine` distinguishes native LLM bots from external CLI agent runners.
-- `cli_config` stores JSON adapter config (command/mode/env/args) for engine='cli'.
ALTER TABLE bots ADD COLUMN engine TEXT NOT NULL DEFAULT 'native';
ALTER TABLE bots ADD COLUMN cli_config TEXT;
