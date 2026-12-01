-- A clip's waveform, as the app summarised it from the clip's sound, sealed
-- with the clip's key: drawn under the web player's filmstrip. Small (a few
-- KB), so it's kept with the clip rather than in the bucket.
alter table cloud_clips add column wave bytea;
