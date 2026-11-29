-- Per-target media (H4): a target may publish its own file (the Studio renders one per platform preset, e.g.
-- 16:9 for YouTube, 9:16 for TikTok). null = the post's video (posts.media_id) is used.
alter table post_targets add column media_id uuid references media (id) on delete set null;
create index post_targets_media_idx on post_targets (media_id) where media_id is not null;
