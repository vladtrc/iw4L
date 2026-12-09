-- Per-bot scoreboard, shot/ADS counts, and think_us stats from a Perfetto arena trace.
WITH summary_raw AS (
  SELECT EXTRACT_ARG(arg_set_id, 'debug.data') AS data
  FROM slice
  WHERE name = 'arena_summary'
  ORDER BY ts DESC
  LIMIT 1
),
summary_bots AS (
  SELECT
    CAST(JSON_EXTRACT(value, '$.client_id') AS INT) AS client_id,
    JSON_EXTRACT(value, '$.name') AS name,
    JSON_EXTRACT(value, '$.brain') AS brain,
    CAST(JSON_EXTRACT(value, '$.score') AS INT) AS score,
    CAST(JSON_EXTRACT(value, '$.kills') AS INT) AS kills,
    CAST(JSON_EXTRACT(value, '$.deaths') AS INT) AS deaths
  FROM summary_raw, JSON_EACH(data, '$.bots')
),
tick_stats AS (
  SELECT
    EXTRACT_ARG(arg_set_id, 'debug.client_id') AS client_id,
    COUNT(*) AS ticks,
    ROUND(AVG(EXTRACT_ARG(arg_set_id, 'debug.think_us')), 1) AS avg_think_us,
    CAST(PERCENTILE(EXTRACT_ARG(arg_set_id, 'debug.think_us'), 95) AS INT) AS p95_think_us,
    ROUND(AVG(EXTRACT_ARG(arg_set_id, 'debug.traces_used')), 2) AS avg_traces
  FROM slice
  WHERE name = 'bot_tick'
  GROUP BY client_id
),
event_stats AS (
  SELECT
    EXTRACT_ARG(arg_set_id, 'debug.client_id') AS client_id,
    SUM(CASE WHEN EXTRACT_ARG(arg_set_id, 'debug.kind') = 'shot' THEN EXTRACT_ARG(arg_set_id, 'debug.value') ELSE 0 END) AS shots,
    SUM(CASE WHEN EXTRACT_ARG(arg_set_id, 'debug.kind') = 'shot' AND COALESCE(EXTRACT_ARG(arg_set_id, 'debug.ads'), 0.0) >= 0.5 THEN EXTRACT_ARG(arg_set_id, 'debug.value') ELSE 0 END) AS ads_shots,
    SUM(CASE WHEN EXTRACT_ARG(arg_set_id, 'debug.kind') = 'damaged' THEN 1 ELSE 0 END) AS damaged
  FROM slice
  WHERE name = 'bot_event'
  GROUP BY client_id
)
SELECT
  b.client_id AS id,
  b.name,
  b.brain,
  b.score,
  b.kills,
  b.deaths,
  COALESCE(t.ticks, 0) AS ticks,
  COALESCE(e.shots, 0) AS shots,
  COALESCE(e.ads_shots, 0) AS ads_shots,
  COALESCE(e.damaged, 0) AS damaged,
  COALESCE(t.avg_think_us, 0.0) AS avg_think_us,
  COALESCE(t.p95_think_us, 0) AS p95_think_us,
  COALESCE(t.avg_traces, 0.0) AS avg_traces
FROM summary_bots b
LEFT JOIN tick_stats t ON t.client_id = b.client_id
LEFT JOIN event_stats e ON e.client_id = b.client_id
ORDER BY b.score DESC, b.kills DESC;
