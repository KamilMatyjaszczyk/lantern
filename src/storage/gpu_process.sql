-- Add nullable GPU process evidence without rewriting existing history.
ALTER TABLE samples ADD COLUMN top_gpu_pid INTEGER CHECK (top_gpu_pid > 0);
ALTER TABLE samples ADD COLUMN top_gpu_name TEXT;
ALTER TABLE samples ADD COLUMN top_gpu_start INTEGER CHECK (top_gpu_start >= 0);
ALTER TABLE samples ADD COLUMN top_gpu_usage REAL CHECK (top_gpu_usage BETWEEN 0 AND 100);
PRAGMA user_version = 4;
