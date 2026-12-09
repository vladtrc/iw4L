-- Chronological combat events (`spawn`, `shot`, `damaged`, `kill`, `death`) from `bot_event` slices.
SELECT
  EXTRACT_ARG(arg_set_id, 'debug.tick') AS tick,
  EXTRACT_ARG(arg_set_id, 'debug.time_ms') AS time_ms,
  EXTRACT_ARG(arg_set_id, 'debug.name') AS name,
  EXTRACT_ARG(arg_set_id, 'debug.brain') AS brain,
  EXTRACT_ARG(arg_set_id, 'debug.kind') AS kind,
  EXTRACT_ARG(arg_set_id, 'debug.value') AS value,
  EXTRACT_ARG(arg_set_id, 'debug.detail') AS detail
FROM slice
WHERE name = 'bot_event'
ORDER BY tick ASC, ts ASC;
