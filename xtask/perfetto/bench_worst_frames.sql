-- The same active window as hot_durs.sql. Rank complete wall intervals, then
-- clip each duration slice to the actual slow frame, even across boundaries.
WITH active AS (
  SELECT COALESCE(
    MIN(CASE WHEN name = 'player_tick' THEN ts END),
    MIN(CASE WHEN name = 'world_ready' THEN ts END),
    MIN(ts)
  ) AS start, MAX(CASE WHEN name = 'wall' THEN ts END) AS last_wall FROM slice
), worst AS (
  SELECT id, ts, dur, EXTRACT_ARG(arg_set_id, 'debug.frame_index') AS frame
  FROM slice, active
  WHERE name = 'wall' AND dur > 0 AND ts >= active.start
    AND ts < active.last_wall
  ORDER BY dur DESC, ts LIMIT 10
), pieces AS (
  SELECT w.id, s.name, COUNT(*) AS calls,
    SUM(MIN(s.ts + s.dur, w.ts + w.dur) - MAX(s.ts, w.ts)) AS overlap_ns
  FROM worst w JOIN slice s ON s.ts < w.ts + w.dur AND s.ts + s.dur > w.ts
  WHERE s.dur > 0 AND s.name != 'wall'
  GROUP BY w.id, s.name
), ranked AS (
  SELECT *, ROW_NUMBER() OVER (PARTITION BY id ORDER BY overlap_ns DESC, name) AS rank
  FROM pieces
)
SELECT w.frame, ROUND((w.ts - active.start) / 1e9, 3) AS at_s,
  ROUND(w.dur / 1e6, 3) AS wall_ms, r.name AS span, r.calls,
  ROUND(r.overlap_ns / 1e6, 3) AS overlap_ms
FROM worst w CROSS JOIN active LEFT JOIN ranked r ON r.id = w.id AND r.rank <= 5
ORDER BY w.dur DESC, w.ts, r.rank;
