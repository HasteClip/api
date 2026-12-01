-- A cloud clip's video codec, as the app found it (`h264`, `av1`), and the
-- picture of its lighter version (720p, for slower connections, chats and
-- browsers that can't play the clip itself): the players name each version
-- by its picture, and play the clip itself only where the browser can.
-- Clips sent up before have neither: their lighter version, if any, was
-- made only where the clip needed one.
alter table cloud_clips add column codec text, add column web_width integer, add column web_height integer;
