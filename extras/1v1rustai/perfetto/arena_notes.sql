-- Per-bot breakdown by BotBrain::debug_note() (`debug.note` on `bot_tick` slices).
SELECT
  EXTRACT_ARG(arg_set_id, 'debug.name') AS bot,
  EXTRACT_ARG(arg_set_id, 'debug.brain') AS brain,
  COALESCE(EXTRACT_ARG(arg_set_id, 'debug.note'), '<none>') AS note,
  COUNT(*) AS ticks,
  ROUND(AVG(EXTRACT_ARG(arg_set_id, 'debug.seen_count')), 2) AS avg_seen,
  SUM(EXTRACT_ARG(arg_set_id, 'debug.attack')) AS attack_ticks,
  ROUND(100.0 * AVG(EXTRACT_ARG(arg_set_id, 'debug.ads_btn')), 1) AS ads_pct
FROM slice
WHERE name = 'bot_tick'
GROUP BY bot, brain, note
ORDER BY bot, ticks DESC;
